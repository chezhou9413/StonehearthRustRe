use std::collections::HashMap;

use crate::{CraftOrder, GameWorld, JobId, ResolvedRecipe, ResourceId};

//现货包含台面待收、背包和在途成品。未完工的净增量仅用于判断是否还要开工。
#[derive(Clone, Copy)]
pub struct OutputStock {
    pub available: u32,
    pub incoming: u32,
}

impl OutputStock {
    //同一产物只比较一次目标，不能再按配方编号重复扣减已开工批次。
    pub fn additional_batches(self, recipe: &ResolvedRecipe, target: u32) -> u32 {
        let covered = self.available.saturating_add(self.incoming);
        recipe.primary_batches(target.saturating_sub(covered))
    }

    //补料还要算本单已开工的各批，后续分配会抵扣它们手中、台面和已预约的原料。
    pub fn supply_batches(self, world: &GameWorld, recipe: &ResolvedRecipe, target: u32,
                          order: Option<&CraftOrder>) -> u32 {
        let active = order.map_or(0, |o| world.workshops[recipe.job.index()].scheduled_batches(o));
        active.saturating_add(self.additional_batches(recipe, target))
    }
}

impl ResolvedRecipe {
    //同物换制不能提高库存，维持单只允许有净产量的主产品。
    pub fn maintenance_yield(&self) -> u32 {
        self.produces.first().map_or(self.reserve_yield, |&(kind, _)| self.net_output(kind))
    }
}

//每轮派工或库存查询只清点一次本城。实物按资源下标查询，账面产物沿用原有键。
pub(crate) struct Production {
    owner: u8,
    actual: Vec<u32>,
    reserves: HashMap<ResourceId, u32>,
    incoming: Vec<u32>,
    accounts: HashMap<String, u32>,
}

impl Production {
    //尚未从队列挑出的定量单没有占用原料，不能让它阻挡其他工坊补货。
    pub(crate) fn collect(world: &GameWorld, owner: u8) -> Self {
        let mut actual = vec![0u32; world.resources.len()];
        world.visit_workshop_stock(owner, None, |id, n, _| {
            let count = &mut actual[id.0 as usize];
            *count = count.saturating_add(n);
        });
        //账面成品能满足维持目标，但采集派工只能用实物抵扣原料。
        let mut reserves = HashMap::new();
        world.visit_available_reserves(owner, |_, id, n| {
            let slot = reserves.entry(id).or_insert(0u32);
            *slot = slot.saturating_add(n);
        });
        let mut result = Self { owner, incoming: vec![0; actual.len()], actual, reserves, accounts: HashMap::new() };
        for job in JobId::crafters(&world.resources) {
            for batch in &world.workshops[job.index()].orders {
                if batch.owner != owner || !batch.producing() || batch.has_expired_items(world.tick_count) { continue; }
                if let Some(recipe) = world.workshop_recipe(owner, job, &batch.recipe_id) {
                    result.add(world, recipe, Some(batch), 1);
                }
            }
        }
        result
    }

    //按主产物查到本城所有职业使用不同配方制作的同种物品。
    pub(crate) fn output(&self, world: &GameWorld, recipe: &ResolvedRecipe) -> OutputStock {
        match world.primary_item(self.owner, recipe) {
            Some(id) => OutputStock {
                available: self.actual[id.0 as usize].saturating_add(self.reserves.get(&id).copied().unwrap_or(0)),
                incoming: self.incoming[id.0 as usize],
            },
            None => OutputStock {
                available: world.count_recipe_output(self.owner, recipe),
                incoming: self.accounts.get(&recipe.output_key).copied().unwrap_or(0),
            },
        }
    }

    //同一轮后续派工立即看见已认领的批次，采集估算也可按多批一次登记。
    pub(crate) fn add(&mut self, world: &GameWorld, recipe: &ResolvedRecipe, batch: Option<&CraftOrder>, count: u32) {
        if recipe.produces.is_empty() {
            let slot = match world.primary_item(self.owner, recipe) {
                Some(id) => &mut self.incoming[id.0 as usize],
                None => self.accounts.entry(recipe.output_key.clone()).or_default(),
            };
            *slot = slot.saturating_add(recipe.reserve_yield.saturating_mul(count));
            return;
        }
        recipe.visit_products(|kind, gross| {
            let consumed = batch.map_or_else(|| recipe.direct_input(kind), |o| uncollected(o, recipe, kind));
            let net = gross.saturating_sub(consumed);
            let slot = &mut self.incoming[kind.0 as usize];
            *slot = slot.saturating_add(net.saturating_mul(count));
        });
    }

    //采集估算中同一物品的多个最低库存目标共用已经预计的产量。
    pub(crate) fn demand_batches(&mut self, world: &GameWorld, recipe: &ResolvedRecipe, order: &CraftOrder, target: u32) -> u32 {
        let output = self.output(world, recipe);
        let extra = output.additional_batches(recipe, target);
        if extra > 0 { self.add(world, recipe, None, extra); }
        world.workshops[recipe.job.index()].scheduled_batches(order).saturating_add(extra)
    }
}

//仍在货源的原料已计入现货。已取走的同种物品已经从现货消失，不能再从产量扣一次。
fn uncollected(batch: &CraftOrder, recipe: &ResolvedRecipe, kind: ResourceId) -> u32 {
    let mut used = batch.reserved_inputs().filter(|&(id, _)| id == kind)
        .map(|(_, n)| n).fold(0, u32::saturating_add);
    for (row, ing) in recipe.ingredients.iter().enumerate() {
        let choices = ing.candidates.as_deref().unwrap_or(ing.exact_res.as_slice());
        if choices == [kind] {
            let unclaimed = ing.amount.saturating_sub(crate::work_supplies::delivered(batch, row))
                .saturating_sub(batch.promised(row));
            used = used.saturating_add(unclaimed);
        }
    }
    used
}
