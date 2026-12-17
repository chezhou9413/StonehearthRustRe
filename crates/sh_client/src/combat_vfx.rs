use glam::{Mat4, Quat, Vec3};
use sh_sim::CombatEffect;

use crate::mesh::InstanceRaw;

//短时战斗效果只存发生位置和年龄，复用现有的发光实例批次。
#[derive(Default)]
pub struct CombatVisuals(Vec<(CombatEffect, f32)>);

impl CombatVisuals {
    //已有飞行模型或粒子轨道的事件无需叠加短线。
    pub fn emit(&mut self, effect: CombatEffect, delay: f32) {
        if duration(effect) > 0.0 {
            self.0.push((effect, -delay));
        }
    }

    //只在世界时间流逝时推进，暂停可定格当前效果。
    pub fn advance(&mut self, dt: f32) {
        self.0.retain_mut(|(effect, age)| {
            *age += dt;
            *age < duration(*effect)
        });
    }

    //绘制近身动作和治疗等短时反馈。
    pub fn collect(&self, out: &mut Vec<InstanceRaw>) {
        for &(effect, age) in &self.0 {
            let t = age / duration(effect);
            match effect {
                CombatEffect::Cast { from, to } => {
                    let dir = (to - from).normalize_or_zero();
                    let start = from + Vec3::Y * 1.3;
                    let tip = start + dir * (0.7 + 1.4 * t);
                    streak(out, start, tip, 0.17 * (1.0 - t), [0.55, 0.69, 1.0], t);
                }
                CombatEffect::Attack { from, to, .. } => {
                    let forward = Vec3::new(to.x - from.x, 0.0, to.z - from.z).normalize_or_zero();
                    let side = Vec3::Y.cross(forward);
                    let center = from + Vec3::Y * 1.25;
                    let reach = from.distance(to).clamp(1.0, 2.0);
                    let point = |u: f32| {
                        let angle = -1.0 + u * 2.0;
                        center + reach * (forward * angle.cos() + side * angle.sin()) + Vec3::Y * (0.4 - u * 0.55)
                    };
                    let end = (0.3 + t * 1.2).min(1.0);
                    for i in 0..5 {
                        let a = (end - (5-i) as f32 * 0.075).max(0.0);
                        let b = (end - (4-i) as f32 * 0.075).max(0.0);
                        streak(out, point(a), point(b), 0.06 + i as f32 * 0.018, [0.85, 0.94, 1.0], t);
                    }
                }
                event => {
                    let (color, count, spread) = match event {
                        CombatEffect::Cleave { .. } => ([1.0, 0.42, 0.22], 12, 1.55),
                        CombatEffect::Heal { .. } => ([0.28, 1.0, 0.62], 6, 0.65),
                        CombatEffect::TrapTrigger { .. } => ([1.0, 0.74, 0.28], 9, 0.95),
                        CombatEffect::Defeat { .. } => ([0.87, 0.65, 0.43], 10, 1.4),
                        CombatEffect::Attack { .. }
                        | CombatEffect::Block { .. }
                        | CombatEffect::Parry { .. }
                        | CombatEffect::Dodge { .. }
                        | CombatEffect::Impact { .. }
                        | CombatEffect::SurfaceImpact { .. }
                        | CombatEffect::FireHit { .. }
                        | CombatEffect::SlowHit { .. }
                        | CombatEffect::MonsterAttack { .. }
                        | CombatEffect::Cast { .. }
                        | CombatEffect::TauntShout { .. }
                        | CombatEffect::TurretFire { .. } => unreachable!(),
                    };
                    let center = if matches!(event, CombatEffect::TrapTrigger { .. }) {
                        event.origin()
                    } else {
                        event.origin() + Vec3::Y * 1.1
                    };
                    for i in 0..count {
                        let angle = i as f32 * 2.39996;
                        let dir = Vec3::new(angle.cos(), 0.28 + (i % 3) as f32 * 0.35, angle.sin());
                        let tip = center + dir * spread * (0.26 + t);
                        streak(out, tip - dir * (0.34 - 0.18 * t), tip, 0.10, color, t);
                    }
                }
            }
        }
    }
}

//返回额外绘制的持续时间，零表示由实体和资源轨道直接表现。
fn duration(effect: CombatEffect) -> f32 {
    match effect {
        //怪物起手跟随骨架效果，到接触时再让命中事件产生火花。
        CombatEffect::MonsterAttack { .. }
        | CombatEffect::Attack { ranged: true, .. }
        | CombatEffect::TurretFire { .. }
        | CombatEffect::Block { .. }
        | CombatEffect::Parry { .. }
        | CombatEffect::Dodge { .. }
        | CombatEffect::Impact { .. }
        | CombatEffect::SurfaceImpact { .. }
        | CombatEffect::FireHit { .. }
        | CombatEffect::SlowHit { .. }
        | CombatEffect::TauntShout { .. } => 0.0,
        CombatEffect::Attack { .. } | CombatEffect::Cast { .. } => 0.27,
        CombatEffect::Cleave { .. }
        | CombatEffect::TrapTrigger { .. } => 0.45,
        CombatEffect::Heal { .. }
        | CombatEffect::Defeat { .. } => 0.55,
    }
}

//将单位立方体沿首尾两点拉伸为一段亮线。
fn streak(out: &mut Vec<InstanceRaw>, a: Vec3, b: Vec3, width: f32, color: [f32; 3], age: f32) {
    let v = b - a;
    let length = v.length();
    if length < 0.001 { return; }
    let mat = Mat4::from_scale_rotation_translation(Vec3::new(width, width, length),
        Quat::from_rotation_arc(Vec3::Z, v / length), (a + b) * 0.5)
        * Mat4::from_translation(Vec3::splat(-0.5));
    out.push(InstanceRaw { model: mat.to_cols_array_2d(), tint: [color[0], color[1], color[2], (1.0 - age).max(0.0)] });
}
