use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::HashMap;

use crate::calendar::TICKS_PER_HOUR;
use crate::{CraftOrder, GameWorld, JobId, crafting::IngredientWait, nav::FAILED_TARGET_COOLDOWN_TICKS};
use super::{WorkshopStock, orders::{inputs_ready, return_supplies}, pickup::Access, search::after_minutes};

//离开工位后会由其他同职业工匠接单。缺料或道路受阻时给他们留出找料时间。
enum Handoff {
    Keep,
    Wait,
    Release,
    Start { stage: usize, started: u64, hours: [f32; 2], factor: f32 },
    Adjust(IngredientWait),
}

impl GameWorld {
    //空桶按原始装填动作查职业，实际原料和时长由本王国已解锁的配方决定。
    pub fn filling_job(&self, uri: &str) -> Option<JobId> {
        let meta = &self.resources.get(self.resources.find(uri)?).meta;
        let alias = meta.furniture.as_ref()?.fill_job.as_deref()?;
        JobId::by_alias(&self.resources, alias).filter(|j| j.is_crafter(&self.resources))
    }

    //房主复核设备和配方，前置单走普通工坊，只有最后这批使用点选的设备。
    pub(crate) fn fill_station(&mut self, owner: u8, id: u32, recipe_id: String) -> Result<(), String> {
        let unavailable = lang::tr("sim.crafting.station_unavailable");
        let fixture = self.furniture.iter().find(|f| f.id == id && f.owner == owner).ok_or(unavailable)?;
        let job = self.filling_job(&fixture.uri).ok_or(unavailable)?;
        if !self.workshop_recipe(owner, job, &recipe_id).is_some_and(|r| r.processes_at(&fixture.uri)) {
            return Err(lang::tr("sim.crafting.recipe_longer_available").into());
        }
        if !self.workshop_fixtures(owner, &fixture.uri).any(|f| f.id == id)
            || super::BenchPlan::collect(self).load(fixture) != super::dispatch::BenchLoad::Free {
            return Err(unavailable.into());
        }
        self.queue_with_supplies(owner, job, recipe_id, crate::CraftOrderMode::Make(1), false)?;
        let orders = &mut self.workshops[job.index()].orders;
        let index = orders.len() - 1;
        orders[index].requested_bench = Some(id);
        Ok(())
    }

    //每段开始时独立抽取一次时长，交接和读档沿用同一到期时刻。
    fn processing_clock(&mut self, stage: usize, started: u64, [base, jitter]: [f32; 2], factor: f32) -> IngredientWait {
        let hours = if jitter == 0.0 { base } else { base + self.next_rand_f32() * jitter };
        let frozen = (factor == 0.0).then_some(started);
        let factor = if frozen.is_some() { 1.0 } else { factor };
        let ticks = (hours * factor * TICKS_PER_HOUR as f32).ceil() as u64;
        IngredientWait::Processing { stage, started, until: started.saturating_add(ticks.max(1)), factor, frozen }
    }

    //工匠把整批原料交给固定工位后即可接别的订单，收尾工时和设备仍属于本批。
    pub(crate) fn begin_processing(&mut self, i: usize, job: JobId, id: u32, duration: f32,
        first: &sh_assets::vanilla::recipes::UnattendedStage) {
        let factor = first.multiplier(self.biome, self.season, self.weather);
        let clock = self.processing_clock(0, self.tick_count, first.hours, factor);
        let order = self.workshops[job.index()].orders.iter_mut().find(|o| o.id == id)
            .expect_text("sim.work_supplies.trades_craftsmen_have_handed_over");
        order.ingredient_wait = Some(clock);
        order.sealed = true;
        order.batch_seconds = Some(duration);
        order.assigned_to = None;
        let c = &mut self.citizens[i];
        c.held_tool = None;
        c.set_anim(crate::AnimState::Idle, false);
        c.task = crate::CitizenTask::Idle;
        c.idle_timer = 0.12;
        let owner = c.owner;
        self.request_workshop(owner, job);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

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
            Access::NoBench | Access::NoFuel | Access::NoSupply | Access::Blocked(_) if overdue => Handoff::Release,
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
            if let Some(IngredientWait::Processing { stage, started, until, factor, frozen }) = order.ingredient_wait {
                let Some(recipe) = self.workshop_recipe(order.owner, job, &order.recipe_id) else {
                    updates.push((order.id, order.owner, None, Handoff::Release));
                    continue;
                };
                //用前一段的到期时刻衔接下一段，避免轮流检查职业导致累计延误。
                let at = frozen.unwrap_or(now);
                let step = stage + usize::from(at >= until);
                let action = if let Some(rule) = recipe.unattended_times.get(step) {
                    let next = rule.multiplier(self.biome, self.season, self.weather);
                    if step != stage {
                        Handoff::Start { stage: step, started: until, hours: rule.hours, factor: next }
                    } else if next == 0.0 {
                        if frozen.is_some() { continue; }
                        Handoff::Adjust(IngredientWait::Processing { stage, started, until, factor, frozen: Some(now) })
                    } else {
                        if next == factor && frozen.is_none() { continue; }
                        let ratio = f64::from(next) / f64::from(factor);
                        let elapsed = ((at - started) as f64 * ratio).round() as u64;
                        let left = ((until - at) as f64 * ratio).ceil() as u64;
                        Handoff::Adjust(IngredientWait::Processing {
                            stage, started: now.saturating_sub(elapsed), until: now.saturating_add(left), factor: next, frozen: None,
                        })
                    }
                } else { Handoff::Keep };
                updates.push((order.id, order.owner, None, action));
                continue;
            }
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
                Handoff::Start { stage, started, hours, factor } =>
                    Some(self.processing_clock(stage, started, hours, factor)),
                Handoff::Adjust(clock) => Some(clock),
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
                .expect_text("sim.work_supplies.s_still_stage_handed_over");
            order.ingredient_wait = wait;
            if wait.is_none() { self.request_workshop(owner, job); }
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }
}
