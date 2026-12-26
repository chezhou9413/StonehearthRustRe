use super::{ResolvedRecipe, ResourceId};
use crate::blueprint_restock::transit::Transit;
use crate::storage::CarriedItem;
use crate::{GameWorld, JobId};

impl ResolvedRecipe {
    //同一批可能在几个产物栏中给出同种成品，结算时这些栏都会发货。
    pub fn produced_units(&self, item: ResourceId) -> u32 {
        self.produces.iter().filter(|(id, _)| *id == item).map(|(_, quantity)| *quantity).fold(0, u32::saturating_add)
    }

    //按定义顺序合并一批里的同类产物，副产物也能补足其他工坊的需求。
    pub(crate) fn visit_products(&self, mut add: impl FnMut(ResourceId, u32)) {
        for (index, &(id, count)) in self.produces.iter().enumerate() {
            if self.produces[..index].iter().any(|&(other, _)| other == id) { continue; }
            let total = self.produces[index + 1..].iter().filter(|&&(other, _)| other == id)
                .fold(count, |total, &(_, n)| total.saturating_add(n));
            add(id, total);
        }
    }

    //计算每批必须消耗的指定物品，可用其他材料替代的原料不提前扣除。
    pub fn direct_input(&self, item: ResourceId) -> u32 {
        self.ingredients.iter().filter(|ing| ing.candidates.as_deref().unwrap_or(ing.exact_res.as_slice()) == [item])
            .map(|ing| ing.amount).fold(0, u32::saturating_add)
    }

    //只有净增量为正的配方才能为下游提供原料。
    pub fn net_output(&self, item: ResourceId) -> u32 {
        self.produced_units(item).saturating_sub(self.direct_input(item))
    }

    //可净增的物品按净产量折算，同物品加工单按一批的处理件数计算。
    pub fn batch_units(&self, item: ResourceId) -> u32 {
        if self.produces.is_empty() { return self.reserve_yield; }
        let gross = self.produced_units(item);
        let net = gross.saturating_sub(self.direct_input(item));
        if net > 0 { net } else { gross }
    }

    //制作单按整批执行，指定副产物时也按该物品的实际产量换算。
    pub fn batches_for(&self, item: ResourceId, units: u32) -> u32 {
        units.div_ceil(self.batch_units(item).max(1))
    }

    //维持库存按缺少的净产量折算批次，无法净增时不反复消耗原料。
    pub fn primary_batches(&self, units: u32) -> u32 {
        if units == 0 { return 0; }
        let batch = self.maintenance_yield();
        if batch == 0 { return 0; }
        units.div_ceil(batch)
    }
}

impl GameWorld {
    //一叠食物只有第一件可能已经取过餐，部分用过的建材另按格数清点。
    pub(crate) fn intact_stack_units(&self, item: &CarriedItem) -> u32 {
        if item.build_voxels != 0 || item.food.expired(self.tick_count) { return 0; }
        let opened = self.resources.get(item.resource_id()).meta.food.as_ref()
            .is_some_and(|s| item.food.portions < item.food.full_portions(s));
        u32::from(item.stacks_left).saturating_sub(u32::from(opened))
    }

    //工位和工匠背包各算一次，成品装包后仍保留实际品质。
    pub(crate) fn finished_workshop_items(
        &self,
        owner: u8,
    ) -> impl Iterator<Item = &CarriedItem> + '_ {
        let workshop_items = JobId::crafters(&self.resources)
            .flat_map(move |job| self.workshops[job.index()].orders.iter())
            .filter(move |o| o.owner == owner)
            .flat_map(|o| &o.products);
        let citizen_items = self.citizens.iter()
            .filter(move |c| c.owner == owner)
            //工匠逐件选仓，只有背包首件已经确定交付目标。
            .flat_map(move |c| c.craft_pack.iter().skip(usize::from(self.delivering_fuel(c))));
        workshop_items.chain(citizen_items)
    }

    //工坊、工地和转职共用在途统计，只把已经产出的实物计入到货量。
    pub(crate) fn add_incoming_products(&self, owner: u8, stock: &mut [u32]) {
        Transit::visit(self, owner, |id, _, voxels, count| {
            if voxels != 0 { return; }
            let n = &mut stock[id.0 as usize];
            *n = n.saturating_add(count);
        });
    }

    //按在途物品、剩余定量单和已开工的维持批次估算到货。
    pub fn add_pending_products(&self, owner: u8, source: Option<u32>, stock: &mut [u32]) {
        self.add_incoming_products(owner, stock);
        self.add_planned_products(owner, source, stock);
    }

    //工地已经按实物品质清点过成品，只补入未完成批次的预计净产量。
    pub(crate) fn add_planned_products(&self, owner: u8, source: Option<u32>, stock: &mut [u32]) {
        self.visit_planned_outputs(owner, source, true, |id, count, _| {
            let n = &mut stock[id.0 as usize];
            *n = n.saturating_add(count);
        });
    }

    //未完成批次的预计产量附带来源，备料时按实际领用关系追溯。
    pub(super) fn visit_planned_outputs(&self, owner: u8, source: Option<u32>, net: bool,
        mut add: impl FnMut(ResourceId, u32, u32)) {
        for job in JobId::crafters(&self.resources) {
            let queue = &self.workshops[job.index()];
            for o in queue.visible_orders(owner) {
                if Some(o.id) == source { continue; }
                let remaining = queue.scheduled_batches(o);
                if remaining == 0 { continue; }
                let Some(recipe) = self.workshop_recipe(owner, job, &o.recipe_id) else { continue };
                if recipe.produces.is_empty()
                    && let Some(id) = self.primary_item(owner, recipe).or_else(|| recipe.building_product(&self.resources))
                {
                    add(id, remaining.saturating_mul(recipe.reserve_yield), o.id);
                }
                recipe.visit_products(|id, per_batch| {
                    let produced = remaining.saturating_mul(per_batch);
                    let consumed = if net { self.outstanding_input(o, &recipe.ingredients, id, remaining) } else { 0 };
                    add(id, produced.saturating_sub(consumed), o.id);
                });
            }
        }
    }

    //实物配方按首件产物归组，转职信物使用本城职业表里的物品。
    pub(crate) fn primary_item(&self, owner: u8, recipe: &ResolvedRecipe) -> Option<ResourceId> {
        recipe.produces.first().map(|&(id, _)| id)
            .or_else(|| recipe.talisman_job.and_then(|job| self.physical_talisman_res(owner, job)))
    }

    //与整轮派工一样，主产物包括可兑现的账面成品，不把施工预约再用于补货目标。
    pub fn count_recipe_output(&self, owner: u8, recipe: &ResolvedRecipe) -> u32 {
        let Some(id) = self.primary_item(owner, recipe) else { return self.reserve_count(owner, &recipe.output_key); };
        let mut count = 0u32;
        self.visit_workshop_stock(owner, Some(id), |_, n, _| count = count.saturating_add(n));
        self.visit_available_reserves(owner, |_, kind, n| {
            if kind == id { count = count.saturating_add(n); }
        });
        count
    }

    //已被预订的货物仍在原处。标记地面和箱内实物，工位成品、在途和交易暂存分开计入。
    pub(crate) fn visit_workshop_stock(&self, owner: u8, only: Option<ResourceId>,
        mut add: impl FnMut(ResourceId, u32, bool)) {
        let accepts = |id| only.is_none_or(|target| target == id);
        if let Some(id) = self.resources.vanilla.as_ref().and_then(|data| data.recipes.currency)
            && accepts(id) {
            add(id, self.player_gold(owner), false);
        }
        for d in &self.dropped_items {
            if accepts(d.kind) && self.drop_owner(d) == Some(owner) && self.intact_unit(d) {
                add(d.kind, 1, true);
            }
        }
        for c in &self.citizens {
            let Some(id) = c.carrying else { continue };
            if accepts(id) && c.hand_owner() == owner && c.carrying_voxels == 0
                && !c.carrying_food.expired(self.tick_count)
                && self.resources.get(id).meta.food.as_ref().is_none_or(|s| c.carrying_food.portions == c.carrying_food.full_portions(s)) {
                add(id, 1, false);
            }
        }
        let boxes = self.furniture.iter().filter(|f| f.owner == owner && f.built)
            .filter_map(|f| f.storage.as_ref()).flat_map(|s| &s.items);
        let products = self.workshops.iter().flat_map(|q| &q.orders).filter(|o| o.owner == owner).flat_map(|o| &o.products);
        let escrow = self.traders.iter().filter(|t| t.owner == owner).flat_map(|t| &t.escrow);
        let packs = self.citizens.iter().filter(|c| c.work_player() == owner).flat_map(|c| c.packed_items());
        let moving = products.chain(escrow).chain(packs);
        for (item, stored) in boxes.map(|item| (item, true)).chain(moving.map(|item| (item, false))) {
            let id = item.resource_id();
            if !accepts(id) { continue; }
            let units = self.intact_stack_units(item);
            if units > 0 { add(id, units, stored); }
        }
    }
}
