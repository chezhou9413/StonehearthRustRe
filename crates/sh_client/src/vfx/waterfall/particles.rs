use glam::Vec3;
use sh_sim::VoxelWorld;

use crate::vfx::{CubParticle, ParticleSystem};
use super::GRAVITY;

//涟漪在水面扩散的最长时间。
const MAX_RIPPLE_LIFE: f32 = 1.0;

impl ParticleSystem {
    //按单位时间水量连续取样帧内出生时刻，跳过在帧末前已结束寿命的颗粒。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_waterfall_layer(
        &mut self,
        acc: &mut f32,
        layer: usize,
        bottom: Vec3,
        drop: f32,
        sub_start: f32,
        sub_end: f32,
        dt: f32,
        flight: f32,
        volume: f32,
        speed: f32,
    ) {
        let sub_dt = sub_end - sub_start;
        if sub_dt <= 0.0 || volume <= 0.0 || flight <= 0.0 {
            return;
        }
        let base_rate = 100.0 * volume;
        let rate = match layer {
            0 => base_rate / flight.max(1.0),
            1 => base_rate * 0.375,
            2 => base_rate,
            _ => base_rate * 0.2,
        };
        if rate <= 0.0 {
            return;
        }

        let pending = *acc;
        *acc += rate * sub_dt;
        let count = acc.floor() as usize;
        *acc -= count as f32;
        if count == 0 {
            return;
        }

        let max_possible_life = match layer {
            0 => flight,
            1 => flight * (1.0 + volume) * 0.5,
            2 => flight / 1.5,
            _ => flight.min(MAX_RIPPLE_LIFE),
        };
        let min_birth = dt - max_possible_life;
        let first_i = if min_birth > sub_start {
            ((min_birth - sub_start) * rate - (1.0 - pending))
                .floor()
                .clamp(0.0, count as f32) as usize
        } else {
            0
        };
        if first_i >= count {
            return;
        }

        let def_idx = self.waterfall[layer];
        let origin = if layer < 2 { bottom + Vec3::Y * drop } else { bottom };
        self.particles.reserve(count - first_i);
        for i in first_i..count {
            let local_offset = ((1.0 - pending) + i as f32) / rate;
            let birth = (sub_start + local_offset).clamp(sub_start, sub_end);
            let end_age = dt - birth;
            if end_age >= max_possible_life {
                continue;
            }

            let scale_u = self.rand_f32();
            let color_u = self.rand_f32();
            let r = self.rand_f32();
            let angle = self.rand_f32() * std::f32::consts::TAU;
            let horizontal = Vec3::new(angle.sin(), 0.0, angle.cos());
            let mut spawn_pos = origin + horizontal * (r * 0.43);
            let mut max_age = flight;
            let mut vel_extra = Vec3::ZERO;
            match layer {
                0 => {}
                1 => {
                    max_age = flight * (1.0 + volume) * (1.0 + r) * 0.25;
                    vel_extra = horizontal * speed * (0.5 + r * 0.5) * 0.38;
                }
                2 => {
                    max_age = flight / 1.5;
                    let v = speed.max(2.5) * 1.5 * (1.0 + r);
                    let vy = (v * 0.55).min(max_age * GRAVITY * 0.5);
                    if end_age >= 2.0 * vy / GRAVITY {
                        continue;
                    }
                    vel_extra = horizontal * (v * 0.28) + Vec3::Y * vy;
                }
                _ => {
                    max_age = flight.min(MAX_RIPPLE_LIFE);
                    spawn_pos = origin + horizontal * (r * 0.43) + Vec3::Y * 0.02;
                    vel_extra = horizontal * 0.6;
                }
            }
            if max_age <= 0.0 || end_age >= max_age {
                continue;
            }

            let def = &self.defs[def_idx];
            let base_scale = def.scale_start.sample(0.0, scale_u);
            let base_color = def.color_start.sample(color_u);
            //瀑布粒子复用 dir 保存出生点、base_speed 保存落点水面高度。
            self.particles.push(CubParticle {
                def_idx,
                pos: spawn_pos,
                dir: spawn_pos,
                base_speed: bottom.y,
                vel_extra,
                base_rotation: glam::Quat::from_rotation_y(angle),
                base_scale,
                base_color,
                axis_rand: [r; 3],
                age: -birth,
                max_age,
            });
        }
    }
}

//使用解析抛物线推进并沿程校验水面下界与实心体素，避免倍速下水花穿地或穿墙。
pub(in crate::vfx) fn advance(p: &mut CubParticle, layer: usize, dt: f32, terrain: &VoxelWorld) {
    let age = p.age;
    if age >= p.max_age {
        return;
    }
    let floor_y = p.base_speed;
    if layer == 2 {
        //按当前落点水面高度求解水花抛物线回落时刻，落点抬高或挖低时都能准确收尾。
        let disc = p.vel_extra.y * p.vel_extra.y + 2.0 * GRAVITY * (p.dir.y - floor_y);
        if disc <= 0.0 || age >= (p.vel_extra.y + disc.sqrt()) / GRAVITY {
            p.age = p.max_age;
            return;
        }
    }

    let elapsed = dt.min(age);
    let before = (age - elapsed).max(0.0);
    let eval = |t: f32| -> Vec3 {
        let mut pos = p.dir + p.vel_extra * t;
        if layer != 3 {
            pos.y -= 0.5 * GRAVITY * t * t;
        }
        pos
    };

    let next_pos = eval(age);
    if layer != 3 && next_pos.y < floor_y {
        p.age = p.max_age;
        return;
    }

    //低帧率下按完整弧长估计采样步数，避免水花越过顶点后漏检上方阻挡块。
    let horiz_dist = p.vel_extra.x.hypot(p.vel_extra.z) * elapsed;
    let vert_dist = if layer == 3 {
        0.0
    } else {
        let vy0 = p.vel_extra.y - GRAVITY * before;
        let vy1 = p.vel_extra.y - GRAVITY * age;
        if vy0 > 0.0 && vy1 < 0.0 {
            (vy0 * vy0 + vy1 * vy1) / (2.0 * GRAVITY)
        } else {
            (next_pos.y - eval(before).y).abs()
        }
    };
    let steps = ((horiz_dist + vert_dist) * 2.0).ceil().clamp(1.0, 64.0) as usize;
    for step in 1..=steps {
        let sample_t = before + elapsed * (step as f32 / steps as f32);
        let sample = eval(sample_t);
        if layer != 3 && sample.y < floor_y {
            p.age = p.max_age;
            return;
        }
        if terrain.fixture_support_at(sample.floor().as_ivec3()) {
            p.age = p.max_age;
            return;
        }
    }

    p.pos = next_pos;
}
