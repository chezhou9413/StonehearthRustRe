use sh_assets::i18n as lang;
use sh_assets::native::Point;
use sh_mod_api::Call;
use sh_sim::{GameWorld, SimEvent, calendar::FIXED_TICK_DT};
use super::ModRuntime;

//仅收集已订阅事件。用于特效的其他事件不会进入 DLL。
fn point(event: &SimEvent) -> Option<Point> {
    Some(match event {
        SimEvent::HarvestComplete { .. } => Point::HarvestComplete,
        SimEvent::ItemDelivered { .. } => Point::ItemDelivered,
        SimEvent::FarmCropPlanted { .. } => Point::CropPlanted,
        SimEvent::FarmCropGrown { mature: true, .. } => Point::CropGrown,
        SimEvent::FarmCropHarvested { .. } => Point::CropHarvested,
        SimEvent::FarmWaterChanged { .. } => Point::FarmWaterChanged,
        SimEvent::BuildingPlaced { .. } => Point::BuildingPlaced,
        SimEvent::BuildingCompleted { .. } => Point::BuildingCompleted,
        SimEvent::FurnitureBuilt { .. } => Point::FurnitureBuilt,
        SimEvent::SeasonChanged { .. } => Point::SeasonChanged,
        SimEvent::DayPhaseChanged { .. } => Point::DayPhase,
        SimEvent::CitizenPromoted { .. } => Point::CitizenPromoted,
        SimEvent::ItemCrafted { .. } => Point::CraftCompleted,
        SimEvent::ModWorkFinished { .. } => Point::Work,
        SimEvent::CitizenLevelUp { .. } => Point::CitizenLevelUp,
        SimEvent::GearEquipped { .. } => Point::GearEquipped,
        SimEvent::TownTierUp { .. } => Point::TownTierUp,
        SimEvent::TownAlertToggled { .. } => Point::TownAlertToggled,
        SimEvent::ShopTraded { .. } => Point::ShopTraded,
        SimEvent::QuestAccepted { .. } => Point::QuestAccepted,
        SimEvent::QuestCompleted { .. } => Point::QuestCompleted,
        SimEvent::QuestFailed { .. } => Point::QuestFailed,
        SimEvent::WeatherChanged { .. } => Point::WeatherChanged,
        SimEvent::ClericHealed { .. } => Point::ClericHealed,
        _ => return None,
    })
}

impl ModRuntime {
    //世界命令产生的二次事件留到下一步，避免插件递归触发。
    pub fn advance(&mut self, world: &mut GameWorld, dt: f32, before: impl FnMut(&GameWorld)) -> usize {
        let _timing = sh_assets::profile::subsystem("mods.events.simulation_model_group", concat!(module_path!(), "::advance"));
        self.actions(world);
        let slow = !self.native.hooks(Point::SlowTick).is_empty();
        let fixed = !self.native.hooks(Point::FixedStep).is_empty();
        let maps = !self.native.hooks(Point::MapTick).is_empty();
        let planners = !self.native.hooks(Point::WorkPlanner).is_empty();
        let combat = !self.native.hooks(Point::CombatPlanner).is_empty();
        let citizen_activity = !self.native.hooks(Point::CitizenActivity).is_empty();
        let hostile_activity = !self.native.hooks(Point::HostileActivity).is_empty();
        let notices = [Point::SkillCast, Point::CombatHit, Point::StatusChanged, Point::NeedChanged,
            Point::CraftBatchCompleted, Point::PlanterTended].into_iter()
            .any(|point| !self.native.hooks(point).is_empty());
        if !citizen_activity && !hostile_activity && !self.listens && !fixed && !slow && !maps && !planners && !combat && !notices && self.native.hooks(Point::Story).is_empty()
            && world.mod_state.timers.is_empty() && world.mod_state.notices.is_empty()
            && world.mod_state.component_events.is_empty() {
            return world.tick_observed(dt, before, |_| {});
        }
        let mut queue = std::mem::take(&mut world.pending_mod_events);
        let mut cursor = world.events.len();
        if self.listens && cursor > 0 {
            let old = queue.len();
            self.collect(&world.events, &mut queue);
            self.dispatch(world, &queue[old..]);
            queue.truncate(old);
        }
        let mut due_maps = Vec::new();
        let ticks = world.tick_observed(dt, before, |w| {
            //先截取本步通知，回调引发的后续事件留到下一步。
            let pending = std::mem::take(&mut w.mod_state.notices);
            //同一处理器再次修改组件时，后续通知留到下一个固定步。
            for change in std::mem::take(&mut w.mod_state.component_events) {
                let mut call = Call::new(&change.component, change.operation.into());
                call.owner = change.owner.into();
                call.actor = change.entity as u32;
                call.args[0] = (change.entity >> 32) as f64;
                self.emit(w, Point::ComponentChanged, &change.component, call);
            }
            for event in pending {
                let mut call = Call::new(&event.subject, event.input);
                call.owner = event.owner.into();
                call.actor = event.actor;
                call.args = event.args;
                call.pos = event.pos;
                self.emit(w, event.point, &event.subject, call);
            }
            //每步只按世界通知已登记的原生处理器，单位遍历由模组自行批量安排。
            if fixed { self.emit(w, Point::FixedStep, "", Call::new("", f64::from(FIXED_TICK_DT))); }
            if citizen_activity || hostile_activity { self.activities(w, citizen_activity, hostile_activity); }
            if self.listens {
                self.collect(&w.events[cursor..], &mut queue);
                cursor = w.events.len();
                if !queue.is_empty() { self.dispatch(w, &queue); queue.clear(); }
            }
            if !w.mod_state.stories.is_empty() {
                for (owner, id) in std::mem::take(&mut w.mod_state.stories) { self.named(w, owner, Point::Story, &id); }
            }
            while w.mod_state.timers.first_key_value().is_some_and(|(&due, _)| due <= w.tick_count) {
                let native = self.native.clone();
                for timer in w.mod_state.timers.pop_first().unwrap().1 {
                    let Some(hook) = native.hooks(Point::Timer).iter().find(|h| h.def.id == timer.id) else {
                        log::error!("{}", lang::trf("mods.events.timer_portal_found", &[format_args!("{}", timer.id)]));
                        continue;
                    };
                    let text = if timer.text.is_empty() { &hook.def.subject } else { &timer.text };
                    let mut call = Call::new(text, 0.0);
                    call.owner = timer.owner.into();
                    call.actor = timer.actor;
                    self.run(w, hook, call);
                }
            }
            //先结束所有地图的可变借用，再通过同一命令缓冲提交经济与状态变化。
            if maps {
                w.advance_mod_maps(&mut due_maps);
                if !due_maps.is_empty() {
                    let native = self.native.clone();
                    for step in due_maps.drain(..) {
                        let hook = &native.hooks(Point::MapTick)[step.slot];
                        let mut call = Call::new(&hook.def.subject, f64::from(step.seconds));
                        call.owner = step.owner.into();
                        call.actor = step.leader;
                        call.args[0] = step.members as f64;
                        self.run(w, hook, call);
                    }
                }
            }
            if combat && !w.hostiles.is_empty() && w.tick_count.is_multiple_of(FIXED_TICK_DT.recip().round() as u64) {
                self.plan_towns(w, Point::CombatPlanner);
            }
            if (slow || planners) && w.tick_count.is_multiple_of((2.0 / FIXED_TICK_DT).round() as u64) {
                if slow { self.emit(w, Point::SlowTick, "", Call::new("", f64::from(w.sim_time))); }
                if planners { self.plan_towns(w, Point::WorkPlanner); }
            }
        });
        if self.listens { self.collect(&world.events[cursor..], &mut queue); }
        world.pending_mod_events = queue;
        ticks
    }

    //每个计划器按城镇批量更新组件，派工热路径不调用 DLL。
    fn plan_towns(&mut self, world: &mut GameWorld, point: Point) {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::plan_towns"));
        let native = self.native.clone();
        for hook in native.hooks(point) {
            let job = &hook.def.subject;
            let mut counts = [0u32; sh_sim::town::MAX_TOWNS];
            for c in &world.citizens {
                if job.is_empty() || c.job.alias(&world.resources) == job {
                    counts[c.owner as usize] += 1;
                }
            }
            for (owner, count) in counts.into_iter().enumerate() {
                if count == 0 { continue; }
                let mut call = Call::new(job, f64::from(count));
                call.owner = owner as u32;
                self.run(world, hook, call);
            }
        }
    }

    //保留原事件顺序和原始坐标。
    fn collect(&self, events: &[SimEvent], queue: &mut Vec<SimEvent>) {
        for ev in events {
            if point(ev).is_some_and(|p| !self.native.hooks(p).is_empty())
                || matches!(ev, SimEvent::DayPhaseChanged { is_night: false }) && !self.native.hooks(Point::DayStart).is_empty() {
                queue.push(*ev);
            }
        }
    }

    //传递稳定标识，素材目录在派发期间保持有效。
    fn dispatch(&mut self, world: &mut GameWorld, events: &[SimEvent]) {
        let resources = world.resources.clone();
        let crops = world.crops.clone();
        for &ev in events {
            let Some(target) = point(&ev) else { continue };
            let (key, pos) = match ev {
                SimEvent::HarvestComplete { pos, kind, .. } => (kind.key(), pos),
                SimEvent::ItemDelivered { pos, kind, .. } | SimEvent::GearEquipped { kind, pos, .. }
                    => (resources.get(kind).uri.as_str(), pos),
                SimEvent::FarmCropPlanted { pos, crop } | SimEvent::FarmCropGrown { pos, crop, .. }
                    | SimEvent::FarmCropHarvested { pos, crop, .. } => (crops.get(crop).uri.as_str(), pos),
                SimEvent::BuildingPlaced { pos, .. } | SimEvent::BuildingCompleted { pos, .. }
                | SimEvent::FarmWaterChanged { pos, .. } | SimEvent::FurnitureBuilt { pos, .. }
                | SimEvent::QuestAccepted { pos, .. } | SimEvent::QuestCompleted { pos, .. }
                | SimEvent::TownTierUp { pos, .. } | SimEvent::ClericHealed { pos, .. } => ("", pos),
                SimEvent::CitizenPromoted { pos, job, .. } | SimEvent::ItemCrafted { pos, job, .. }
                    | SimEvent::CitizenLevelUp { pos, job, .. } | SimEvent::ModWorkFinished { pos, job, .. } => (job.alias(&resources), pos),
                SimEvent::TownAlertToggled { owner, .. } | SimEvent::QuestFailed { owner, .. } => ("", world.player_camp(owner)),
                SimEvent::ShopTraded { owner, bought, .. } => (if bought { "buy" } else { "sell" }, world.player_camp(owner)),
                SimEvent::WeatherChanged { weather_idx } => (
                    sh_assets::vanilla::weather::WeatherKind::from_index(weather_idx).i18n_key(), world.camp_center),
                SimEvent::SeasonChanged { season } => (season.key(), world.camp_center),
                SimEvent::DayPhaseChanged { is_night } => {
                    self.emit(world, target, "", Call::new("", f64::from(u8::from(is_night))));
                    if !is_night {
                        self.emit(world, Point::DayStart, "", Call::new("", f64::from(world.calendar.elapsed_days + 1)));
                    }
                    continue;
                }
                _ => continue,
            };
            let mut call = Call::new(key, 0.0);
            call.pos = pos.to_array();
            match ev {
                SimEvent::FarmWaterChanged { owner, zone, volume, flooded, .. } => {
                    call.owner = owner.into();
                    call.actor = zone;
                    call.input = volume.into();
                    call.args[0] = flooded.into();
                }
                SimEvent::BuildingPlaced { site_id, owner, .. } | SimEvent::BuildingCompleted { site_id, owner, .. } => {
                    call.actor = site_id;
                    call.owner = owner.into();
                }
                SimEvent::FurnitureBuilt { furniture_id, owner, .. } => {
                    call.actor = furniture_id;
                    call.owner = owner.into();
                }
                SimEvent::CitizenPromoted { owner, citizen_id, level, .. } | SimEvent::ItemCrafted { owner, citizen_id, level, .. }
                    | SimEvent::CitizenLevelUp { owner, citizen_id, level, .. } | SimEvent::ModWorkFinished { owner, citizen_id, level, .. } => {
                    call.owner = owner.into();
                    call.actor = citizen_id;
                    call.level = level.into();
                    if let SimEvent::ItemCrafted { product: Some((id, kind)), .. } = ev {
                        call.args[0] = id.into();
                        call.args[1] = kind.0.into();
                        call.args[2] = 1.0;
                    }
                    if let SimEvent::ModWorkFinished { slot, .. } = ev {
                        let Some(activity) = world.pending_mod_work(owner, citizen_id, slot) else { continue };
                        self.work_progress(world, slot, activity, call);
                        continue;
                    }
                }
                SimEvent::HarvestComplete { owner, .. } | SimEvent::FarmCropGrown { owner, .. } => call.owner = owner.into(),
                SimEvent::FarmCropHarvested { owner, citizen_id, .. } | SimEvent::GearEquipped { owner, citizen_id, .. }
                    | SimEvent::ClericHealed { owner, citizen_id, .. } => {
                    call.owner = owner.into();
                    call.actor = citizen_id;
                    if let SimEvent::ClericHealed { amount, aura, .. } = ev {
                        call.input = amount.into();
                        call.args[0] = u8::from(aura).into();
                    }
                }
                SimEvent::TownTierUp { owner, tier, .. } => { call.owner = owner.into(); call.level = tier.into(); }
                SimEvent::ShopTraded { owner, trader, item, units, gold, success, .. } => {
                    call.owner = owner.into();
                    call.input = u8::from(success).into();
                    call.actor = trader;
                    call.args = [units.into(), gold.into(), item.map_or(-1.0, |id| id.0.into()), 0.0];
                }
                SimEvent::TownAlertToggled { owner, active } => {
                    call.owner = owner.into();
                    call.input = u8::from(active).into();
                }
                SimEvent::QuestAccepted { quest_id, owner, .. } | SimEvent::QuestCompleted { quest_id, owner, .. }
                    | SimEvent::QuestFailed { quest_id, owner } => {
                    call.owner = owner.into();
                    call.actor = quest_id;
                    if let SimEvent::QuestCompleted { is_epic, .. } = ev { call.input = u8::from(is_epic).into(); }
                }
                SimEvent::WeatherChanged { weather_idx } => call.input = weather_idx.into(),
                _ => {}
            }
            call.result = call.input;
            self.emit(world, target, key, call);
        }
    }
}
