use crate::calendar::{FIXED_TICK_DT, SIM_SECONDS_PER_HOUR};
use crate::crafting::IngredientWait;
use crate::nav::topology::FAILED_TARGET_COOLDOWN_TICKS;
use crate::{AnimState, GameWorld, JobId};
use glam::Vec3;
use sh_assets::vanilla::workshop::WorkshopDelay;

//按游戏时间换算配置的基础分钟数和浮动时长。
pub(super) fn after_minutes(world: &mut GameWorld, delay: WorkshopDelay) -> u64 {
    let seconds = (delay.minutes + delay.jitter * world.next_rand_f32()) * SIM_SECONDS_PER_HOUR / 60.0;
    world.tick_count + (seconds / FIXED_TICK_DT).ceil() as u64
}

//工匠遍历整条队列仍没有可做的订单时，本城该职业所有失败单共用一次等待。
pub(super) fn finish_pass(world: &mut GameWorld, owner: u8, job: JobId) {
    let until = after_minutes(world, world.resources.workshop_rules().reconsider);
    for order in &mut world.workshops[job.index()].orders {
        if order.owner == owner && !order.paused && order.ingredient_wait == Some(IngredientWait::Stuck) {
            order.ingredient_wait = Some(IngredientWait::Deferred { until });
        }
    }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

impl GameWorld {
    //同一城镇和职业的多次变化合并到下次派工，不打断已有工作。
    pub(crate) fn request_workshop(&mut self, owner: u8, job: JobId) {
        if self.job_requests[owner as usize].contains(job) { return; }
        let queue = &self.workshops[job.index()];
        //暂停单仍可交接半成品或收货，空台无需唤醒工匠。
        if !queue.paused(owner) && queue.orders.iter().any(|o| o.owner == owner
            && ((o.parent_id.is_none() && !queue.order_paused(o)) || (o.assigned_to.is_none() && o.on_bench()))) {
            self.request_job(owner, job);
        }
    }

    //补料、复工或升级后允许提前结束等待。
    pub(crate) fn reconsider_workshop(&mut self, owner: u8, job: JobId) {
        self.workshops[job.index()].reconsider(owner);
        self.request_workshop(owner, job);
    }

    //城镇恢复本职工作或学习配方时检查本城队列。
    pub(crate) fn reconsider_workshops(&mut self, owner: u8) {
        for job in JobId::crafters(&self.resources) {
            self.reconsider_workshop(owner, job);
        }
    }

    //完成、退料或工位变化时唤醒同城同行，保留寻找原料的独立计时。
    pub(crate) fn wake_bench_waiters(&mut self, owner: u8, job: JobId) {
        for order in &mut self.workshops[job.index()].orders {
            if order.owner == owner && order.assigned_to.is_some()
                && matches!(order.ingredient_wait, Some(IngredientWait::Bench { .. })) {
                order.ingredient_wait = None;
            }
        }
    }

    //安装或搬完工位时，比对等效工位，只催办能用到它的工单。
    pub(crate) fn workshop_installed(&mut self, owner: u8, uri: &str) {
        for job in JobId::crafters(&self.resources) {
            let catalog = self.resources.vanilla.as_ref().map(|v| &v.recipes);
            if self.workshops[job.index()].visible_orders(owner).any(|order| {
                self.workshop_recipe(owner, job, &order.recipe_id).and_then(|r| r.workshop_uri.as_deref())
                    .is_some_and(|req| crate::crafting::workshop_matches(uri, req, catalog))
            }) {
                self.wake_bench_waiters(owner, job);
                self.request_workshop(owner, job);
            }
        }
    }

    //入库或落地的实物只通知本王国会用到它的职业。
    pub(crate) fn workshop_stock_added(&mut self, owner: u8, kind: crate::ResourceId) {
        self.promotion_tool_arrived(owner, kind);
        if !self.town(owner).medic_requests.is_empty() && self.resources.get(kind).meta.consumable_heal.is_some() {
            self.request_medics(owner);
        }
        //整袋饲料可直接从地面或柜中领取。先筛物种，再查本城有需求的围栏。
        if self.resources.vanilla.as_ref().is_some_and(|v|
            v.ecology.pasture_animals.iter().any(|d| d.feeds.contains_key(&kind)))
            && self.pasture_zones.iter().any(|p| p.owner == owner
                && p.definition(&self.resources).is_some_and(|d| d.feeds.contains_key(&kind))
                && p.needs_delivery(&self.terrain, &self.livestock, &self.resources))
        {
            self.request_job(owner, JobId::Shepherd);
        }
        for i in 0..self.workshop_consumers(owner, kind).len() {
            let job = self.workshop_consumers(owner, kind)[i];
            if !self.workshops[job.index()].orders.is_empty() {
                self.reconsider_workshop(owner, job);
            }
        }
    }

    //储备出库后按对应物品通知维持库存的工坊。
    pub(crate) fn consume_reserve(&mut self, owner: u8, key: &str, count: u32) {
        self.take_reserve(owner, key, count);
        if let Some(kind) = self.resources.find(key) {
            self.workshop_item_used(owner, kind);
        }
    }

    //整件商品被消耗或开封时，通知维持其库存的职业。是否补做由派工时的现货和在制数量共同决定。
    pub(crate) fn workshop_item_used(&mut self, owner: u8, kind: crate::ResourceId) {
        let mut jobs = std::mem::take(&mut self.job_requests[owner as usize]);
        for rec in self.workshop_producers(owner, kind) {
            if jobs.contains(rec.job) || rec.primary_item() != kind { continue; }
            let queue = &self.workshops[rec.job.index()];
            if !queue.paused_for(owner, true) && queue.visible_orders(owner).any(|order|
                !order.paused && order.recipe_id == rec.id && matches!(order.mode, crate::CraftOrderMode::Maintain(_))) {
                jobs.insert(rec.job);
            }
        }
        self.job_requests[owner as usize] = jobs;
    }
}

//界面与派工按同一个模拟时钟倒计时，暂停游戏时一起停止。
pub(super) fn minutes_left(world: &GameWorld, end: u64) -> u32 {
    (end.saturating_sub(world.tick_count) as f32 * FIXED_TICK_DT * 60.0 / SIM_SECONDS_PER_HOUR).ceil() as u32
}

//只有连续两次派工都缺料且超过找料时限才发警告，同一订单到开工前只提醒一次。
pub(super) fn note_shortage(world: &mut GameWorld, job: JobId, id: u32, stock: &super::WorkshopStock, worker: u32) {
    let owner = stock.owner;
    if world.ace_enabled() && !world.town(owner).preferences.show_unreachable_ingredients_notification { return; }
    let queue = &world.workshops[job.index()];
    let idx = queue.orders.index_of(id).unwrap();
    let order = &queue.orders[idx];
    let deadline = if order.ingredient_wait.is_none() {
        let seconds = world.resources.workshop_rules().search.minutes * SIM_SECONDS_PER_HOUR / 60.0;
        world.tick_count + (seconds / FIXED_TICK_DT).ceil() as u64
    } else {
        let recipe = world.workshop_recipe(owner, job, &order.recipe_id).unwrap();
        let missing = world.ingredient_shortages(owner, &recipe.ingredients, Some(order), stock.including_transit(world));
        let Some(row) = missing.iter().position(|&n| n > 0) else {
            world.workshops[job.index()].orders[idx].ingredient_wait = None;
            return;
        };
        let message = format!("{} · {} ×{}", recipe.name, recipe.ingredients[row].label, missing[row]);
        world.push_bulletin_for(owner, crate::BulletinKind::Alert, "i18n(ace_no_ingredients)".into(),
            message, None, Vec::new());
        world.bulletins[0].zoom_to_citizen = Some(worker);
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
        u64::MAX
    };
    world.workshops[job.index()].orders[idx].ingredient_wait = Some(IngredientWait::Missing { deadline });
}

//一次找料共用同一截止时间，每次失败只推迟下一次寻路。
pub(super) fn wait_for_ingredient(world: &mut GameWorld, i: usize, job: JobId, id: u32, bench: Vec3) {
    super::reservations::release_pending(world, job, id);
    let idx = world.workshops[job.index()].orders.iter().position(|o| o.id == id).unwrap();
    let deadline = match world.workshops[job.index()].orders[idx].ingredient_wait {
        Some(IngredientWait::Searching { deadline, .. }) => deadline,
        _ => after_minutes(world, world.resources.workshop_rules().search),
    };
    if world.tick_count >= deadline {
        //超时让位给其余订单时一并清台退料，避免无人接手的半成品继续占住工作台。
        crate::scheduler::interrupt_citizen_task(world, i, false);
        super::return_supplies(world, job, id);
        if let Some(order) = world.workshops[job.index()].orders.iter_mut().find(|o| o.id == id) {
            order.ingredient_wait = Some(IngredientWait::Stuck);
            let owner = order.owner;
            let key = order.recipe_id.clone();
            if (!world.ace_enabled() || world.town(owner).preferences.show_unreachable_ingredients_notification)
                && let Some(recipe) = world.workshop_recipe(owner, job, &key) {
                let message = format!("{} · {}", world.citizens[i].name, recipe.name);
                world.push_bulletin_for(owner, crate::BulletinKind::Alert,
                    "i18n(ace_no_ingredients)".into(), message, None, Vec::new());
                world.bulletins[0].zoom_to_citizen = Some(world.citizens[i].id);
            }
        }
    } else {
        let retry = (world.tick_count + FAILED_TARGET_COOLDOWN_TICKS).min(deadline);
        world.workshops[job.index()].orders[idx].ingredient_wait = Some(IngredientWait::Searching { retry, deadline });
        let c = &mut world.citizens[i];
        c.task = world.workshops[job.index()].orders[idx].craft_task(job, bench);
        c.held_tool = None;
        c.set_anim(AnimState::Idle, false);
    }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}
