use sh_assets::i18n as lang;
use glam::{Mat4, Quat, Vec3};

use super::{InstanceRaw, ParticleSystem};

//一个分区内的同色实心块随分区整体运动，格心偏移以旋转中心为基准。
struct Part {
    offset: Vec3,
    size: Vec3,
    color: [f32; 3],
}

//每个拆除分区独立下落，复用原来的体素形状、门窗孔和材质颜色。
pub(super) struct Debris {
    parts: Vec<Part>,
    pos: Vec3,
    velocity: Vec3,
    spin: Vec3,
    rotation: Quat,
    age: f32,
    alpha: f32,
}

impl Debris {
    //沿旋转后的各个角点向下扫到本帧落点，避免大步长穿过斜坡或尚未拆除的楼板。
    fn fall(&mut self, terrain: &sh_sim::VoxelWorld, dt: f32) {
        let old_pos = self.pos;
        let old_rotation = self.rotation;
        self.rotation = Quat::from_scaled_axis(self.spin * dt) * self.rotation;
        self.pos += self.velocity * dt - Vec3::Y * (9.8 * dt * dt);
        self.velocity.y -= 19.6 * dt;
        let mut lift = 0.0f32;
        for part in &self.parts {
            for corner in 0..8 {
                let sign = |bit| if corner & bit == 0 { -1.0 } else { 1.0 };
                let p = part.offset + Vec3::new(sign(1), sign(2), sign(4)) * (part.size * 0.5 - Vec3::splat(0.001));
                let old = old_pos + old_rotation * p;
                let new = self.pos + self.rotation * p;
                for y in (new.y.floor() as i32..old.y.floor() as i32).rev() {
                    if terrain.is_solid_support(new.x.floor() as i32, y, new.z.floor() as i32) {
                        lift = lift.max((y + 1) as f32 - new.y);
                        break;
                    }
                }
            }
        }
        if lift > 0.0 {
            self.pos.y += lift;
            self.velocity *= Vec3::new(0.64, -0.26, 0.64);
            self.spin *= 0.64;
        }
    }
}

impl ParticleSystem {
    //冲击碎屑朝命中面的外侧飞散，碰地后沿用建筑碎块的弹跳和淡出。
    pub(super) fn scatter_chips(&mut self, pos: Vec3, normal: Vec3, count: usize) {
        for _ in 0..count {
            let scatter = Vec3::new(self.rand_f32() - 0.5, self.rand_f32(), self.rand_f32() - 0.5);
            let size = Vec3::splat(0.08 + 0.18 * self.rand_f32());
            let velocity = normal * (1.0 + self.rand_f32() * 3.0) + scatter * 6.0;
            let heat = self.rand_f32();
            let color = [0.20 + heat * 0.65, 0.07 + heat * 0.13, 0.025];
            self.debris.push(Debris {
                parts: vec![Part { offset: Vec3::ZERO, size, color }], pos, velocity,
                spin: scatter * 12.0, rotation: Quat::IDENTITY, age: 0.0, alpha: 1.0,
            });
        }
    }

    //同一分区的各段在事件流中连续排列，共用尘雾、初始角速度和重心。
    pub(super) fn scatter(&mut self, pos: Vec3, first: bool, offset: [i16; 3], size: [u8; 3], color: [f32; 3]) {
        if first {
            self.effects.destroyed.attach(&mut self.active_emitters, pos, 0.0, false);
            let spin = Vec3::new(self.rand_f32() - 0.5, 0.0, self.rand_f32() - 0.5);
            let velocity = Vec3::new(spin.z, 0.0, -spin.x);
            self.debris.push(Debris {
                parts: Vec::new(), pos, velocity, spin, rotation: Quat::IDENTITY, age: 0.0, alpha: 1.0,
            });
        }
        let Some(section) = self.debris.last_mut().filter(|d| d.pos == pos && d.age == 0.0) else {
            log::warn!("{}", lang::trf("client.vfx.demolition_fragmentation_partitions_missing_star", &[format_args!("{pos}")]));
            return;
        };
        section.parts.push(Part {
            offset: Vec3::from_array(offset.map(f32::from)) * 0.5,
            size: Vec3::from_array(size.map(f32::from)),
            color,
        });
    }

    //拆除进度按现实时间推进，游戏倍速变化时碎块与最后一批结构同步消散。
    pub(super) fn advance_debris(&mut self, elapsed: f32, world: &sh_sim::GameWorld) {
        if self.debris.is_empty() { return; }
        let lifetime = world.resources.construction_rules().completion.debris_seconds;
        let dt = elapsed / world.time_scale.max(sh_sim::calendar::FIXED_TICK_DT);
        self.debris.retain_mut(|d| {
            d.age += dt;
            if d.age >= lifetime { return false; }
            d.fall(&world.terrain, dt);
            d.alpha = ((lifetime - d.age) * 2.5).min(1.0);
            true
        });
    }

    //同色长方体直接实例化，旋转时保留分区内原有的相对位置。
    pub(super) fn collect_debris(debris: &[Debris], out: &mut Vec<InstanceRaw>) {
        for d in debris {
            let transform = Mat4::from_rotation_translation(d.rotation, d.pos);
            for part in &d.parts {
                let [r, g, b] = part.color;
                let local = Mat4::from_translation(part.offset - part.size * 0.5) * Mat4::from_scale(part.size);
                out.push(InstanceRaw {
                    model: (transform * local).to_cols_array_2d(),
                    tint: [r, g, b, d.alpha],
                });
            }
        }
    }
}
