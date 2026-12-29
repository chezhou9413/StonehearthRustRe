use glam::Vec3;
use sh_assets::vanilla::enemy_moves::{EnemyRanged, EnemyShot, ShotMotion};
use sh_assets::vanilla::jobs::FlightSpec;
use sh_assets::vanilla::VanillaData;

use super::flight;
use crate::combat::{CombatProjectile, CombatTarget, HostileUnit, ProjectileAttack};
use crate::{AnimState, SimEvent};

impl AnimState {
    //动作状态同时决定模型剪辑、客户端音轨和手部特效。
    pub fn enemy_shot(motion: ShotMotion) -> Self {
        match motion {
            ShotMotion::Bow => Self::BowShot,
            ShotMotion::Forehand => Self::MeleeSwing,
            ShotMotion::Backhand => Self::MeleeBackhand,
            ShotMotion::ChromaticBurst => Self::DragonChromaticBurst,
            ShotMotion::FireBurst => Self::DragonFireBurst,
            ShotMotion::IceBurst => Self::DragonIceBurst,
            ShotMotion::NatureBurst => Self::DragonNatureBurst,
        }
    }
}

impl HostileUnit {
    //战斗和显示按相同的模板及主手选择远程动作。
    pub fn ranged<'a>(&self, data: &'a VanillaData) -> Option<&'a EnemyRanged> {
        //模组怪物按自己模板里的主手判断远程，不再受基础形态的种类限制。
        let mod_unit = self.template.as_deref().is_some_and(|key| key.starts_with("mod/"));
        if !self.kind.is_ranged() && !mod_unit { return None; }
        self.tuning(data)?.moves.ranged(self.id)
    }

    //起手时已确定目标和动作序号，收势结束前不能再次攻击。
    pub(super) fn aim(&mut self, weapon: &EnemyRanged) {
        let shot = weapon.action(self.id, self.swing_count);
        self.melee_pose = Some((AnimState::enemy_shot(shot.motion), shot.clip.end));
        self.attack_anim_timer = shot.clip.end;
        self.attack_cd = shot.cooldown.max(shot.clip.end);
    }

    //防御会替换当前动作，被打断的出手不会延迟到防御结束后补发。
    pub(super) fn active_shot<'a>(&self, weapon: Option<&'a EnemyRanged>) -> Option<&'a EnemyShot> {
        let (state, _) = self.melee_pose?;
        let shot = weapon?.action(self.id, self.swing_count);
        (state == AnimState::enemy_shot(shot.motion)).then_some(shot)
    }

    //目标离场、停战或撤退时结束瞄准。
    pub(super) fn cancel_aim(&mut self) {
        self.melee_pose = None;
        self.attack_anim_timer = 0.0;
        self.target_citizen = None;
        self.siege_aim = None;
    }

    //瞄准阶段持续转向锁定的居民。倒计时跨过生效帧的那一步只出手一次。
    pub(super) fn release_at(&mut self, shot: &EnemyShot, previous: f32, target: Vec3, now: f32, dt: f32) -> Option<f32> {
        let mark = shot.clip.end - shot.release;
        if previous <= mark { return None; }
        let dir = target - Vec3::from_array(self.pos);
        if dir.x != 0.0 || dir.z != 0.0 { self.yaw = dir.x.atan2(dir.z); }
        flight::release_time(previous, mark, now, dt)
    }
}

//飞行实体使用本次动作的出手点、速度、受击高度与护甲倍率。
pub(super) fn launch(
    m: &HostileUnit, target: CombatTarget, pos: Vec3, spec: FlightSpec,
    pierce: f32, next: &mut u32, events: &mut Vec<SimEvent>, launched_at: f32,
) -> CombatProjectile {
    let from = flight::origin(spec, Vec3::from_array(m.pos), m.yaw);
    let (vel, defense) = flight::aim_at(spec, from, pos, Vec3::ZERO);
    CombatProjectile {
        id: flight::launch(next, events, from, launched_at),
        launched_at,
        pos: from.to_array(),
        vel, defense,
        target,
        target_height: spec.height,
        kind: spec.kind,
        attack: ProjectileAttack::Enemy { pierce },
        shooter_id: m.id, rules: spec.rules, pierced: Vec::new(),
    }
}
