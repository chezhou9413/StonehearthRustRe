use glam::{Quat, Vec3};
use sh_assets::rig::{BonePose, RigSkeleton};
use sh_sim::AnimState;

use crate::mesh::{MeshData, build_unit_box_mesh};

// 缺失原版剪辑时的程序兜底姿态：包含倒地放平与肩关节摆臂，杜绝异族倒地仍直立
pub fn arm_pose(rig: &RigSkeleton, action: AnimState, time: f32, bone: &str, mut pose: BonePose) -> BonePose {
    if matches!(action, AnimState::Incapacitated | AnimState::KnockoutFall | AnimState::SleepFlat) {
        let fall = if action == AnimState::KnockoutFall {
            smooth(time / 0.65)
        } else {
            1.0
        };
        let rot = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2 * fall);
        let pivot = Vec3::new(0.0, 2.5, 0.0);
        pose.pos = pivot + rot * (pose.pos - pivot);
        pose.rot = rot * pose.rot;
        return pose;
    }
    if !matches!(
        action,
        AnimState::MeleeSwing
            | AnimState::MeleeBackhand
            | AnimState::MeleeTwoHanded
            | AnimState::MeleeSpin
            | AnimState::PowerSpike
            | AnimState::BowShot | AnimState::BowFast | AnimState::BowDouble
    ) || time >= 0.55
    {
        return pose;
    }
    let (right, part) = if bone == "mainHand" {
        (true, "Hand")
    } else if bone == "offHand" {
        (false, "Hand")
    } else if let Some(part) = bone.strip_prefix("right") {
        (true, part)
    } else if let Some(part) = bone.strip_prefix("left") {
        (false, part)
    } else {
        return pose;
    };
    if !matches!(part, "Arm" | "Hand") && !part.starts_with("Finger") && !part.starts_with("Thumb") {
        return pose;
    }
    let shoulder = if right { "rightShoulder" } else { "leftShoulder" };
    let Some(pivot) = rig.bones.get(shoulder).map(|p| *p - rig.root_pivot) else { return pose; };
    let recover = 1.0 - smooth((time - 0.20) / 0.35);
    let rotation = match action {
        AnimState::MeleeSwing if right => {
            let windup = smooth(time / 0.08);
            let cut = smooth((time - 0.08) / 0.12);
            Quat::from_rotation_y((-0.95 * windup + 2.0 * cut) * recover)
                * Quat::from_rotation_x((-1.8 * windup + 1.0 * cut) * recover)
        }
        AnimState::MeleeSwing => Quat::from_rotation_x(-0.45 * smooth(time / 0.1) * recover),
        _ if right => Quat::from_rotation_y(-0.7 * recover)
            * Quat::from_rotation_x((-1.1 + 0.5 * smooth(time / 0.12)) * recover),
        _ => Quat::from_rotation_x(-1.5 * recover),
    };
    pose.pos = pivot + rotation * (pose.pos - pivot);
    pose.rot = rotation * pose.rot;
    pose
}

//插值曲线在前摇和收势交界处保持速度连续。
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

//以握点为局部原点构造剑柄、护手及剑刃。
pub fn blade_mesh() -> MeshData {
    let mut mesh = MeshData::default();
    segment(&mut mesh, Vec3::NEG_Y * 2.0, Vec3::Y * 1.5, 1.1, [0.25, 0.12, 0.05]);
    segment(&mut mesh, Vec3::new(-2.2, 1.5, 0.0), Vec3::new(2.2, 1.5, 0.0), 0.9, [0.45, 0.30, 0.12]);
    segment(&mut mesh, Vec3::Y * 1.7, Vec3::Y * 12.0, 1.25, [0.66, 0.72, 0.78]);
    segment(&mut mesh, Vec3::Y * 12.0, Vec3::Y * 13.0, 0.72, [0.76, 0.82, 0.88]);
    mesh
}

//用对称弓臂和弦构造弓，整组网格只上传一次。
pub fn bow_mesh() -> MeshData {
    let mut mesh = MeshData::default();
    for side in [-1.0, 1.0] {
        let mid = Vec3::new(0.0, 4.5 * side, -0.8);
        let end = Vec3::new(0.0, 8.0 * side, -3.2);
        segment(&mut mesh, Vec3::ZERO, mid, 1.1, [0.38, 0.20, 0.08]);
        segment(&mut mesh, mid, end, 0.72, [0.48, 0.26, 0.10]);
    }
    segment(&mut mesh, Vec3::new(0.0, -8.0, -3.2), Vec3::new(0.0, 8.0, -3.2), 0.24, [0.72, 0.69, 0.56]);
    mesh
}

//向共享网格追加一段指定方向和颜色的方形截面。
fn segment(mesh: &mut MeshData, start: Vec3, end: Vec3, width: f32, color: [f32; 3]) {
    let local = build_unit_box_mesh(0.0);
    let axis = end - start;
    let rot = Quat::from_rotation_arc(Vec3::Y, axis.normalize());
    let base = mesh.vertices.len() as u32;
    mesh.vertices.extend(local.vertices.into_iter().map(|mut v| {
        let p = Vec3::from_array(v.position) - Vec3::new(0.5, 0.0, 0.5);
        v.position = (start + rot * (p * Vec3::new(width, axis.length(), width))).to_array();
        v.normal = (rot * Vec3::from_array(v.normal)).to_array();
        v.color = color;
        v
    }));
    mesh.indices.extend(local.indices.into_iter().map(|i| base + i));
}
