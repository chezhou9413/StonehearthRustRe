use glam::Vec3;
use serde::{Deserialize, Serialize};

mod cats;
use cats::Cat;
mod dragon;
pub use dragon::DragonGuard;
mod hestia;
use hestia::HestiaVisit;
use crate::campaigns_step::EVT_DRAGONBORN;
use crate::ecology::{BulletinKind, CritterKind, WildCritter};
use crate::embark::GameModeKind;
use crate::entity::CitizenRace;
use crate::resources::SimEvent;
use crate::world::GameWorld;

//各来访事件独立抽取，来客、截止时间和本次守卫的敌群编号一起存档。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Visits {
    next_cat: f32,
    cat_seen: [bool; 2],
    cats: [Option<Cat>; 2],
    pub(crate) koda_chats: usize,
    next_hestia: f32,
    hestia: Option<HestiaVisit>,
    next_dragon: f32,
    pub dragon_guard: Option<DragonGuard>,
}

//持续时间使用游戏日历，暂停和加速均跟随世界。
fn visit_hour(world: &GameWorld) -> f32 {
    world.calendar.total_day() as f32 * 24.0 + world.calendar.hour
}

impl Visits {
    //同一场来访的下一句通过当前公告编号衔接，其他任务不会接管对话窗口。
    pub fn dialog_bulletin(&self, event: u32) -> Option<u32> {
        match event {
            crate::campaigns_step::EVT_HESTIA => self.hestia.as_ref().map(|v| v.bulletin),
            EVT_DRAGONBORN => self.dragon_guard.map(|g| g.bulletin).filter(|id| *id != 0),
            _ => None,
        }
    }

    //营地猫只在拜访期间出现在概况中。
    pub fn cats_active(&self) -> bool {
        self.cats.iter().any(Option::is_some)
    }

    //破门或撤离后，显示、声音和寻路同时移除闸门。
    pub fn dragon_gate(&self) -> Option<DragonGuard> {
        self.dragon_guard.filter(|g| g.visible() && g.gate_hp.is_some())
    }

    //城门属于剧情实体，联机只收到剧情变化时也要更新门洞通行状态。
    pub fn sync_dragon_gate(&self, previous: &Visits, terrain: &mut crate::voxel_world::VoxelWorld) {
        let old = previous.dragon_gate();
        let new = self.dragon_gate();
        if old.map(|g| g.gate_id) == new.map(|g| g.gate_id) { return; }
        if let Some(g) = old { g.set_gate(terrain, false); }
        if let Some(g) = new { g.set_gate(terrain, true); }
    }

    //走访城镇的客人可以触发门扇感应，固定在石台上的剧情实体除外。
    pub fn guests(&self) -> impl Iterator<Item = VisitorPose> + '_ {
        self.hestia.iter().flat_map(HestiaVisit::actors)
    }

    //来客的移动、发言和注视方向与剧情时钟同步。
    pub fn actors(&self) -> impl Iterator<Item = VisitorPose> + '_ {
        self.guests().chain(self.dragon_guard.filter(DragonGuard::visible).into_iter().flat_map(DragonGuard::actors))
    }
}

//剧情来客不占用本城岗位，客户端根据当前姿态选取骨骼动作。
pub struct VisitorPose {
    pub qb: &'static str,
    pub position: [f32; 3],
    pub scale: f32,
    pub yaw: Option<f32>,
    pub moving: bool,
    pub gesturing: bool,
    pub time: f32,
}

impl VisitorPose {
    //固定物和站立的来客默认朝向营地。
    fn standing(qb: &'static str, position: [f32; 3], scale: f32) -> Self {
        Self { qb, position, scale, yaw: None, moving: false, gesturing: false, time: 0.0 }
    }
}

impl GameWorld {
    //猫、赫斯提亚和龙王按各自的原版等待区间与权重生成。
    pub(crate) fn step_story_visits(&mut self, dt: f32) {
        let now = visit_hour(self);
        if self.campaigns.visits.cats_active() { self.step_visiting_cats(now, dt); }
        if let Some(guard) = self.campaigns.visits.dragon_guard { self.check_dragon_guard(guard); }
        self.step_hestia(dt, now);
        //每个原版生成器激活时就抽取一次，以后按自身日历间隔再次抽取。
        if now >= self.campaigns.visits.next_cat && self.campaigns.visits.cat_seen != [true; 2] {
            self.campaigns.visits.next_cat = now + 40.0 + self.next_rand_f32() * 8.0;
            let roll = self.next_rand_u32() % 400;
            if roll < 2 && !self.campaigns.visits.cat_seen[roll as usize] { self.visit_cat(roll as usize, now); }
        }
        if self.city_tier(0) < 2 { return; }
        if now >= self.campaigns.visits.next_hestia {
            self.campaigns.visits.next_hestia = now + 48.0;
            if self.next_rand_u32() % 50 == 0 { self.start_hestia(now); }
        }
        if self.game_mode != GameModeKind::Peaceful && now >= self.campaigns.visits.next_dragon {
            self.campaigns.visits.next_dragon = now + 36.0 + self.next_rand_f32() * 8.0;
            if self.next_rand_u32() % 50 == 0 && self.start_dragonborn_visit(now) {
                self.campaigns.visits.next_dragon = f32::MAX;
            }
        }
    }

    //守护猫与科达是独立来客，只有破壳后的幼龙会认领最近的居民。
    fn spawn_story_pet(&mut self, kind: CritterKind, pos: [f32; 3]) -> u32 {
        let nest = Vec3::from_array(pos);
        let companion = if kind == CritterKind::CopperWhelp {
            self.citizens.iter().filter(|c| c.owner == 0)
                .min_by(|a, b| a.pos.distance_squared(nest).total_cmp(&b.pos.distance_squared(nest))).map(|c| c.id)
        } else { None };
        let id = self.alloc_entity_id();
        let identity = companion.map(|who| self.name_pet(kind, who));
        self.wild_critters.push(WildCritter {
            pasture_visit: None,
            growth_left: 0.0, wool_left: 0.0,
            id, kind, pos, yaw: 0.0, wander_target: pos, pet_of: companion, identity, handler: None, lure: None, poultry: None, hunt: None,
            pet: Some(crate::PetState::new(&self.resources, id, false)),
            idle_timer: 0.0, anim_time: 0.0, moving: false, path: Default::default(),
        });
        self.events.push(SimEvent::StoryPetArrived { pos: nest });
        id
    }
}
