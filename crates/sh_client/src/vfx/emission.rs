use glam::{Quat, Vec3};
use sh_assets::cubemitter::{OriginShape, ScalarCurve};

use super::{ActiveEmitter, CubParticle, ParticleSystem};

pub(super) const VIEW_RADIUS: f32 = 170.0;

//按归一化时间采样三个分量，发射偏移与角度默认均为零。
fn sample_xyz(curves: &[Option<ScalarCurve>; 3], t: f32, r: [f32; 3]) -> Vec3 {
    Vec3::from_array(std::array::from_fn(|i| curves[i].as_ref().map_or(0.0, |c| c.sample(t, r[i]))))
}

//把空心长方体拆成三组互不重叠的面，按体积分配采样概率。矩形按单位厚度计算。
fn sample_box(size: Vec3, inner: Vec3, u: Vec3) -> Vec3 {
    let inner = inner.min(size);
    let mut pos = (u - Vec3::splat(0.5)) * size;
    if inner.min_element() <= 0.0 { return pos; }
    let weights = (size - inner) * Vec3::new(size.y * size.z, inner.x * size.z, inner.x * inner.y);
    let volume = weights.element_sum();
    if volume <= 0.0 { return pos; }
    let x = u.x * volume;
    let axis = if x < weights.x { 0 } else if x < weights.x + weights.y { 1 } else { 2 };
    let start = [0.0, weights.x, weights.x + weights.y][axis];
    let mut sample = u;
    sample.x = (x - start) / weights[axis];
    for k in 0..3 {
        let unit = sample[k] - 0.5;
        pos[k] = if k < axis { unit * inner[k] } else if k > axis { unit * size[k] }
            else { unit * (size[k] - inner[k]) + unit.signum() * inner[k] * 0.5 };
    }
    pos
}

//局部坐标以 XY 为底面，朝负 Z 发射，方向随后由效果和挂点共同变换。
fn origin_point(shape: OriginShape, u: Vec3) -> Vec3 {
    let ring = |radius: f32, inner: f32, arc: f32| {
        let theta = (u.y - 0.5) * arc;
        let radial = (inner * inner + u.x * (radius * radius - inner * inner)).sqrt();
        Vec3::new(theta.sin(), theta.cos(), 0.0) * radial
    };
    match shape {
        OriginShape::Point => Vec3::ZERO,
        OriginShape::Rectangle { width, height, inner } => {
            let mut p = sample_box(Vec3::new(width, height, 1.0), Vec3::new(inner[0], inner[1], 1.0), u);
            p.z = 0.0;
            p
        }
        OriginShape::Cuboid { size, inner } => sample_box(size.into(), inner.into(), u),
        OriginShape::Cylinder { height, radius, inner, arc } => {
            ring(radius, inner, arc) + Vec3::Z * (height * (u.z - 0.5))
        }
        OriginShape::Sphere { radius, inner, arc } => {
            let radial = (inner.powi(3) + u.x * (radius.powi(3) - inner.powi(3))).cbrt();
            let z = 2.0 * u.z - 1.0;
            (ring(1.0, 1.0, arc) * (1.0 - z * z).sqrt() + Vec3::Z * z) * radial
        }
        OriginShape::Cone { radius, inner, angle, height } => {
            let h = u.z * height;
            ring(radius + h * angle.tan(), inner, std::f32::consts::TAU) - Vec3::Z * h
        }
    }
}

impl ParticleSystem {
    //依次推进本帧跨过的每个循环，分数发射量留到下一帧。远处的轨道也按时走过爆发点。
    pub(super) fn advance_emitters(&mut self, dt: f32, camera: Vec3) {
        let mut emitters = std::mem::take(&mut self.active_emitters);
        emitters.retain_mut(|em| {
            let radius = if em.titan { 680.0 } else { VIEW_RADIUS };
            let visible = em.camera_offset.is_some() || em.origin.distance_squared(camera) <= radius * radius;
            let (delay, mut time) = em.flight.as_ref().map_or((0.0, dt), |link| (link.delay, link.span));
            if time <= 0.0 { return true; }
            let mut frame_time = delay + (-em.elapsed).max(0.0);
            if em.elapsed < 0.0 {
                time += em.elapsed;
                em.elapsed = time.min(0.0);
                if time < 0.0 { return true; }
            }
            if let Some(remaining) = &mut em.remaining {
                if *remaining <= 0.0 { return false; }
                time = time.min(*remaining);
                *remaining -= time;
            }
            let period = self.defs[em.def_idx].duration_sec;
            let repeat = em.looping && !em.force_one_shot;
            if em.elapsed >= period && repeat {
                em.elapsed %= period;
                em.next_burst = self.defs[em.def_idx].rate.bursts.partition_point(|key| key.time < em.elapsed);
            }
            loop {
                let step = time.min((period - em.elapsed).max(0.0));
                let end = em.elapsed + step;
                //同一帧内的多个爆发点独立取样，保留各自的坐标和出生时间。
                while let Some(&key) = self.defs[em.def_idx].rate.bursts.get(em.next_burst).filter(|key| key.time <= end) {
                    em.next_burst += 1;
                    if visible {
                        let n = key.min + ((key.max - key.min + 1) as f32 * self.rand_f32()) as u32;
                        self.emit_particles(em, n as usize, frame_time, (key.time - em.elapsed).max(0.0), 0.0);
                    }
                }
                let r = self.rand_f32();
                if let Some(rate) = &self.defs[em.def_idx].rate.continuous {
                    let t = (em.elapsed + step * 0.5) / period;
                    let speed = rate.sample(t, r).max(0.0);
                    let pending = em.emit_acc;
                    em.emit_acc += speed * step;
                    let count = em.emit_acc.floor() as usize;
                    em.emit_acc -= count as f32;
                    if visible && count > 0 && speed > 0.0 {
                        let interval = 1.0 / speed;
                        self.emit_particles(em, count, frame_time, (1.0 - pending) * interval, interval);
                    }
                }
                em.elapsed = end;
                frame_time += step;
                if end < period { break; }
                if !repeat { return false; }
                em.elapsed = 0.0;
                em.next_burst = 0;
                time -= step;
                if time <= 0.0 { break; }
            }
            em.remaining.is_none_or(|time| time > 0.0)
        });
        self.active_emitters = emitters;
    }

    //直接触发的场景效果沿用朝上的世界坐标。
    pub(super) fn spawn_burst_from_def(&mut self, def: usize, origin: Vec3, count: usize, scale: f32) {
        self.emit_particles(&ActiveEmitter::new(def, origin, scale), count, 0.0, 0.0, 0.0);
    }

    //按发射时点在局部坐标中采样平移和旋转，再挂到对应的场景位置。
    fn emit_particles(&mut self, em: &ActiveEmitter, count: usize, frame_time: f32, delay: f32, interval: f32) {
        let def_idx = em.def_idx;
        let lamp = match em.scene {
            Some(super::scenery::Slot::Lamp(id)) => Some(id),
            _ => None,
        };
        for i in 0..count {
            let offset_time = delay + i as f32 * interval;
            let sample = Vec3::new(self.rand_f32(), self.rand_f32(), self.rand_f32());
            let axis_rand = [self.rand_f32(), self.rand_f32(), self.rand_f32()];
            let phi = self.rand_f32() * std::f32::consts::TAU;
            let age = self.rand_f32();
            let speed = self.rand_f32();
            let def = &self.defs[def_idx];
            let t = (em.elapsed + offset_time) / def.duration_sec;
            let angles = sample_xyz(&def.rotation, t, axis_rand) * (std::f32::consts::PI / 180.0);
            let (origin, facing) = em.flight.as_ref().map_or((em.origin, em.rotation), |link|
                link.sample(&self.flight_segments, frame_time + offset_time));
            let rotation = if angles == Vec3::ZERO { facing } else {
                facing * Quat::from_euler(glam::EulerRot::XYZ, angles.x, angles.y, angles.z)
            };
            //偏心挂点随发射器旋转，已经发出的水滴保持出生时的位置。
            let offset = rotation * (sample_xyz(&def.translation, t, axis_rand) + origin_point(def.origin, sample));
            let theta = def.angle_deg.sample(t, axis_rand[0]).to_radians();
            let dir = if theta == 0.0 { rotation * Vec3::NEG_Z } else {
                let (sin, cos) = theta.sin_cos();
                let (y, x) = phi.sin_cos();
                rotation * Vec3::new(sin * x, sin * y, -cos)
            };
            let max_age = def.lifetime_sec.sample(t, age);
            if max_age <= 0.0 { continue; }
            self.geometry.push(CubParticle {
                def_idx, lamp, pos: origin + offset, dir,
                base_speed: def.speed_start.sample(t, speed),
                vel_extra: Vec3::ZERO,
                //飞行轨道上的闪电片段沿出生位置的飞行段定向，转弯时保留前段姿态。
                base_rotation: if em.flight.is_some() && def.mesh.is_some() { rotation } else { Quat::IDENTITY },
                base_scale: def.scale_start.sample(t, sample.x) * em.scale_mult,
                base_color: def.color_start.sample(sample.y),
                axis_rand, age: -(frame_time + offset_time), max_age,
            });
        }
    }
}
