use std::collections::HashMap;

use super::ingredients::choices;
use crate::{CraftOrder, CraftOrderMode, GameWorld, JobId, ResolvedIngredient, ResolvedRecipe, ResourceId};

//每种必须指定的原料还需要多少件。只影响选料顺序，不提前占用仓库实物。
#[derive(Default)]
pub(super) struct SpecificInputs(HashMap<ResourceId, u32>);

impl SpecificInputs {
    //同轮派工首次遇到可替换的原料时才清点，全城工坊共用这份余额。
    pub(super) fn for_town(world: &GameWorld, owner: u8, excluded: Option<u32>) -> Self {
        let mut specific = Self::default();
        world.visit_input_demand(owner, excluded, |ing, count| specific.add(ing, count));
        specific
    }

    //材质条件在当前资源包中只有一种合法物品时，和指定物品相同。
    fn add(&mut self, ing: &ResolvedIngredient, count: u32) {
        if let &[id] = choices(ing) {
            let n = self.0.entry(id).or_default();
            *n = n.saturating_add(count);
        }
    }

    //本批的专用件由本批配料结果单独保留，不能再给以后的工单重复保留。
    pub(super) fn release(&mut self, ing: &ResolvedIngredient, count: u32) {
        if let &[id] = choices(ing) && let Some(n) = self.0.get_mut(&id) {
            *n = n.saturating_sub(count);
        }
    }

    //没有其他工单指定材料时，直接用单批配料结果。
    pub(super) fn is_empty(&self) -> bool { self.0.is_empty() }

    //同一品种在多个货位出现时，按上一次领取后的余额扣减，不能反复使用同一份余量。
    pub(super) fn pick(&self, id: ResourceId, free: u32, limit: u32, needed: &mut u32) -> u32 {
        let spare = self.spare(id, free);
        let take = limit.min(free).min(spare.saturating_add(*needed));
        *needed -= take.saturating_sub(spare);
        take
    }

    //库存足以满足指定配方时，多出的件数可与其他替代品一起按距离选择。
    pub(super) fn spare(&self, id: ResourceId, free: u32) -> u32 {
        free.saturating_sub(self.0.get(&id).copied().unwrap_or(0))
    }
}

//计划只在库存副本上分配物资，账面原料和指定品种分别清点。
#[derive(Default)]
pub(crate) struct PlanInputs<'a> {
    pub(super) accounts: HashMap<&'a str, u32>,
    pub(super) specific: SpecificInputs,
}

impl PlanInputs<'_> {
    //编辑已有工单时先排除原数量，再按本次预览的批次登记。
    pub(crate) fn for_town(world: &GameWorld, owner: u8, excluded: Option<u32>) -> Self {
        Self { accounts: HashMap::new(), specific: SpecificInputs::for_town(world, owner, excluded) }
    }

    //预览时把待提交的配方也纳入选择，已领或已预约的专用件不重复占用。
    pub(crate) fn include(&mut self, world: &GameWorld, recipe: &ResolvedRecipe, order: Option<&CraftOrder>, batches: u32) {
        if !recipe.ingredients.iter().any(|i| choices(i).len() == 1) { return; }
        world.visit_order_inputs(recipe, order, batches, |ing, n| self.specific.add(ing, n));
    }
}

impl GameWorld {
    //同一张主单允许多人分批开工，按行扣除全体工匠手中、台面和在途的原料。
    fn visit_order_inputs<'a>(&self, recipe: &'a ResolvedRecipe, order: Option<&CraftOrder>, batches: u32,
        mut visit: impl FnMut(&'a ResolvedIngredient, u32)) {
        let queue = &self.workshops[recipe.job.index()];
        for (row, ing) in recipe.ingredients.iter().enumerate() {
            let demand = ing.amount.saturating_mul(batches);
            let received = order.map_or(0, |o| queue.family(o.id)
                .map(|b| super::delivered(b, row) + b.promised(row)).sum());
            if demand > received { visit(ing, demand - received); }
        }
    }

    //采集和实际选料都按本城的剩余批次清点。维持单只计当前缺口，暂停后只算在制批次。
    pub(crate) fn visit_input_demand<'a>(&'a self, owner: u8, excluded: Option<u32>,
        mut visit: impl FnMut(&'a ResolvedIngredient, u32)) {
        let mut production = None;
        for job in JobId::crafters(&self.resources) {
            let queue = &self.workshops[job.index()];
            for order in queue.visible_orders(owner).filter(|o| Some(o.id) != excluded) {
                let Some(recipe) = self.workshop_recipe(owner, job, &order.recipe_id) else { continue };
                let batches = match order.mode {
                    CraftOrderMode::Maintain(n) if !queue.order_paused(order) => production
                        .get_or_insert_with(|| crate::crafting::Production::collect(self, owner))
                        .demand_batches(self, recipe, order, n),
                    _ => queue.scheduled_batches(order),
                };
                if batches > 0 {
                    self.visit_order_inputs(recipe, Some(order), batches, &mut visit);
                }
            }
        }
    }
}
