use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::biomes::Mount;
use crate::{GameWorld, VoxelWorld};
use super::WalkPose;
pub mod flight;
mod fire;
mod destruction;
pub use fire::{Fireball, Flame};

//记录停驻点或最后离鞍的位置，盘旋动作由各端在该点附近连续播放。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Perch {
    pub pos: Vec3,
    pub yaw: f32,
    pub bonded: bool,
    #[serde(default)]
    pub fire_drake: bool,
    #[serde(default)]
    pub circling: bool,
}

//姿态携带骑手的喷火方向，命中与伤害由房主统一计算。
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct MountPose {
    //本次骑乘的实际秒数，旁观端据此还原两次输入间隔。
    pub ride_time: f32,
    pub pos: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub bank: f32,
    pub phase: f32,
    pub spread: f32,
    pub flap: f32,
    pub tuck: f32,
    pub brake: f32,
    pub pet: f32,
    pub ridden: bool,
    pub bonded: bool,
    pub airborne: bool,
    #[serde(default)]
    pub fire_drake: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breath_pitch: Option<f32>,
    #[serde(default)]
    pub fireball: bool,
    #[serde(skip)]
    pub breath_age: f32,
}

impl MountPose {
    //绕胸口旋转，鞍座与模型使用同一个参考点。
    pub fn rotation(self) -> Quat {
        Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(-self.pitch) * Quat::from_rotation_z(self.bank)
    }

    //平滑的上下起伏只加在飞行时。
    pub fn center(self) -> Vec3 {
        self.pos + Vec3::Y * (1.8 - self.phase.cos() * self.flap * 0.09)
    }

    //客户端和房主都检查动作范围及伙伴所在的空间。
    pub(super) fn valid(self, world: &GameWorld) -> bool {
        world.mount_spec().is_some_and(|s| !self.fire_drake || s.fire_drake.is_some())
            && self.breath_pitch.is_none_or(|p| self.ridden && self.fire_drake && p.abs() <= Self::AIM_LIMIT)
            && self.ride_time.is_finite() && self.ride_time >= 0.0
            && self.pos.is_finite() && self.yaw.is_finite()
            && self.phase.is_finite() && self.bank.abs() <= 1.1 && self.pitch.abs() <= 1.3
            && [self.spread, self.flap, self.tuck, self.brake, self.pet].into_iter().all(|v| (0.0..=1.0).contains(&v))
            && if self.airborne { self.ridden && open(&world.terrain, self.pos) }
                else { can_perch(&world.terrain, self.pos) }
    }
}

impl From<Perch> for MountPose {
    fn from(p: Perch) -> Self {
        Self { pos: p.pos, yaw: p.yaw, bonded: p.bonded, fire_drake: p.fire_drake, ..Self::default() }
    }
}

impl GameWorld {
    //当前地图只引用伙伴所属群系的资源，不替换地形和生态。
    pub fn mount_slot(&self) -> u8 {
        self.resources.biomes[self.biome.slot as usize].mount_slot
    }

    //骑乘控制、飞行和联机校验使用同一份参数。
    pub fn mount_spec(&self) -> Option<&Mount> {
        self.resources.biomes[self.mount_slot() as usize].mount.as_ref()
    }

    //房主用最后收到的骑乘姿态确定盘旋起点，召回到地面时结束盘旋。
    pub fn set_walker(&mut self, owner: u8, walk: Option<WalkPose>) {
        let previous = match walk {
            Some(pose) => self.walkers.insert(owner, pose),
            None => self.walkers.remove(&owner),
        }.and_then(|w| w.mount);
        let current = walk.and_then(|w| w.mount);
        let anchor = match (current, previous) {
            (Some(m), _) if !m.airborne => m,
            (None, Some(m)) if m.ridden => m,
            _ => return,
        };
        if let Some(p) = self.players.iter_mut().find(|p| p.player_id == owner) {
            p.perch = Some(Perch {
                pos: anchor.pos, yaw: anchor.yaw, bonded: anchor.bonded, fire_drake: anchor.fire_drake,
                circling: current.is_none(),
            });
        }
    }

}

//检测身体与骑手通道，飞越拱门时不能只比较最高地表。
pub fn open(t: &VoxelWorld, p: Vec3) -> bool {
    let lo = (p - Vec3::new(1.15, 0.0, 1.15)).floor().as_ivec3();
    let hi = (p + Vec3::new(1.15, 5.4, 1.15)).floor().as_ivec3();
    (lo.x..=hi.x).all(|x| (lo.z..=hi.z).all(|z|
        (lo.y..=hi.y).all(|y| !t.is_blocked(x,y,z) && !t.get(x,y,z).is_water())))
}

//前后爪都要有平整干燥的落脚点，房屋上方须留有起飞净空。
pub fn can_perch(t: &VoxelWorld, p: Vec3) -> bool {
    if !open(t,p) { return false; }
    let c = p.floor().as_ivec3();
    (-2..=2).all(|x| (-2..=2).all(|z| {
        t.is_solid_support(c.x+x, c.y-1, c.z+z)
            && (0..7).all(|dy| !t.is_blocked(c.x+x,c.y+dy,c.z+z))
    }))
}
