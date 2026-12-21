use super::{MapMarks, MarkFace, MiningCut, Paint};
use crate::camera::{Frustum, OrbitCamera};
use crate::terrain_vision::BuildingCut;
use crate::ui::SelectedTarget;
use glam::Vec3;
use sh_sim::GameWorld;

impl MapMarks {
    //沿实际待行路线绘制方向箭头，选中炉民或小队时只看对应路线。
    pub(crate) fn citizen_paths(&mut self, world: &GameWorld, camera: &OrbitCamera, frustum: &Frustum,
        cut: &MiningCut, buildings: &BuildingCut, selected: Option<SelectedTarget>) {
        let eye = camera.eye_position();
        let right = camera.flat_right();
        for c in &world.citizens {
            if c.owner != world.viewer || c.golem.is_some() || c.is_incapacitated() || c.path.is_empty() {
                continue;
            }
            let paint = match selected {
                Some(SelectedTarget::Citizen(id)) if c.id != id => continue,
                Some(SelectedTarget::Party(id)) if c.party != Some(id) => continue,
                Some(SelectedTarget::Citizen(_) | SelectedTarget::Party(_)) => Paint::new([255, 211, 82], 225, 0, 0.0),
                _ => Paint::new([90, 225, 255], 175, 0, 0.0),
            };
            let mut from = c.pos;
            for &cell in &c.path {
                let to = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                let start = std::mem::replace(&mut from, to);
                let delta = to - start;
                if delta.length_squared() < 0.01 || !frustum.intersects_aabb(start.min(to) - 0.3, start.max(to) + 0.3) {
                    continue;
                }
                //客机按同步的折点拆分长直线，逐格应用地形剖切。
                let count = delta.abs().max_element().round().max(1.0) as u32;
                let step = delta / count as f32;
                let mut side = Vec3::new(step.z, 0.0, -step.x).try_normalize().unwrap_or(right) * 0.34;
                if step.cross(side).dot(eye - start) < 0.0 { side = -side; }
                for i in 0..count {
                    let p = start + step * i as f32;
                    let target = (p + step).floor().as_ivec3();
                    if !cut.entity_visible(target) || buildings.hidden(world, target) { continue; }
                    let origin = p + Vec3::Y * 0.065 + step * 0.18 - side * 0.5;
                    self.visible.push(MarkFace::new(origin, side, step * 0.65, 16, paint));
                }
            }
        }
    }
}
