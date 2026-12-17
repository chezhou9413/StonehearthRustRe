use super::{CraftPlan, PlannedCraft};
use crate::blueprint_restock::MAX_BATCHES;
use crate::{CraftOrderMode, GameWorld, JobId, ResolvedRecipe};

//各职业工坊剩余可排单空位预算。
pub(super) struct QueueBudget {
    slots: Vec<usize>,
}

impl QueueBudget {
    //按工坊上限与当前排队数初始化各职业剩余空位。
    pub(super) fn new(world: &GameWorld, owner: u8) -> Self {
        let mut slots = vec![0; world.workshops.len()];
        let max_orders = world.resources.workshop_rules().max_orders;
        for job in JobId::crafters(&world.resources) {
            let i = job.index();
            slots[i] = max_orders.saturating_sub(world.workshops[i].count(owner));
        }
        Self { slots }
    }

    //有多个来源时优先选择能容纳全部批次的工坊，末单剩余空间也可使用。
    pub(super) fn fits(&self, plan: &CraftPlan, recipe: &ResolvedRecipe, batches: u32, before: Option<u32>) -> bool {
        let room = plan.orders.last().map_or(0, |o| match o.mode {
            CraftOrderMode::Make(n) if o.job == recipe.job && o.recipe_id == recipe.id && o.before == before => MAX_BATCHES - n,
            _ => 0,
        });
        batches.saturating_sub(room).div_ceil(MAX_BATCHES) as usize <= self.slots[recipe.job.index()]
    }

    //只合并相邻定量单。维持目标独立占位，不能合并到已有定量工单中。
    pub(super) fn append(&mut self, plan: &mut CraftPlan, recipe: &ResolvedRecipe, mode: CraftOrderMode, before: Option<u32>) {
        let slots = &mut self.slots[recipe.job.index()];
        let step = |mode| PlannedCraft { job: recipe.job, recipe_id: recipe.id.clone(), mode, before };
        let CraftOrderMode::Make(batches) = mode else {
            if *slots == 0 { plan.full.push(recipe.job); return; }
            *slots -= 1;
            plan.orders.push(step(mode));
            return;
        };
        let last = plan.orders.last_mut().and_then(|order| {
            if order.job != recipe.job || order.recipe_id != recipe.id || order.before != before { return None; }
            match &mut order.mode {
                CraftOrderMode::Make(n) => Some(n),
                CraftOrderMode::Maintain(_) => None,
            }
        });
        let merge = last.as_deref().map_or(0, |n| batches.min(MAX_BATCHES - *n));
        let mut rest = batches - merge;
        let needed = rest.div_ceil(MAX_BATCHES) as usize;
        if needed > *slots {
            plan.full.push(recipe.job);
            return;
        }
        if let Some(n) = last { *n += merge; }
        *slots -= needed;
        while rest > 0 {
            let count = rest.min(MAX_BATCHES);
            plan.orders.push(step(CraftOrderMode::Make(count)));
            rest -= count;
        }
    }
}
