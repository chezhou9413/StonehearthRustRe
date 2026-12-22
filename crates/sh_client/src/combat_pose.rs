use glam::{Quat, Vec3};
use sh_assets::rig::{BonePose, RigSkeleton};
use sh_sim::AnimState;

//缺少动作剪辑时，根据姿势调整身体倾角和肩部摆动。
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
