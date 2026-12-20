use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::{AnimState, Citizen, CitizenTask, GameWorld, MAX_TOWNS};

pub const REACH: f32 = 4.5;
pub const TOUCH: f32 = 2.8;
pub const EYE: f32 = 1.7;
pub const RESPONSE_SECS: f32 = 3.0;

//玩家身份沿用连接编号，动作和目标只随本次漫步姿态传递。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WalkPose {
    pub feet: [f32; 3],
    pub yaw: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reaction: Option<Reaction>,
}

pub type Walkers = [Option<WalkPose>; MAX_TOWNS];

impl WalkPose {
    //房主只接受近处能看到的居民和三种互动，目标无效时仍保留漫步幽灵。
    pub fn validated(mut self, world: &GameWorld) -> Option<Self> {
        let feet = Vec3::from_array(self.feet);
        let cell = feet.floor().as_ivec3();
        if !self.yaw.is_finite() || !feet.is_finite() || !world.terrain.in_bounds(cell.x, cell.y, cell.z) {
            return None;
        }
        self.reaction = self.reaction.filter(|r| {
            if !matches!(r.action, AnimState::Wave | AnimState::Talk | AnimState::TalkDelighted)
                || !(0.0..RESPONSE_SECS).contains(&r.age) { return false; }
            let eye = feet + Vec3::Y * EYE;
            world.citizens.iter().find(|c| c.id == r.citizen).is_some_and(|c| {
                let head = c.pos + Vec3::Y * 1.55;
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
        if self.action == AnimState::TalkDelighted { TOUCH + 0.45 } else { REACH + 0.5 }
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
        self.walkers.iter().enumerate().find_map(|(player, pose)| {
            let walk = pose.as_ref()?;
            let r = walk.reaction?;
            if r.citizen != c.id || !c.can_respond_to_walk() || self.campaigns.titan.snared(c.id) { return None; }
            Some((player, Vec3::from_array(walk.feet), r))
        })
    }

    //客机短暂断流时继续按现实时间收尾，不能让居民永久停工。
    pub fn advance_remote_reactions(&mut self, dt: f32) {
        for (id, pose) in self.walkers.iter_mut().enumerate() {
            if id == self.viewer as usize { continue; }
            if let Some(pose) = pose && let Some(r) = &mut pose.reaction {
                r.age += dt;
                if r.age >= RESPONSE_SECS { pose.reaction = None; }
            }
        }
    }
}
