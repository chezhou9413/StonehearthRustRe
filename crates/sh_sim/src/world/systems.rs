use super::{FIXED_TICK_DT, GameWorld, SimEvent};
use crate::{build_scheduler::update_construction_phases, scheduler::step_citizens_and_jobs};
use ironvoxel::{
    MapId,
    ecs::{Phase, Schedule, Step},
};
use std::sync::LazyLock;

//客户端房主、独立服务端与手动单步共用确定的系统顺序。
static TOWN: LazyLock<Schedule<GameWorld>> = LazyLock::new(|| {
    let mut systems = Schedule::default();
    systems.add(Phase::Prepare, GameWorld::begin_step);
    systems.add(Phase::Prepare, GameWorld::advance_calendar);
    systems.add(Phase::Simulate, GameWorld::advance_land);
    systems.add(Phase::Simulate, GameWorld::advance_town);
    systems.add(Phase::Finish, GameWorld::dispatch_workers);
    systems
});

//事件奖励和模组回调只在系统全部完成后结算。
pub(super) fn run(world: &mut GameWorld) {
    TOWN.run_one(world, Step { map: MapId::HOME, seconds: FIXED_TICK_DT });
}

impl GameWorld {
    //刷新连通域和库存，清理失效的组件与冷却。
    fn begin_step(&mut self, step: Step) {
        self.tick_count += 1;
        if !self.mod_state.labels.is_empty() { self.expire_labels(); }
        self.sim_time += step.seconds;
        self.flight_removals.clear();

        self.topology.ensure_fresh(&mut self.terrain);
        if self.tick_count % 20 == 1 {
            self.recheck_installation_sites();
            self.supply_fixture_replacements();
        }
        self.settle_inventory();
        if self.tick_count.is_multiple_of(200) {
            self.prune_mod_components();
            self.mod_state.work_cooldowns.retain(|_, timers| {
                timers.retain(|_, until| *until > self.tick_count);
                !timers.is_empty()
            });
        }
        if self.tick_count % 60 == 0 {
            self.cooldowns.prune(self.tick_count);
        }
    }

    //在日界和天气变化前结算前一天的记录。
    fn advance_calendar(&mut self, step: Step) {
        let dt = step.seconds;
        let season_starts = self.season_starts();
        if self.calendar.hour + dt / crate::calendar::SIM_SECONDS_PER_HOUR >= 24.0 {
            self.close_journal_day();
        }
        let (day_phase, nat_season, crossed_weather_hour) = self.calendar.advance_with_biome(dt, season_starts);
        if let Some(is_night) = day_phase {
            self.events.push(SimEvent::DayPhaseChanged { is_night });
        }
        if let Some(next_season) = nat_season
            && !self.festival_weather_locked()
        {
            self.set_season(next_season);
        }
        if crossed_weather_hour && !self.tower_test {
            self.replenish_wild_plants();
            let today_weather = self.weather_forecast[0];
            let today_variant = self.weather_events.variants[1];
            let (next_roll, variant) = self.forecast_for_day(3, season_starts);
            self.weather_events.variants[1..].rotate_left(1);
            self.weather_events.variants[3] = variant;
            self.weather_forecast[0] = self.weather_forecast[1];
            self.weather_forecast[1] = self.weather_forecast[2];
            self.weather_forecast[2] = next_roll;
            if self.campaigns.titan.owner.is_none() && !self.defer_titan_sunshine(today_weather) {
                self.set_weather_variant(today_weather, today_variant);
            }
        }
    }

    //地表生长和建造先于战斗、生产与派工。
    fn advance_land(&mut self, step: Step) {
        let dt = step.seconds;
        let growth_rate = self.crop_clock_rate();
        self.step_crop_growth(growth_rate);
        self.step_growing_saplings(growth_rate);
        self.step_vines(growth_rate);
        self.harvest_index.step_regrow(&mut self.harvest_nodes, dt, &mut self.labor_requests);
        update_construction_phases(self);
        if self.mining_zones.iter().any(|z| z.remaining_count() == 0) {
            self.finish_mining_ladders();
        }
        self.mining_zones.retain(|z| z.remaining_count() > 0);
        self.step_weather_effects(dt);
    }

    //战斗与城镇设施提交本步产生的新工作需求。
    fn advance_town(&mut self, step: Step) {
        self.step_extended_gameplay(step.seconds);
        self.step_mechanical();

        //刷新连通域和矿区前沿后派工。
        self.topology.ensure_fresh(&mut self.terrain);
        self.step_workshop_handoffs();
        self.step_planters();
        self.step_fish_traps();
        self.step_refits();
        self.step_servings();
        self.step_title_durations();
        self.step_pollination();
    }

    //派工与行走共用路径预算，在居民遍历结束后统一结算坠落。
    fn dispatch_workers(&mut self, step: Step) {
        let large_colony = self.citizens.len() >= 200;
        let mut pathfind_budget: usize = if large_colony { 24 } else { 16 };
        self.resume_promotions(&mut pathfind_budget);
        self.failed_scratch.clear();
        self.failed_scratch.resize(self.citizens.len(), false);
        let mut failed = std::mem::take(&mut self.failed_scratch);
        let mut fallen = Vec::new();
        step_citizens_and_jobs(self, step.seconds, &mut pathfind_budget, &mut failed, &mut fallen);
        if !fallen.is_empty() {
            crate::survival_tasks::settle_deaths(self, &fallen, crate::survival_tasks::DeathCause::Void);
        }
        self.failed_scratch = failed;
    }
}
