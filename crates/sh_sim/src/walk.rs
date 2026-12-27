use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
pub mod mount;

use crate::{AnimState, Citizen, CitizenTask, GameWorld, PlayerId};

pub const REACH: f32 = 4.5;
pub const TOUCH: f32 = 1.75;
pub const EYE: f32 = 2.3;
pub const FACE: f32 = 1.95;
pub const CLIMB_SPEED: f32 = 3.2;
pub const RESPONSE_SECS: f32 = 3.0;

//沿最短方向转身，跨过正负半圈时保持角度连续。
pub fn yaw_delta(from: f32, to: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let delta = (to - from) % TAU;
    if delta > PI { delta - TAU } else if delta < -PI { delta + TAU } else { delta }
}

//模拟与画面按同一个方向插值，避免在半圈处反向。
pub fn lerp_yaw(from: f32, to: f32, t: f32) -> f32 {
    from + yaw_delta(from, to) * t
}

//站直时视线略高于居民，穿过矮门或上方有楼板时给近裁剪面留出净空。
pub fn eye_ceiling(feet: Vec3, blocked: impl Fn(IVec3) -> bool) -> f32 {
    let cell = feet.floor().as_ivec3();
    for h in [2, 3] {
        let above = cell + IVec3::Y * h;
        if blocked(above) { return above.y as f32 - 0.18; }
    }
    feet.y + EYE + 0.65
}

//玩家身份沿用连接编号，动作和目标只随本次漫步姿态传递。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WalkPose {
    pub feet: [f32; 3],
    pub yaw: f32,
    #[serde(default)]
    pub climbing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reaction: Option<Reaction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mount: Option<mount::MountPose>,
}

//只同步正在漫步的玩家，按编号排序以保持回应顺序一致。
pub type Walkers = std::collections::BTreeMap<PlayerId, WalkPose>;

impl WalkPose {
    //房主只接受近处能看到的居民和三种互动，目标无效时仍保留漫步幽灵。
    pub fn validated(mut self, world: &GameWorld) -> Option<Self> {
        let feet = Vec3::from_array(self.feet);
        let cell = feet.floor().as_ivec3();
        if !self.yaw.is_finite() || !feet.is_finite() || (!world.terrain.in_bounds(cell.x, cell.y, cell.z)
            && !(world.terrain.layer_at(cell.x, cell.z) && (0..world.terrain.size_y()).contains(&cell.y)
                && !world.terrain.landscape_support(cell.x, cell.y, cell.z))) {
            return None;
        }
        self.mount = self.mount.filter(|m| m.valid(world) && (!m.ridden || m.bonded && m.pos.distance(feet) < 6.0));
        self.reaction = self.reaction.filter(|r| {
            if self.mount.is_some_and(|m| m.ridden) { return false; }
            if self.climbing { return false; }
            if !matches!(r.action, AnimState::Wave | AnimState::Talk | AnimState::TalkDelighted)
                || !(0.0..RESPONSE_SECS).contains(&r.age) { return false; }
            let ceiling = eye_ceiling(feet, |p| world.terrain.is_blocked(p.x, p.y, p.z));
            let eye = feet.with_y((feet.y + EYE).min(ceiling));
            world.citizens.by_id(r.citizen).is_some_and(|c| {
                let head = c.pos + Vec3::Y * FACE;
                c.can_respond_to_walk() && !world.campaigns.titan.snared(c.id)
                    && eye.distance_squared(head) <= r.reach().powi(2) && world.terrain.has_line_of_sight(eye, head)
            })
        });
        Some(self)
    }
}

//面向玩家期间保留原任务、路径、预约和工具。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Reaction {
    pub citizen: u32,
    pub action: AnimState,
    pub age: f32,
}

impl Reaction {
    //开始后给双方少许移动余量，避免在触及距离边缘反复打断。
    pub fn reach(self) -> f32 {
        if self.action == AnimState::TalkDelighted { TOUCH + 0.16 } else { REACH + 0.5 }
    }
}

impl Citizen {
    //不打断战斗、救护、卧床、攀爬或正在使用床椅的居民。
    pub fn can_respond_to_walk(&self) -> bool {
        self.hp > 0.0 && !self.is_incapacitated() && !self.recuperating_on_ground
            && !self.task.resting_from_injury() && !self.is_combat_anim_locked()
            && !self.buffs.has(crate::buffs::BuffKind::Lightning)
            && !matches!(self.task, CitizenTask::Fight { .. } | CitizenTask::Panic { .. }
                | CitizenTask::Sleep { .. } | CitizenTask::AwaitExit { .. } | CitizenTask::Rescue { .. }
                | CitizenTask::HealPatient { .. } | CitizenTask::ClericCare { .. } | CitizenTask::Teleport { .. })
            && !matches!(self.anim_state, AnimState::Sleep | AnimState::SleepFlat | AnimState::GoToSleep
                | AnimState::LieDown | AnimState::Carried | AnimState::CarriedPanic | AnimState::KnockoutFall
                | AnimState::ClimbUp | AnimState::ClimbDown | AnimState::Swim
                | AnimState::EatChair | AnimState::EatGround | AnimState::SitChair)
    }
}

impl GameWorld {
    //模拟和渲染按同一玩家顺序选择回应对象，途中遇险立即让出控制权。
    pub fn walk_response(&self, c: &Citizen) -> Option<(usize, Vec3, Reaction)> {
        self.walkers.iter().find_map(|(&player, walk)| {
            let r = walk.reaction?;
            if r.citizen != c.id || !c.can_respond_to_walk() || self.campaigns.titan.snared(c.id) { return None; }
            Some((player as usize, Vec3::from_array(walk.feet), r))
        })
    }

    //客机短暂断流时按现实时间收尾，停止喷火并释放互动居民。
    pub fn advance_remote_reactions(&mut self, dt: f32) {
        for (&id, pose) in &mut self.walkers {
            if id == self.viewer { continue; }
            if let Some(m) = &mut pose.mount && m.breath_pitch.is_some() {
                m.breath_age += dt;
                if m.breath_age >= 0.5 { m.breath_pitch = None; }
            }
            if let Some(r) = &mut pose.reaction {
                r.age += dt;
                if r.age >= RESPONSE_SECS { pose.reaction = None; }
            }
        }
    }
}
