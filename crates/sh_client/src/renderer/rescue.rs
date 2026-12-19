use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;

use glam::{Mat4, Quat, Vec3};
use sh_sim::{AnimState, CitizenTask, GameWorld, nav::FastIdMap};

use super::prepare::VisibleCitizen;
use crate::model_cache::ModelCache;
use crate::motion::mounted_yaw;

//伤员相对救援者横向躺卧。只取挂点的旋转与位置，身体尺寸仍由伤员自己的骨架决定。
pub(super) fn attach(world: &GameWorld, models: &ModelCache, visible: &mut [VisibleCitizen],
    furniture: &HashMap<u32, usize>, patients: &FastIdMap<usize>) {
    if patients.is_empty() { return; }
    let rules = &world.resources.sleep_rules().rescue;
    for i in 0..visible.len() {
        let carrier = &visible[i];
        let c = &world.citizens[carrier.index];
        let CitizenTask::Rescue { target_citizen_id, stage, bed_id, dest_cell, .. } = c.task else { continue; };
        let Some(&patient) = patients.get(&target_citizen_id) else { continue; };
        let pose = carrier.pose;
        let lifting = stage == 0;
        if lifting && !pose.anim_state.is_pickup() { continue; }
        let body = &models.citizen_templates[carrier.template];
        let entity = Mat4::from_scale_rotation_translation(Vec3::splat(body.render_scale), Quat::from_rotation_y(pose.yaw), pose.pos);
        let grip = models.sample_citizen_carry_matrix_for(body.rig_kind, &pose, entity);
        let (_, rotation, mut pos) = grip.to_scale_rotation_translation();
        let mut rotation = rotation * Quat::from_rotation_y(-FRAC_PI_2);
        let patient = &mut visible[patient];
        if lifting || matches!(pose.anim_state, AnimState::LowerPatient | AnimState::LowerPatientOnBed) {
            //前一段是双臂交接，后续是伤员翻身。松手后固定到床铺挂点或营地地面。
            let t = (pose.anim_time / rules.pickup_seconds).clamp(0.0, 1.0);
            let weight = t * t * (3.0 - 2.0 * t);
            let (location, yaw, weight) = if lifting {
                (patient.pose.pos, patient.pose.yaw, 1.0 - weight)
            } else if let Some(id) = bed_id {
                let Some(&slot) = furniture.get(&id) else { continue; };
                let bed = &world.furniture[slot];
                (bed.mounted_position(&world.resources), mounted_yaw(bed.yaw), weight)
            } else {
                (dest_cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5), pose.yaw - FRAC_PI_2, weight)
            };
            pos = pos.lerp(location, weight);
            rotation = rotation.slerp(Quat::from_rotation_y(yaw), weight);
            patient.pose.anim_state = if lifting { AnimState::Lifted } else { AnimState::Lowered };
            patient.pose.anim_time = pose.anim_time;
            patient.pose.anim_blend = 1.0;
        }
        patient.grabbed = Some(Mat4::from_rotation_translation(rotation, pos));
    }
}
