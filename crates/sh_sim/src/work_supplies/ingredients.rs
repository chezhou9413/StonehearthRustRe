use crate::{CraftOrder, GameWorld, ResolvedIngredient, ResourceId};
use super::reservations::{ClaimSource, IngredientClaim};
use super::priority::PlanInputs;
use std::collections::HashMap;

//只计算从货源实际领走的件数，仍在路上的预约不算到货。
pub(super) fn delivered(order: &CraftOrder, row: usize) -> u32 {
    (order.supplies.iter().filter(|(r, _)| *r == row).count()
        + order.reserve_supplies.iter().filter(|(r, _)| *r == row).count()) as u32
}

impl CraftOrder {
    //只统计本批该行已领取和已预约的原料，不包含并行工位的份额。
    pub fn committed_input(&self, row: usize) -> u32 {
        delivered(self, row) + self.promised(row)
    }
}

//指定品种也作为单元素候选处理，账本条目没有物理编号。
pub(super) fn choices(ing: &ResolvedIngredient) -> &[ResourceId] {
    ing.candidates.as_deref().unwrap_or(ing.exact_res.as_slice())
}

//多行材质要求可能重叠。记录每行实际分到的品种，不按原料件数展开。
struct Allocation<'a> {
    stock: &'a [u32],
    used: HashMap<ResourceId, u32>,
    rows: Vec<Vec<(ResourceId, u32)>>,
}

//按行保留配料结果，选货时仍可用不影响其他行的近处余货。
pub(super) struct Batch {
    pub used: HashMap<ResourceId, u32>,
    pub rows: Vec<Vec<(ResourceId, u32)>>,
    pub accounts: Vec<IngredientClaim>,
}

impl Allocation<'_> {
    //只扣本次试配已分配的数量，库存快照可供其他订单继续查询。
    fn free(&self, kind: ResourceId) -> u32 {
        self.stock[kind.0 as usize] - self.used.get(&kind).copied().unwrap_or(0)
    }

    //同一品种的分配合并成一条，增广时可批量改派。
    fn assign(&mut self, row: usize, kind: ResourceId, count: u32) {
        if let Some((_, n)) = self.rows[row].iter_mut().find(|(k, _)| *k == kind) {
            *n += count;
        } else {
            self.rows[row].push((kind, count));
        }
    }

    //沿候选与已分配行寻找可替代的材料，避免贪心先占掉别行唯一可用的品种。
    fn reassign(&mut self, ings: &[ResolvedIngredient], row: usize, need: u32) -> u32 {
        let mut parent = vec![None; ings.len()];
        let mut queue = vec![(row, need)];
        let mut cursor = 0;
        while cursor < queue.len() {
            let (current, limit) = queue[cursor];
            cursor += 1;
            for &kind in choices(&ings[current]) {
                let add = self.free(kind).min(limit);
                if add > 0 {
                    *self.used.entry(kind).or_default() += add;
                    self.assign(current, kind, add);
                    let mut r = current;
                    while let Some((prev, slot)) = parent[r] {
                        let (k, n) = &mut self.rows[r][slot];
                        *n -= add;
                        let released = *k;
                        self.assign(prev, released, add);
                        r = prev;
                    }
                    return add;
                }
                for (other, assigned) in self.rows.iter().enumerate() {
                    if other == row || parent[other].is_some() { continue; }
                    if let Some(slot) = assigned.iter().position(|&(k, n)| k == kind && n > 0) {
                        parent[other] = Some((current, slot));
                        queue.push((other, limit.min(assigned[slot].1)));
                    }
                }
            }
        }
        0
    }

    //缺料行可能被另一行占用了唯一候选，沿可替代关系追到真正能补齐它的货源。
    fn blocked_source(&self, ings: &[ResolvedIngredient], row: usize,
                      blocked: &HashMap<ResourceId, super::source::Offer>) -> Option<super::source::Offer> {
        if blocked.is_empty() { return None; }
        let mut rows = vec![row];
        let mut cursor = 0;
        while cursor < rows.len() {
            for &kind in choices(&ings[rows[cursor]]) {
                if let Some(&offer) = blocked.get(&kind) { return Some(offer); }
                for (other, used) in self.rows.iter().enumerate() {
                    if !rows.contains(&other) && used.iter().any(|&(id, n)| id == kind && n > 0) {
                        rows.push(other);
                    }
                }
            }
            cursor += 1;
        }
        None
    }
}

//单批派工只扣本人的原料，整单计划还要覆盖其他工匠的批次。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Batch,
    Order,
}

impl GameWorld {
    //规划时抵扣整单已领用的原料，执行时每个工匠只能使用自己这一批的材料。
    fn credit_inputs(&self, order: &CraftOrder, scope: Scope, missing: &mut [u32]) {
        let mut apply = |batch: &CraftOrder| {
            let mut credit = |row: usize| missing[row] = missing[row].saturating_sub(1);
            for &(row, _) in &batch.supplies { credit(row); }
            for &(row, _) in &batch.reserve_supplies { credit(row); }
            for claim in &batch.claims {
                missing[claim.row] = missing[claim.row].saturating_sub(claim.units);
            }
        };
        apply(order);
        if scope == Scope::Order && order.parent_id.is_none() {
            for other in self.workshops.iter().flat_map(|q| &q.orders).filter(|o| o.parent_id == Some(order.id)) {
                apply(other);
            }
        }
    }

    //自产自耗时仅抵扣仍需从库存领取的指定物品。
    pub fn outstanding_input(&self, o: &CraftOrder, ings: &[ResolvedIngredient], id: ResourceId, batches: u32) -> u32 {
        if !ings.iter().any(|ing| choices(ing) == [id]) { return 0; }
        let mut missing: Vec<_> = ings.iter().map(|ing| ing.amount.saturating_mul(batches)).collect();
        self.credit_inputs(o, Scope::Order, &mut missing);
        ings.iter().zip(missing).filter_map(|(ing, need)| (choices(ing) == [id]).then_some(need))
            .fold(0, u32::saturating_add)
    }

    //订单页、派工、取料共用这份分配结果，缺少量按配方原顺序返回。
    pub fn ingredient_shortages(&self, owner: u8, ings: &[ResolvedIngredient], order: Option<&CraftOrder>, stock: &[u32]) -> Vec<u32> {
        self.distribute_inputs(owner, ings, order, stock, Scope::Batch, 1, &mut PlanInputs::default()).0
    }

    //合并多批的需求再分配，已领和正在领取的物品只抵扣一次。
    pub fn batch_shortages(
        &self, owner: u8, ings: &[ResolvedIngredient], order: Option<&CraftOrder>, stock: &[u32], batches: u32,
    ) -> Vec<u32> {
        self.distribute_inputs(owner, ings, order, stock, Scope::Order, batches, &mut PlanInputs::default()).0
    }

    //配方卡显示候选原料的合计库存，实际可做批数还需排除不同原料之间的重叠。
    pub fn ingredient_count(&self, owner: u8, ing: &ResolvedIngredient, stock: &[u32]) -> u32 {
        if ing.currency {
            self.player_gold(owner)
        } else if ing.exact_res.is_none() && ing.candidates.is_none() {
            self.free_ingredient_account(owner, &ing.legacy_key)
        } else {
            choices(ing).iter().map(|id| stock[id.0 as usize]).sum()
        }
    }

    //在定量制作的输入范围内查找能同时配齐所有原料的最大批数。
    pub fn craftable_batches(&self, owner: u8, ings: &[ResolvedIngredient], stock: &[u32]) -> u32 {
        let mut high = ings.iter().map(|ing| self.ingredient_count(owner, ing, stock) / ing.amount)
            .min().unwrap_or(0).min(99);
        if ings.len() == 1 { return high; }
        let mut low = 0;
        while low < high {
            let n = (low + high).div_ceil(2);
            if self.batch_shortages(owner, ings, None, stock, n).iter().all(|&lack| lack == 0) {
                low = n;
            } else {
                high = n - 1;
            }
        }
        low
    }

    //从工匠实际能到达的货位配齐本批，营地只在还有账面原料待领时才需要可达。
    pub(super) fn local_inputs(
        &self, stock: &super::WorkshopStock, start: glam::IVec3, ings: &[ResolvedIngredient],
        order: Option<&CraftOrder>,
    ) -> Result<Batch, super::pickup::Shortage> {
        let region = self.topology.region_of(start);
        let area = stock.area(self, region, ings);
        let (missing, allocation) = self.distribute_inputs(stock.owner, ings, order, &area.units,
            Scope::Batch, 1, &mut PlanInputs::default());
        if let Some(row) = missing.iter().position(|&n| n > 0) {
            let source = allocation.blocked_source(ings, row, &area.blocked);
            return Err(super::pickup::Shortage::physical(row, missing[row], source));
        }
        let mut accounts = Vec::new();
        for (row, ing) in ings.iter().enumerate() {
            if ing.currency || ing.exact_res.is_some() || ing.candidates.is_some() { continue; }
            let units = ing.amount.saturating_sub(order.map_or(0, |o| o.committed_input(row)));
            if units == 0 { continue; }
            if accounts.is_empty() {
                let camp = super::camp_pickup(self, stock.owner);
                if !camp.as_ref().is_some_and(|(_, goals)| self.topology.any_connected(start, goals)) {
                    return Err(super::pickup::Shortage::camp(row, units, camp.map(|(cell, _)| cell)));
                }
            }
            accounts.push(IngredientClaim { row, source: ClaimSource::Account(ing.legacy_key.clone()), units });
        }
        Ok(Batch { used: allocation.used, rows: allocation.rows, accounts })
    }

    //仅扣减计划的库存副本，后续配方不能再次使用已分配的实物或账本原料。
    pub(crate) fn claim_plan_inputs<'r>(
        &self, owner: u8, ings: &'r [ResolvedIngredient], order: Option<&CraftOrder>,
        stock: &mut [u32], reserves: &mut PlanInputs<'r>, batches: u32,
        mut claimed: impl FnMut(ResourceId, u32),
    ) -> Vec<u32> {
        let (missing, allocation) = self.distribute_inputs(owner, ings, order, stock, Scope::Order, batches, reserves);
        for (kind, amount) in allocation.used {
            stock[kind.0 as usize] -= amount;
            claimed(kind, stock[kind.0 as usize]);
        }
        missing
    }

    //派工、材料提示和多级备料使用相同的候选分配，已经备好和已预约的部分都不再重复占用库存。
    fn distribute_inputs<'s, 'r>(
        &self, owner: u8, ings: &'r [ResolvedIngredient], order: Option<&CraftOrder>, stock: &'s [u32],
        scope: Scope, batches: u32, reserves: &mut PlanInputs<'r>,
    ) -> (Vec<u32>, Allocation<'s>) {
        let mut allocation = Allocation { stock, used: HashMap::new(), rows: vec![Vec::new(); ings.len()] };
        let mut missing: Vec<_> = ings.iter().map(|ing| ing.amount.saturating_mul(batches)).collect();
        if let Some(order) = order { self.credit_inputs(order, scope, &mut missing); }
        let mut priority: Vec<_> = (0..ings.len()).filter(|&i| missing[i] > 0).collect();
        priority.sort_unstable_by_key(|&i| (choices(&ings[i]).len(), i));
        for row in priority {
            let ing = &ings[row];
            let need = &mut missing[row];
            if ing.exact_res.is_none() && ing.candidates.is_none() {
                let left = reserves.accounts.entry(ing.legacy_key.as_str()).or_insert_with(|| self.ingredient_count(owner, ing, stock));
                let n = (*need).min(*left);
                *left -= n;
                *need -= n;
                continue;
            }
            let options = choices(ing);
            reserves.specific.release(ing, *need);
            //维持原工单次序。只有替代品不够时，当前行才动用其他工单需要的品种。
            let mut needed = *need;
            let prefer = options.len() > 1 && !reserves.specific.is_empty();
            if prefer {
                for &kind in options {
                    needed = needed.saturating_sub(reserves.specific.spare(kind, allocation.free(kind)));
                    if needed == 0 { break; }
                }
            }
            for &kind in options {
                let free = allocation.free(kind);
                let n = if prefer { reserves.specific.pick(kind, free, *need, &mut needed) } else { free.min(*need) };
                if n == 0 { continue; }
                allocation.assign(row, kind, n);
                *allocation.used.entry(kind).or_default() += n;
                *need -= n;
                if *need == 0 { break; }
            }
            while *need > 0 && ings.len() > 1 {
                let shifted = allocation.reassign(ings, row, *need);
                if shifted == 0 { break; }
                *need -= shifted;
            }
        }
        (missing, allocation)
    }
}
