use sh_assets::i18n::ExpectText as _;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::{CitizenTask, GameWorld};
use crate::calendar::{SUNRISE_HOUR, SUNSET_END_HOUR};
use crate::scheduler::{interrupt_citizen_task, try_push_stand_cell};

mod lighting;
mod rest;
pub use lighting::Lighting;
pub(crate) use lighting::dispatch;
pub(crate) use rest::{choose, choose_for, fire_at, rest_by_fire, seats};

//落营火塘和可搬迁火塘沿用同一套燃烧状态，常燃炉台不消耗木料。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FireState {
    #[default]
    None,
    Cold,
    Fueled,
    Lit,
    Permanent,
}

impl FireState {
    //落营、家具安装和城镇升级共用实体定义中的燃烧策略。
    pub(crate) fn from_entity(resources: &crate::ResourceCatalog, uri: &str) -> Self {
        match resources.find(uri).and_then(|id| resources.get(id).meta.lamp.as_ref()) {
            Some(lamp) if lamp.is_firepit && lamp.light_policy == "always_on" => Self::Permanent,
            Some(lamp) if lamp.is_firepit => Self::Cold,
            _ => Self::None,
        }
    }

    //普通灯具没有围炉位置。
    pub fn is_pit(self) -> bool { self != Self::None }

    //画面、声音、照明与休闲活动使用同一个判断。
    pub fn is_lit(self) -> bool { matches!(self, Self::Lit | Self::Permanent) }

    //天亮和搬离时清掉已投入的燃料，常燃炉台不受影响。
    pub(crate) fn extinguish(&mut self) {
        if matches!(self, Self::Lit | Self::Fueled) { *self = Self::Cold; }
    }
}

//每轮派工只收集一次当前可用的火塘，搬迁蓝图和未建成的家具不参与。
#[derive(Clone, Copy)]
pub(crate) struct Pit {
    id: u32,
    owner: u8,
    pos: Vec3,
    state: FireState,
    furniture: Option<usize>,
}

impl Pit {
    //营地火塘占三格见方，成品家具沿原始占地找外围工位。
    fn stands(self, world: &GameWorld) -> Vec<IVec3> {
        if let Some(fi) = self.furniture { return world.installation_stands(&world.furniture[fi]); }
        let p = self.pos.floor().as_ivec3();
        let mut cells = Vec::new();
        for offset in -1..=1 {
            for edge in [-2, 2] {
                try_push_stand_cell(&world.terrain, p.x + offset, p.z + edge, p.y, &mut cells);
                try_push_stand_cell(&world.terrain, p.x + edge, p.z + offset, p.y, &mut cells);
            }
        }
        cells
    }

    //交付燃料和完成点火分别写入世界，读档或换人后不重复消耗。
    fn set(self, world: &mut GameWorld, state: FireState) {
        if let Some(fi) = self.furniture {
            world.furniture[fi].fire = state;
        } else {
            world.props.iter_mut().find(|p| p.id == self.id).unwrap().fire = state;
        }
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }
}

impl GameWorld {
    //安装完毕且仍在场的火塘才可以点火和围坐。
    fn firepits(&self) -> impl Iterator<Item = Pit> + '_ {
        self.props.iter().filter(|p| p.fire.is_pit()).map(|p| Pit {
            id: p.id, owner: p.owner, pos: p.pos, state: p.fire, furniture: None,
        }).chain(self.furniture.iter().enumerate().filter(|(_, f)| f.fire.is_pit() && f.built && !f.should_restock)
            .map(|(i, f)| Pit { id: f.id, owner: f.owner, pos: f.pos, state: f.fire, furniture: Some(i) }))
    }

    //每座火塘的日出和日落闹钟独立错开，读档后仍沿用同一时刻。
    fn wants_fire(&self, id: u32) -> bool {
        if self.dark_weather() { return true; }
        let hour = self.calendar.hour;
        let night = self.calendar.is_night;
        let since = hour - if night { SUNSET_END_HOUR } else { SUNRISE_HOUR };
        if !(0.0..1.0).contains(&since) { return night; }
        let limit = self.resources.vanilla.as_ref().expect_text("sim.firepit.fire_pond_needs_alarm_clock").firepit.alarm_jitter_minutes;
        let max_seconds = u32::from(limit) * 60;
        if since * 3600.0 >= max_seconds as f32 { return night; }
        let seed = self.world_seed ^ self.calendar.elapsed_days.wrapping_mul(0x9e3779b9) ^ id ^ u32::from(night).rotate_left(16);
        let delay = seed.wrapping_mul(1664525).wrapping_add(1013904223) % (max_seconds + 1);
        if since * 3600.0 < delay as f32 { !night } else { night }
    }

    //日出或暗天结束时熄火。在途的点火任务立即归还木料。
    pub(crate) fn update_firepits(&mut self) {
        if !self.is_dark_for_lamps() {
            let expired: Vec<_> = self.firepits().filter(|p| matches!(p.state, FireState::Lit | FireState::Fueled)
                && !self.wants_fire(p.id)).collect();
            for pit in expired { pit.set(self, FireState::Cold); }
        }
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            let cancel = match c.task {
                CitizenTask::LightFire(job) => !self.wants_fire(job.pit) || !self.firepits().any(|p|
                    p.id == job.pit && p.owner == c.work_player() && !p.state.is_lit()),
                CitizenTask::AdmireFire { pit, .. } => !self.firepits().any(|p|
                    p.id == pit && p.owner == c.owner && p.state.is_lit()),
                _ => false,
            };
            if cancel { interrupt_citizen_task(self, i, false); }
        }
    }

    //火塘搬迁后原站位失效，退还在途燃料并让居民从新址重新寻找生火和休息位置。
    pub(crate) fn release_firepit_visitors(&mut self, id: u32) {
        for i in 0..self.citizens.len() {
            let using = match self.citizens[i].task {
                CitizenTask::LightFire(job) => job.pit == id,
                CitizenTask::AdmireFire { pit, .. } => pit == id,
                _ => false,
            };
            if using { interrupt_citizen_task(self, i, false); }
        }
    }

    //一座火塘至多安排一名点火工。
    pub(crate) fn unassigned_fires(&self) -> Vec<Pit> {
        if !self.is_dark_for_lamps() { return Vec::new(); }
        self.firepits().filter(|p| !p.state.is_lit() && self.wants_fire(p.id) && !self.citizens.iter().any(|c|
            matches!(c.task, CitizenTask::LightFire(job) if job.pit == p.id))).collect()
    }
}
