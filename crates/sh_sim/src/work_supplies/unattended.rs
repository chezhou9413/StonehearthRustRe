use std::collections::HashMap;

use crate::{CraftOrder, GameWorld, JobId, crafting::IngredientWait, nav::FAILED_TARGET_COOLDOWN_TICKS};
use super::{WorkshopStock, orders::{inputs_ready, return_supplies}, pickup::Access, search::after_minutes};

//离开工位后会由其他同职业工匠接单。缺料或道路受阻时给他们留出找料时间。
enum Handoff {
    Keep,
    Wait,
    Release,
}

impl GameWorld {
    //检查同一名工匠能否取齐余料并回到原工位。忙于其他工作、休息或临时停工不丢进度。
    fn review_worktop(&self, job: JobId, order: &CraftOrder, stock: &mut HashMap<u8, WorkshopStock>,
        overdue: bool) -> Handoff {
        let owner = order.owner;
        if order.bench_id.is_none() && order.supply_cell.is_some_and(|p| !super::placement::temporary_site(self, p)) {
            return Handoff::Release;
        }
        if self.workshops[job.index()].paused(owner) || !self.town(owner).work_enabled.job || self.town(owner).town_alert {
            return Handoff::Keep;
        }
        let Some(recipe) = self.workshop_recipe(owner, job, &order.recipe_id) else { return Handoff::Release };
        //完整半成品和待收成品只查工位。部分放料的批次才需要按通路区域清点货源。
        let materials = if order.products.is_empty() && !inputs_ready(order, recipe, self.tick_count) {
            Some(&*stock.entry(owner).or_insert_with(|| self.workshop_stock(owner)))
        } else { None };
        match self.craft_access(owner, recipe, Some(order), materials) {
            Access::Ready | Access::NoWorker => Handoff::Keep,
            Access::NoBench | Access::NoSupply | Access::Blocked(_) if overdue => Handoff::Release,
            _ => Handoff::Wait,
        }
    }

    //按职业轮流复查闲置台面。取料中的批次由在岗工匠负责，变质实物留给腐坏结算。
    pub(crate) fn step_workshop_handoffs(&mut self) {
        let mut jobs = JobId::crafters(&self.resources);
        let turn = self.tick_count as usize % jobs.clone().count();
        let job = jobs.nth(turn).unwrap();
        let now = self.tick_count;
        let queue = &self.workshops[job.index()];
        if queue.orders.is_empty() { return; }
        let mut stock = HashMap::new();
        let mut updates = Vec::new();
        for order in &queue.orders {
            if order.assigned_to.is_some() || !order.on_bench() || order.has_expired_items(now) { continue; }
            let previous = match order.ingredient_wait {
                Some(IngredientWait::Searching { retry, deadline }) => {
                    if now < retry && !queue.paused(order.owner) && self.town(order.owner).work_enabled.job
                        && !self.town(order.owner).town_alert { continue; }
                    Some(deadline)
                }
                _ => None,
            };
            let action = self.review_worktop(job, order, &mut stock, previous.is_some_and(|t| now >= t));
            if matches!(action, Handoff::Keep) && previous.is_none() { continue; }
            updates.push((order.id, order.owner, previous, action));
        }
        //退料会移除已结清的并行批次，后续更新只认工单编号。
        for (id, owner, previous, action) in updates {
            let wait = match action {
                Handoff::Keep => None,
                Handoff::Wait => {
                    let deadline = previous.unwrap_or_else(|| after_minutes(self, self.resources.workshop_rules().search));
                    let retry = (now + FAILED_TARGET_COOLDOWN_TICKS).min(deadline);
                    Some(IngredientWait::Searching { retry, deadline })
                }
                Handoff::Release => {
                    return_supplies(self, job, id);
                    self.request_workshop(owner, job);
                    continue;
                }
            };
            let order = self.workshops[job.index()].orders.iter_mut().find(|o| o.id == id)
                .expect("待交接批次仍有台面，不能提前结单");
            order.ingredient_wait = wait;
            if wait.is_none() { self.request_workshop(owner, job); }
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }
}
