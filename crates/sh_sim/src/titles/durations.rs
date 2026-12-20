use crate::{AnimState, CitizenRace, CitizenTask, GameWorld, calendar::TICKS_PER_HOUR, mod_combat::Unit};
use sh_assets::vanilla::weather::exposure::Kind;

impl GameWorld {
    //只在跨过完整游戏分钟时采样。每小时的模拟步数不整除 60，按余数判界避免累计误差。
    pub(crate) fn step_title_durations(&mut self) {
        if self.resources.titles.population.is_empty() || self.tick_count == 0
            || (self.tick_count % TICKS_PER_HOUR * 60) % TICKS_PER_HOUR >= 60 { return; }
        let r = self.resources.clone();
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            if c.race == CitizenRace::Construct { continue; }
            let unit = Unit::citizen(c.id);
            let cell = c.cell_pos();
            let thirst = r.needs.iter().enumerate()
                .any(|(n, need)| need.drink_satiety && self.mod_need_level(c.id, n) <= need.threshold);
            let sleeping = matches!(c.task, CitizenTask::Sleep { .. }) && matches!(c.anim_state, AnimState::Sleep | AnimState::SleepFlat);
            let mut freezing = false;
            let mut sunstroke = false;
            let mut whiteout = false;
            for effect in c.weather_effects() {
                match effect.kind {
                    Kind::Air if effect.rank == -3 => freezing = true,
                    Kind::Heatstroke => sunstroke = true,
                    Kind::Whiteout => whiteout = true,
                    _ => {}
                }
            }
            let samples = [
                ("buffs_duration/starving", c.food_energy <= r.meal_rules().starving),
                ("buffs_duration/swimming", self.terrain.is_deep_water_swim(cell.x, cell.y, cell.z)),
                ("buffs_duration/sleep", sleeping),
                ("buffs_duration/thirst", thirst),
                ("buffs_duration/freezing", freezing),
                ("buffs_duration/sunstroke", sunstroke),
                ("buffs_duration/whiteout", whiteout),
            ];
            for (key, active) in samples {
                if active { self.record_stat(i, key, 1); }
            }
            //同一统计的不同来源只累计一分钟，效果层数不会放大时长。
            for (key, slots) in &r.abilities.timed_statuses {
                if slots.iter().any(|&slot| self.mod_state.battle.status(unit, slot, self.tick_count).1 > 0) {
                    self.record_stat(i, key, 1);
                }
            }
        }
    }
}
