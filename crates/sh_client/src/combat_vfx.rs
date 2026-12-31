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

//宽扇面的每束火焰都从嘴尖发出，内层亮黄，外焰向两侧翻卷并逐渐飘起。
pub(crate) fn flame(out: &mut Vec<InstanceRaw>, fire: sh_sim::walk::mount::Flame, time: f32, terrain: &sh_sim::VoxelWorld) {
    let up = fire.right.cross(fire.dir);
    for (index, (dir, length, _)) in fire.streams(terrain).enumerate() {
        if length < 0.01 { continue; }
        let side = (index as f32 - 6.0) / 6.0;
        let count = (length * 1.25).ceil() as usize;
        for i in 0..count {
            let phase = i as f32 * 2.39996 + index as f32 * 1.618;
            let distance = (time * (42.0 + 3.0 * side) + i as f32 * length / count as f32 + side).rem_euclid(length);
            let t = (distance / fire.range).min(1.0);
            let hot = (1.0 - side.abs() * 0.5) * (1.0 - t);
            let angle = phase + t * 6.0 + time * 2.2;
            let width = fire.width(distance.min(fire.range));
            let spread = up * (angle.sin() * 0.23 + t * 0.07) + fire.right * (angle.cos() * 0.08);
            let spark = i % 5 == 4;
            let (offset, size, trail, color) = if spark {
                (spread * 1.4, 0.085, 0.42, [1.0, 0.56, 0.08])
            } else if i % 2 == 0 {
                (spread * 0.38, 0.18 + width * 0.16, 1.75, [1.0, 0.19 + hot * 0.64, hot * 0.18])
            } else {
                (spread, 0.14 + width * 0.18, 2.1, [1.0, 0.05 + hot * 0.21, 0.012])
            };
            let tip = fire.origin + dir * distance + offset * width;
            let tail = tip - dir * distance.min(trail) - offset * width * 0.32;
            streak(out, tail, tip, size.min(distance + 0.025), color, 0.34 + 0.48 * t * t);
        }
    }
}

//火球由白热内核、旋转外焰和向后散开的火星组成，尾迹始终沿弹道延伸。
pub(crate) fn fireball(out: &mut Vec<InstanceRaw>, ball: &sh_sim::walk::mount::Fireball, time: f32) {
    let (side, up) = ball.dir.any_orthonormal_pair();
    let pos = ball.pos;
    streak(out, pos - ball.dir * 0.55, pos + ball.dir * 0.55, 0.92, [1.0, 0.89, 0.39], 0.0);
    for i in 0..22 {
        let angle = i as f32 * 2.39996 + time * 6.0;
        let axis = side * angle.cos() + up * angle.sin();
        let phase = (time * 4.0 + i as f32 * 0.31).fract();
        if i < 14 {
            let tip = pos + axis * 0.49 + ball.dir * 0.33;
            let base = pos + axis * (0.25 + phase * 0.3) - ball.dir * (1.2 + 1.8 * phase);
            streak(out, base, tip, 0.46, [1.0, 0.13 + 0.31 * phase, 0.018], 0.25);
        } else {
            let spark = pos + axis * (0.6 + 0.75 * phase) - ball.dir * (phase * 4.1);
            streak(out, spark - ball.dir * 0.42, spark, 0.12, [1.0, 0.54, 0.08], phase);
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
pub(crate) fn streak(out: &mut Vec<InstanceRaw>, a: Vec3, b: Vec3, width: f32, color: [f32; 3], age: f32) {
    let v = b - a;
    let length = v.length();
    if length < 0.001 { return; }
    let mat = Mat4::from_scale_rotation_translation(Vec3::new(width, width, length),
        Quat::from_rotation_arc(Vec3::Z, v / length), (a + b) * 0.5)
        * Mat4::from_translation(Vec3::splat(-0.5));
    out.push(InstanceRaw { model: mat.to_cols_array_2d(), tint: [color[0], color[1], color[2], (1.0 - age).max(0.0)] });
}
