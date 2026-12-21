use glam::{Mat4, Quat, Vec3};
use sh_sim::AnimState;

use crate::camera::OrbitCamera;
use crate::mesh::InstanceRaw;
use crate::model_cache::{CitizenRigKind, CitizenTemplate, ModelCache};
use crate::motion::Pose;
use sh_sim::walk::{RESPONSE_SECS, Reaction};

const DURATION: f32 = 1.55;

//起手和收手采用相同的缓入曲线。
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

//先转到玩家面前，回应后保持站姿，结束时再转回原来的工作方向。
pub(super) fn respond(r: Reaction, viewer: Vec3, pose: &mut Pose, models: &ModelCache, rig: CitizenRigKind) -> Mat4 {
    let delta = viewer - pose.pos;
    let angle = delta.x.atan2(delta.z) - pose.yaw;
    let turn = ease(r.age / 0.22) * ease((RESPONSE_SECS - r.age) / 0.25);
    let yaw = pose.yaw + angle.sin().atan2(angle.cos()) * turn;
    *pose = Pose::moving(pose.pos.to_array(), yaw, r.age, false);
    if r.age >= DURATION { return Mat4::IDENTITY; }
    let strength = ease(r.age / 0.22) * ease((DURATION - r.age) / 0.32);
    let (clip, _, available) = models.anim_for_state(rig, r.action);
    if available {
        pose.anim_state = r.action;
        pose.anim_time = r.age * clip.duration_sec() / DURATION;
        pose.anim_blend = strength;
    }
    let beat = r.age * std::f32::consts::TAU * 1.6;
    let pat = r.action == AnimState::TalkDelighted;
    let nod = if pat { 0.17 - 0.11 * beat.cos() } else { 0.13 * beat.sin() };
    let tilt = if pat { 0.13 * beat.sin() } else { 0.0 };
    Mat4::from_rotation_x(nod * strength) * Mat4::from_rotation_z(tilt * strength)
}

//两段袖子都只旋转，肘部朝身体外侧弯曲。手腕超出臂展时停在可及位置。
fn arm(shoulder: Vec3, target: Vec3, right: Vec3) -> (Vec3, [InstanceRaw; 3]) {
    const LENGTH: f32 = 0.84;
    let reach = (target - shoulder).clamp_length_max(2.0 * LENGTH - 0.04);
    let wrist = shoulder + reach;
    let axis = reach.normalize_or_zero();
    let outward = right * 0.82 - Vec3::Y;
    let bend = (outward - axis * outward.dot(axis)).normalize_or_zero();
    let elbow = shoulder + reach * 0.5 + bend * (LENGTH * LENGTH - reach.length_squared() * 0.25).sqrt();
    let sleeve = |a: Vec3, b: Vec3, width, tint| {
        let rotation = Quat::from_rotation_arc(Vec3::Z, (b - a).normalize());
        let size = Vec3::new(width, width, LENGTH);
        let model = Mat4::from_scale_rotation_translation(size, rotation, (a + b) * 0.5)
            * Mat4::from_translation(Vec3::splat(-0.5));
        InstanceRaw { model: model.to_cols_array_2d(), tint }
    };
    let joint = Mat4::from_translation(elbow - Vec3::splat(0.135)) * Mat4::from_scale(Vec3::splat(0.27));
    (wrist, [
        sleeve(shoulder, elbow, 0.29, [0.10, 0.27, 0.34, 0.0]),
        InstanceRaw { model: joint.to_cols_array_2d(), tint: [0.09, 0.23, 0.3, 0.0] },
        sleeve(elbow, wrist, 0.25, [0.13, 0.33, 0.39, 0.0]),
    ])
}

//手套从右下方沿弧线抬起，轻抚两次，袖口和手掌共用同一个手腕关节。
pub(super) fn pat(r: Reaction, camera: &OrbitCamera, models: &ModelCache, tpl: &CitizenTemplate,
                  root: Mat4, parts: &[Mat4]) -> Option<[InstanceRaw; 10]> {
    if r.action != AnimState::TalkDelighted || r.age >= DURATION { return None; }
    let (head, bone) = tpl.parts.iter().zip(parts).find(|(part, _)| part.bone_name == "head")?;
    let mesh = &models.body.meshes[head.mesh];
    let crown = ((mesh.model_min + mesh.model_max) * 0.5).with_y(mesh.model_max.y);
    let top = (root * *bone).transform_point3(crown);
    let eye = camera.eye_position();
    let reach = ease(r.age / 0.32) * ease((DURATION - r.age) / 0.35);
    let stroke = ((r.age - 0.32) / 0.88).clamp(0.0, 1.0) * std::f32::consts::TAU * 2.0;
    let right = camera.flat_right();
    let forward = camera.flat_forward();
    let shoulder = eye + right * 0.46 - Vec3::Y * 0.48 + forward * 0.08;
    let start = camera.view_matrix().inverse().transform_point3(Vec3::new(0.56, -0.94, -0.59));
    let touch = top + Vec3::Y * (0.135 + 0.045 * stroke.cos())
        + right * (0.08 + 0.16 * stroke.sin()) - forward * 0.13;
    let arc = (right * 0.26 + Vec3::Y * 0.24) * (4.0 * reach * (1.0 - reach));
    let rotation = Quat::from_rotation_y(camera.yaw + 0.38) * Quat::from_rotation_x(0.10 + 0.09 * stroke.cos());
    let offset = rotation * Vec3::Z * 0.235;
    let (joint, [upper, elbow, lower]) = arm(shoulder, start.lerp(touch, reach) + arc + offset, right);
    let wrist = Mat4::from_rotation_translation(rotation, joint - offset);
    let block = |center: Vec3, size: Vec3, tint| InstanceRaw {
        model: (wrist * Mat4::from_translation(center - size * 0.5) * Mat4::from_scale(size)).to_cols_array_2d(),
        tint,
    };
    let leather = [0.83, 0.53, 0.25, 0.0];
    let cuff = [0.13, 0.33, 0.39, 0.0];
    let finger = |x, z| block(Vec3::new(x, -0.025, z), Vec3::new(0.105, 0.135, 0.17), leather);
    Some([
        upper, elbow, lower,
        block(Vec3::ZERO, Vec3::new(0.34, 0.17, 0.30), leather),
        block(Vec3::new(-0.19, -0.04, -0.025), Vec3::new(0.105, 0.135, 0.175), leather),
        finger(-0.11, -0.185), finger(0.0, -0.21), finger(0.11, -0.16),
        block(Vec3::Z * 0.225, Vec3::new(0.34, 0.265, 0.17), cuff),
        block(Vec3::Z * 0.155, Vec3::new(0.36, 0.275, 0.055), [0.94, 0.63, 0.19, 0.0]),
    ])
}
