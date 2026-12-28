use sh_assets::i18n::{self as lang, ExpectText as _};
mod sandstorm;
pub(crate) mod exposure;
pub(crate) use exposure::NpcClimate;

use crate::{CombatEffect, GameWorld, SimEvent, WeatherKind};
use crate::buffs::BuffKind;
use crate::calendar::{SIM_SECONDS_PER_HOUR, TICKS_PER_HOUR};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

//存档保留天气模拟的全部时钟和已触发的警告。
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize)]
pub struct WeatherEvents {
    //当天和随后三天使用群系天气目录下标，零表示基础天气。
    #[serde(default)]
    pub(crate) variants: [u8; 4],
    snow_amount: f64,
    strike_wait: f32,
    pasture_clock: f32,
    exposure_wait: f32,
    #[serde(skip)]
    npc_check: bool,
    cold_warning: crate::PlayerSet,
    rainbow_pending: bool,
    pub rainbow: Option<Vec3>,
    pub sandstorm: Option<sandstorm::Sandstorm>,
}

//客机只使用天气变体、积雪和画面中的彩虹及沙带。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherView {
    variants: [u8; 4],
    snow: f32,
    rainbow: Option<Vec3>,
    storm: Option<([Option<Vec3>; 26], Vec3)>,
}

impl WeatherEvents {
    //不发送雷击倒计时、牧场检查和低温伤害计时。
    pub fn view(&self) -> WeatherView {
        WeatherView { variants: self.variants, snow: self.snow_amount as f32, rainbow: self.rainbow,
            storm: self.sandstorm.map(|s| (s.fronts, s.direction)) }
    }
}

impl From<WeatherView> for WeatherEvents {
    //客机只恢复可见效果，不推进气象模拟。
    fn from(view: WeatherView) -> Self {
        Self { variants: view.variants, snow_amount: f64::from(view.snow), rainbow: view.rainbow,
            sandstorm: view.storm.map(|(fronts, direction)| sandstorm::Sandstorm::display(fronts, direction)),
            ..Self::default() }
    }
}

impl GameWorld {
    //地表积雪由模拟统一结算，切换天气和季节时保留。
    pub fn snow_amount(&self) -> f32 {
        self.weather_events.snow_amount as f32
    }

    //进入新天气时只重置上一场天气的临时效果。
    pub(crate) fn begin_weather_effects(&mut self) {
        self.weather_events = WeatherEvents { snow_amount: self.weather_events.snow_amount,
            variants: self.weather_events.variants, ..Default::default() };
        match self.weather {
            WeatherKind::Thunderstorm | WeatherKind::Titanstorm => self.schedule_lightning(),
            WeatherKind::Sandstorm => self.start_sandstorm(),
            WeatherKind::Lucky => {
                self.weather_events.rainbow_pending = true;
                for citizen in &mut self.citizens {
                    if citizen.guts >= self.resources.max_guts() && !citizen.is_incapacitated() {
                        citizen.hp = citizen.max_hp;
                        self.events.push(SimEvent::Combat(CombatEffect::Heal { pos: citizen.pos }));
                    }
                    citizen.buffs.apply(BuffKind::Lucky, 24.0 * SIM_SECONDS_PER_HOUR, 0);
                }
            }
            _ => {}
        }
    }

    //风暴开场雷击密集，泰坦现身后改为每一至四十游戏分钟一次。
    fn schedule_lightning(&mut self) {
        let roll = self.next_rand_f32();
        let minutes = match self.weather {
            WeatherKind::Titanstorm if self.campaigns.titan.arriving() => 0.5 + roll,
            WeatherKind::Titanstorm => 1.0 + roll * 39.0,
            _ => 15.0 + roll * 30.0,
        };
        self.weather_events.strike_wait = minutes * SIM_SECONDS_PER_HOUR / 60.0;
    }

    //模拟层确定落点，主机和客机均消费同一个雷击事件。
    pub(crate) fn step_weather_effects(&mut self, dt: f32) {
        //每四游戏分钟按当时的天气结算。按整刻判断跨界，避免把 43.2 刻舍入后长期漂移。
        const SNOW_MINUTES: u64 = 4;
        if self.tick_count * 60 % (TICKS_PER_HOUR * SNOW_MINUTES) < 60 {
            let delta = self.weather_definition(self.weather).snow_accumulation_per_minute * SNOW_MINUTES as f64;
            self.weather_events.snow_amount = (self.weather_events.snow_amount + delta).clamp(0.0, 1.0);
        }
        self.step_pasture_weather(dt / SIM_SECONDS_PER_HOUR);
        self.step_exposure(dt);
        match self.weather {
            WeatherKind::Sandstorm => self.step_sandstorm(dt),
            WeatherKind::Thunderstorm | WeatherKind::Titanstorm => {
                self.weather_events.strike_wait -= dt;
                if self.weather_events.strike_wait <= 0.0 {
                    self.schedule_lightning();
                    self.strike_lightning();
                }
            }
            WeatherKind::Lucky => {
                if (6.5..17.0).contains(&self.calendar.hour) && self.weather_events.rainbow_pending {
                    self.weather_events.rainbow_pending = false;
                    self.place_rainbow();
                }
                if self.calendar.hour >= 17.0 {
                    self.weather_events.rainbow = None;
                }
            }
            _ => {}
        }
    }

    //天气按间隔检查顶棚。状态续期时保留下一次扣血时间。
    fn step_pasture_weather(&mut self, hours: f32) {
        use sh_assets::vanilla::weather::exposure::Livestock;
        let snowy = matches!(self.weather, WeatherKind::Snow | WeatherKind::SnowSunny | WeatherKind::Blizzard);
        let rules = &self.resources.herding;
        let custom = self.resources.vanilla.as_ref().and_then(|v|
            v.ecology.biome(self.biome).weather[self.weather_slot(self.weather, 0)].exposure.as_ref());
        let effect = custom.and_then(|r| r.at(self.calendar.hour, self.calendar.is_night)).and_then(|r| {
            if self.calendar.is_night { r.livestock_night.or(r.livestock) } else { r.livestock }
        }).or_else(|| (snowy && custom.is_none()).then_some(Livestock {
            rank: -1, speed: rules.cold_speed, reproduction: rules.cold_reproduction, renewal: 1.0,
            hours: rules.cold_hours, pulse: rules.cold_pulse_hours, immediate: rules.cold_immediate,
            percentage: false, damage: f32::from(rules.cold_damage), minimum: 0.0,
        }));
        let mut check = None;
        if let Some(effect) = effect {
            let interval = custom.map_or(20.0, |r| r.minutes) / 60.0;
            self.weather_events.pasture_clock += hours;
            if self.weather_events.pasture_clock >= interval {
                self.weather_events.pasture_clock -= interval;
                check = Some(effect);
            }
        }
        let mut alerts = Vec::new();
        let mut deaths = false;
        for a in &mut self.livestock {
            if (a.climate.is_none() && check.is_none()) || a.is_egg(&self.resources) { continue; }
            //牧场寝具提供保暖，其他天气仍按实际顶棚判定。
            if let Some(new) = check && !(new.rank < 0 && a.has_warm_bed())
                && !self.terrain.has_roof(Vec3::from_array(a.pos).floor().as_ivec3()) {
                if a.climate.is_none_or(|old| old.rank != new.rank) {
                    a.climate_pulse = if new.immediate { 0.0 } else { new.pulse };
                }
                a.climate_left = new.hours;
                a.climate = Some(new);
            }
            let Some(active) = a.climate else { continue };
            a.climate_pulse -= hours.min(a.climate_left);
            a.climate_left = (a.climate_left - hours).max(0.0);
            if a.climate_left == 0.0 { a.climate = None; }
            if active.damage == 0.0 || a.climate_pulse > 0.0 { continue; }
            a.climate_pulse += active.pulse;
            let mut loss = active.damage;
            if active.percentage {
                let max_hp = f32::from(a.stage(&self.resources).animal.as_ref().unwrap().health);
                loss = (max_hp * loss).round().max(1.0).min((f32::from(a.hp) - max_hp * active.minimum).max(0.0));
            }
            if loss < 1.0 { continue; }
            a.hp = a.hp.saturating_sub(loss as u8);
            let dead = a.hp == 0;
            deaths |= dead;
            if let Some(pasture) = self.pasture_zones.iter().find(|z| z.id == a.pasture_id) {
                let owner = pasture.owner;
                if dead || !self.weather_events.cold_warning.contains(owner) {
                    self.weather_events.cold_warning.insert(owner);
                    alerts.push((owner, a.kind.label(), dead, a.pos, active.rank > 0));
                }
            }
        }
        if deaths {
            self.livestock.retain(|a| a.hp > 0);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
        for (owner, kind, dead, pos, hot) in alerts {
            let danger = if hot { lang::tr("sim.weather_events.high_temperature") } else { lang::tr("sim.weather_events.cold") };
            let title = if dead { lang::trf("sim.weather_events.one_died", &[format_args!("{kind}"), format_args!("{danger}")]) } else { lang::trf("sim.weather_events.cattle_animals", &[format_args!("{danger}")]) };
            let id = self.push_bulletin(crate::BulletinKind::Alert, title,
                "i18n(sim.weather_events.bad_weather_harm_open_air)".into(),
                None, Vec::new());
            if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
                b.recipient = Some(owner);
                b.focus_pos = Some(pos);
            }
        }
    }

    //居民和地面按 1 比 25 抽取，屋顶遮挡居民，水面不产生地面撞击。
    fn strike_lightning(&mut self) {
        let ground = self.next_rand_u32() % 26 != 0;
        let pos = if !ground {
            if self.game_mode == crate::embark::GameModeKind::Peaceful || self.citizens.is_empty() {
                return;
            }
            let i = self.next_rand_u32() as usize % self.citizens.len();
            let c = &self.citizens[i];
            let p = c.cell_pos();
            if c.is_incapacitated() || self.terrain.has_roof(p) {
                return;
            }
            let pos = c.pos;
            crate::scheduler::interrupt_citizen_task(self, i, false);
            if !self.citizens[i].buffs.has(BuffKind::Lightning) {
                self.record_stat(i, "buffs_gained/lightning", 1);
            }
            let c = &mut self.citizens[i];
            c.buffs.apply(BuffKind::Lightning, SIM_SECONDS_PER_HOUR / 3.0, 0);
            self.apply_citizen_damage(i, 30.0);
            pos
        } else {
            let x = (self.next_rand_u32() % self.terrain.size_x() as u32) as i32;
            let z = (self.next_rand_u32() % self.terrain.size_z() as u32) as i32;
            if self.weather != WeatherKind::Titanstorm && let Some(tree) = self.harvest_nodes.iter().find(|n| {
                !n.depleted && n.kind.is_tree() && n.kind.drop_resource(&self.resources, self.biome).is_some()
                    && (n.cell.x - x).abs() <= 3 && (n.cell.z - z).abs() <= 3
            }) {
                let (id, cell, kind, pos) = (tree.id, tree.cell, tree.kind, tree.pos);
                let count = tree.durability.ceil() as usize;
                if let Some((min, max)) = tree.collision_bounds() {
                    self.terrain.remove_collision_box(min, max);
                }
                self.finish_harvest_removals(&[id].into_iter().collect());
                let item = kind.drop_resource(&self.resources, self.biome).expect_text("sim.weather_events.trees_should_have_harvest");
                crate::scheduler::spawn_drops_around(self, cell, item, count);
                self.events.push(SimEvent::HarvestComplete { owner: self.territory_at(pos), pos, kind, berry_sound: false });
                pos
            } else {
                if !self.terrain.is_dry_ground(x, z) { return; }
                let Some(y) = self.terrain.surface_y(x, z) else { return };
                Vec3::new(x as f32 + 0.5, (y + 1) as f32, z as f32 + 0.5)
            }
        };
        let alternate = self.next_rand_u32() % 2 == 0;
        self.events.push(SimEvent::LightningStrike { pos, corrupted: self.weather == WeatherKind::Titanstorm, ground, alternate });
    }

    //彩虹落在城外可通行的干地，金罐会在彩虹消失后留在原地。
    fn place_rainbow(&mut self) {
        let Some(data) = self.resources.vanilla.clone() else { return };
        let uri = &data.treasure.lucky_pot;
        let rid = self.resources.find(uri).expect_text("sim.weather_events.we_checked_lucky_gold_cans");
        let (sx, sz) = (self.terrain.size_x(), self.terrain.size_z());
        let mut candidates = Vec::new();
        for z in (2..sz - 2).step_by(4) {
            for x in (2..sx - 2).step_by(4) {
                let Some(y) = self.terrain.surface_y(x, z) else { continue };
                let cell = IVec3::new(x, y + 1, z);
                if !self.terrain.is_dry_ground(x, z) || !self.terrain.is_walkable(x, y + 1, z)
                    || self.players.iter().any(|p| p.is_camp_placed && Vec3::from_array(p.camp_center).distance_squared(cell.as_vec3()) < 24.0 * 24.0)
                { continue; }
                candidates.push(cell);
            }
        }
        //随机取出候选点，只对取到的位置检查完整的碰撞盒。
        while !candidates.is_empty() {
            let cell = candidates.swap_remove(self.next_rand_u32() as usize % candidates.len());
            if !self.treasure_fits(rid, cell, 0.0) { continue; }
            let blocks = self.resources.get(rid).meta.furniture.as_ref().is_some_and(|s| s.blocks_walk);
            self.dev_instant_place_furniture(0, uri.clone(), cell, 0.0, blocks);
            self.weather_events.rainbow = self.furniture.last().map(|f| f.pos);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
            return;
        }
    }
}
