use glam::{Mat4, Vec3};
use sh_sim::AnimState;

use crate::camera::OrbitCamera;
use crate::mesh::InstanceRaw;
use crate::model_cache::{CitizenRigKind, CitizenTemplate, ModelCache};
use crate::motion::{Pose, Reaction};

pub(super) const DURATION: f32 = 1.55;

//起手和收手采用相同的缓入曲线。
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Reaction {
    //空闲时转身挥手、说话或表示开心。正在工作和走路的居民保留原动作，只转头回应。
    pub(super) fn respond(self, pose: &mut Pose, models: &ModelCache, rig: CitizenRigKind) -> Mat4 {
        let strength = ease(self.age / 0.22) * ease((DURATION - self.age) / 0.32);
        let delta = self.viewer - pose.pos;
        let angle = delta.x.atan2(delta.z) - pose.yaw;
        let turn = angle.sin().atan2(angle.cos());
        let mut look = turn.clamp(-0.65, 0.65) * strength;
        if pose.anim_state == AnimState::Idle && !pose.swimming {
            pose.yaw += turn * strength;
            look = 0.0;
            let (clip, _, available) = models.anim_for_state(rig, self.action);
            if available {
                pose.prev_anim_state = pose.anim_state;
                pose.prev_anim_time = pose.anim_time;
                pose.anim_state = self.action;
                pose.anim_time = self.age * clip.duration_sec() / DURATION;
                pose.anim_blend = strength;
            }
        }
        let beat = self.age * std::f32::consts::TAU * 1.6;
        let pat = self.action == AnimState::TalkDelighted;
        let nod = if pat { 0.17 - 0.11 * beat.cos() } else { 0.13 * beat.sin() };
        let tilt = if pat { 0.13 * beat.sin() } else { 0.0 };
        Mat4::from_rotation_y(look) * Mat4::from_rotation_x(nod * strength) * Mat4::from_rotation_z(tilt * strength)
    }

    //手套从镜头右下方伸向实际头部网格，沿头顶轻抚两次，再收回视野外。
    pub(super) fn pat(self, camera: &OrbitCamera, models: &ModelCache, tpl: &CitizenTemplate,
                      root: Mat4, parts: &[Mat4]) -> Option<[InstanceRaw; 5]> {
        if self.action != AnimState::TalkDelighted || self.age >= DURATION { return None; }
        let (head, bone) = tpl.parts.iter().zip(parts).find(|(part, _)| part.bone_name == "head")?;
        let mesh = &models.body.meshes[head.mesh];
        let crown = ((mesh.model_min + mesh.model_max) * 0.5).with_y(mesh.model_max.y);
        let top = (root * *bone).transform_point3(crown);
        let eye = camera.eye_position();
        let reach = ease(self.age / 0.32) * ease((DURATION - self.age) / 0.35);
        let stroke = ((self.age - 0.32) / 0.88).clamp(0.0, 1.0) * std::f32::consts::TAU * 2.0;
        let start = camera.view_matrix().inverse().transform_point3(Vec3::new(0.72, -1.15, -0.68));
        let touch = top + Vec3::Y * (0.12 + 0.05 * stroke.cos())
            + camera.flat_right() * (0.12 + 0.23 * stroke.sin()) - camera.flat_forward() * 0.16;
        let wrist = Mat4::from_translation(start.lerp(touch, reach)) * Mat4::from_rotation_y(camera.yaw)
            * Mat4::from_rotation_y(0.48) * Mat4::from_rotation_x(0.15 + 0.1 * stroke.cos());
        let block = |center: Vec3, size: Vec3, tint| InstanceRaw {
            model: (wrist * Mat4::from_translation(center - size * 0.5) * Mat4::from_scale(size)).to_cols_array_2d(),
            tint,
        };
        let leather = [0.83, 0.53, 0.25, 0.0];
        let cuff = [0.13, 0.33, 0.39, 0.0];
        let sleeve = wrist.transform_point3(Vec3::Z * 0.28);
        let elbow = start.lerp(eye, 0.18);
        let arm = Mat4::look_at_rh(sleeve, elbow, Vec3::Y).inverse()
            * Mat4::from_translation(Vec3::new(-0.14, -0.13, -sleeve.distance(elbow)))
            * Mat4::from_scale(Vec3::new(0.28, 0.26, sleeve.distance(elbow)));
        Some([
            block(Vec3::ZERO, Vec3::new(0.39, 0.18, 0.42), leather),
            block(Vec3::new(-0.22, -0.04, 0.02), Vec3::new(0.13, 0.15, 0.21), leather),
            block(Vec3::Z * 0.24, Vec3::new(0.37, 0.28, 0.16), cuff),
            block(Vec3::Z * 0.17, Vec3::new(0.39, 0.29, 0.055), [0.94, 0.63, 0.19, 0.0]),
            InstanceRaw { model: arm.to_cols_array_2d(), tint: cuff },
        ])
    }
}
