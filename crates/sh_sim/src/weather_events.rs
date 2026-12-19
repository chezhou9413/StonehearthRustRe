mod sandstorm;

use crate::{CombatEffect, GameWorld, SimEvent, WeatherKind};
use crate::buffs::BuffKind;
use crate::calendar::{SIM_SECONDS_PER_HOUR, TICKS_PER_HOUR};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

//存档和联机快照共用积雪、雷击时刻、彩虹位置与沙尘前沿。
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize)]
pub struct WeatherEvents {
    snow_amount: f64,
    strike_wait: f32,
    pasture_clock: f32,
    cold_warning: u8,
    rainbow_pending: bool,
    pub rainbow: Option<Vec3>,
    pub sandstorm: Option<sandstorm::Sandstorm>,
}

impl GameWorld {
    //地表积雪由模拟统一结算，切换天气和季节时保留。
    pub fn snow_amount(&self) -> f32 {
        self.weather_events.snow_amount as f32
    }

    //进入新天气时只重置上一场天气的临时效果。
    pub(crate) fn begin_weather_effects(&mut self) {
        self.weather_events = WeatherEvents { snow_amount: self.weather_events.snow_amount, ..Default::default() };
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

    //雪天每二十分钟检查遮蔽，续期只刷新受冻状态，保留下一次扣血的时间。
    fn step_pasture_weather(&mut self, hours: f32) {
        let snowy = matches!(self.weather, WeatherKind::Snow | WeatherKind::SnowSunny | WeatherKind::Blizzard);
        let mut check = false;
        if snowy {
            self.weather_events.pasture_clock += hours;
            if self.weather_events.pasture_clock >= 20.0 / 60.0 {
                self.weather_events.pasture_clock -= 20.0 / 60.0;
                check = true;
            }
        }
        let mut alerts = Vec::new();
        let mut deaths = false;
        let rules = &self.resources.herding;
        for a in &mut self.livestock {
            if (a.cold_left <= 0.0 && !check) || a.is_egg(&self.resources) { continue; }
            let p = Vec3::from_array(a.pos).floor().as_ivec3();
            let exposed = check && !self.terrain.has_roof(p);
            if a.cold_left <= 0.0 && !exposed { continue; }
            if exposed {
                if a.cold_left <= 0.0 {
                    a.cold_pulse = if rules.cold_immediate { 0.0 } else { rules.cold_pulse_hours };
                }
                a.cold_left = rules.cold_hours;
            }
            a.cold_pulse -= hours.min(a.cold_left);
            a.cold_left = (a.cold_left - hours).max(0.0);
            if a.cold_pulse > 0.0 { continue; }
            a.cold_pulse += rules.cold_pulse_hours;
            a.hp = a.hp.saturating_sub(rules.cold_damage);
            let dead = a.hp == 0;
            deaths |= dead;
            if let Some(pasture) = self.pasture_zones.iter().find(|z| z.id == a.pasture_id) {
                let owner = pasture.owner;
                if dead || self.weather_events.cold_warning & (1 << owner) == 0 {
                    self.weather_events.cold_warning |= 1 << owner;
                    alerts.push((owner, a.kind.label(), dead, a.pos));
                }
            }
        }
        if deaths {
            self.livestock.retain(|a| a.hp > 0);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
        for (owner, kind, dead, pos) in alerts {
            let title = if dead { format!("一只{kind}冻死了") } else { "牧场动物受冻".into() };
            let id = self.push_bulletin(crate::BulletinKind::Alert, title,
                "雪天露天的动物会减速、损失生命并延长繁育周期。请为牧场搭建顶棚。".into(),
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
                let item = kind.drop_resource(&self.resources, self.biome).expect("树木应有采集产物");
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
        let rid = self.resources.find(uri).expect("加载时已核对幸运金罐");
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
