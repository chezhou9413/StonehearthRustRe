use super::{OrbitCamera, Space, riding::Riding, set_eye};
use glam::Vec3;
use sh_assets::biomes::Mount;
use sh_sim::{VoxelWorld, walk::{lerp_yaw, yaw_delta}};

//从鞍座向后检查镜头中心和四边，贴崖穿拱时缩短跟拍距离。
fn clearance(space: &Space, seat: Vec3, back: Vec3, length: f32) -> f32 {
    let side = Vec3::Y.cross(back).normalize_or_zero() * 0.26;
    let up = back.cross(side);
    let mut free = length;
    for offset in [Vec3::ZERO, side, -side, up, -up] {
        if let Some(hit) = VoxelWorld::trace_cells(seat + offset, back, free, |p| {
            space.blocked(p) || space.terrain.get(p.x, p.y, p.z).is_water()
        }) {
            free = (hit.distance - 0.36).max(0.0);
        }
    }
    free
}

impl Riding {
    //第一人称提前看向转弯方向，第三人称稍慢于龙身，松开环顾逐渐回正。
    pub(super) fn follow(&mut self, camera: &mut OrbitCamera, space: &Space, spec: &Mount, eye: Vec3, dt: f32) {
        let m = self.pose.unwrap();
        let speed = self.flight.speed;
        let cruise = (speed / spec.cruise).min(1.0);
        let dive = ((speed - spec.cruise) / (spec.dive - spec.cruise).max(1.0)).clamp(0.0, 1.0);
        let ease = 1.0 - (-6.0 * dt).exp();
        self.rush += (cruise * 0.36 + dive * 0.64 - self.rush) * ease;
        if !self.looking {
            let ahead = yaw_delta(m.yaw, self.flight.aim.x).clamp(-0.43, 0.43);
            let (yaw, pitch, rate) = if self.third_person {
                (m.yaw + ahead * 0.20, m.pitch * 0.82 + 0.20, 6.7)
            } else {
                (m.yaw + ahead, self.flight.aim.y + if m.airborne { 0.11 } else { 0.0 }, 13.0)
            };
            let turn = 1.0 - (-rate * dt).exp();
            camera.yaw = lerp_yaw(camera.yaw, yaw, turn);
            camera.pitch += (pitch - camera.pitch) * turn;
        }
        let bank = if self.third_person { 0.12 } else { 0.23 };
        camera.roll += (m.bank * bank - camera.roll) * ease;
        let fov = if self.third_person { 62.0 } else { 70.0 };
        camera.fov_y += ((fov + 19.0 * self.rush).to_radians() - camera.fov_y) * ease;
        self.settle = (self.settle + dt * 2.8).min(1.0);
        let saddle = m.center() + m.rotation() * (Vec3::from_array(spec.seat) - Vec3::Y * 1.8);
        let pivot = eye.lerp(saddle, self.settle * self.settle * (3.0 - 2.0 * self.settle));
        let length = if self.third_person { 13.5 + 2.2 * self.rush } else { 0.0 };
        let mut boom = (camera.distance - 1.0) * (1.0 - ease) + length * ease;
        if boom > 0.02 {
            let back = -camera.flat_forward() * camera.pitch.cos() + Vec3::Y * camera.pitch.sin();
            boom = clearance(space, pivot, back, boom);
        } else { boom = 0.0; }
        //注视点在鞍座前一格，镜头沿视轴平滑拉远。
        set_eye(camera, pivot);
        camera.distance = 1.0 + boom;
    }
}
