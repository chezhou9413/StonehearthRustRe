use glam::{IVec3, Mat4, Quat, Vec3};
use sh_sim::{GameWorld, hydrology::{get_mass, MAX_WATER_MASS}, nav::FastIdMap};

use super::{InstanceRaw, ParticleSystem};
use crate::{camera::{Frustum, OrbitCamera}, map_marks::MiningCut};

//保留上一帧的脚底位置，进出镜头不会被误判为入水。
struct Contact {
    feet: Vec3,
    water: Option<Vec3>,
    stride: f32,
    side: f32,
    seen: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind { Bubble, Splash, Step, Swim }

//水纹留在落脚处，水滴沿抛物线飞回水面。
struct Wave {
    pos: Vec3,
    direction: Vec3,
    start: f32,
    kind: Kind,
}

#[derive(Default)]
pub(super) struct WaterSurface {
    time: Option<f32>,
    contacts: FastIdMap<Contact>,
    waves: Vec<Wave>,
}

//与水面网格使用同一份分格水量，排除水下格和桥上的行人。
fn level(world: &GameWorld, cell: IVec3) -> Option<f32> {
    let mass = get_mass(world, cell);
    (mass > 0 && world.terrain.get(cell.x, cell.y + 1, cell.z).is_air())
        .then_some(cell.y as f32 + f32::from(mass) / f32::from(MAX_WATER_MASS))
}

impl ParticleSystem {
    //按显示时间和实际行走距离采样，暂停、静止和瞬移都不连续出水花。
    pub(crate) fn collect_water(
        &mut self, world: &GameWorld, camera: &OrbitCamera, view: &Frustum, cut: &MiningCut,
        now: f32, night: f32, actors: impl Iterator<Item = (u32, Vec3)>,
    ) {
        let previous = self.surface.time.replace(now);
        if previous.is_none_or(|old| now < old || now - old > 0.5) {
            self.surface.contacts.clear();
            self.surface.waves.clear();
        }
        let eye = camera.eye_position();
        if previous != Some(now) {
            for (id, feet) in actors {
                if eye.distance_squared(feet) < 80.0 * 80.0 {
                    self.surface.step(world, id, feet, now);
                }
            }
            self.surface.contacts.retain(|_, contact| std::mem::take(&mut contact.seen));
            //每次仅抽取镜头附近一列，气泡密度随画面中的水域占比变化。
            if camera.distance < 80.0 && previous.is_some_and(|old| (old * 8.0).floor() != (now * 8.0).floor()) {
                let span = camera.distance.max(10.0);
                let x = camera.target.x + (self.rand_f32() - 0.5) * span;
                let z = camera.target.z + (self.rand_f32() - 0.5) * span;
                self.surface.bubble(world, x, z, now);
            }
        }
        if self.surface.waves.is_empty() { return; }
        let out = self.geometry.shaded();
        self.surface.waves.retain(|wave| {
            let age = now - wave.start;
            let cell = (wave.pos - Vec3::Y * 0.01).floor().as_ivec3();
            let distance = eye.distance_squared(wave.pos);
            if age >= wave.duration() || distance >= 90.0 * 90.0 || !cut.entity_visible(cell)
                || level(world, cell) != Some(wave.pos.y) || !world.terrain_visible(wave.pos)
            {
                return false;
            }
            //镜头外的水花继续计时，回到视野才生成绘制实例。
            if !view.intersects_sphere(wave.pos, 1.4) { return true; }
            let fade = ((90.0 * 90.0 - distance) / 4500.0).min(1.0) * (1.0 - 0.58 * night);
            wave.draw(world, cell, age, fade, out);
            true
        });
    }
}

impl WaterSurface {
    //从河床向上查找露天水面，浅到不足以容纳气泡的积水不冒泡。
    fn bubble(&mut self, world: &GameWorld, x: f32, z: f32, now: f32) {
        let mut cell = Vec3::new(x, 0.0, z).floor().as_ivec3();
        let Some(bottom) = world.terrain.surface_y(cell.x, cell.z) else { return };
        cell.y = bottom + 1;
        while world.terrain.get(cell.x, cell.y + 1, cell.z).is_water() { cell.y += 1; }
        if let Some(y) = level(world, cell) && y - bottom as f32 > 1.35 {
            self.waves.push(Wave {
                pos: Vec3::new(x, y, z), direction: Vec3::ZERO, start: now, kind: Kind::Bubble,
            });
        }
    }

    //浅水交替左右脚，深水沿游动方向留下两侧尾波。
    fn step(&mut self, world: &GameWorld, id: u32, feet: Vec3, now: f32) {
        let cell = feet.floor().as_ivec3();
        let water = level(world, cell).filter(|&y| y > feet.y).map(|y| feet.with_y(y));
        let contact = self.contacts.entry(id).or_insert(Contact {
            feet, water, stride: 0.0, side: 1.0, seen: true,
        });
        contact.seen = true;
        let old = std::mem::replace(&mut contact.water, water);
        let delta = feet - std::mem::replace(&mut contact.feet, feet);
        let Some(mut pos) = water.or(old) else { return };
        if delta == Vec3::ZERO { return; }
        if delta.length_squared() > 9.0 {
            contact.stride = 0.0;
            return;
        }
        let movement = delta.with_y(0.0);
        let direction = movement.normalize_or_zero();
        let kind = if old.is_none() || water.is_none() {
            contact.stride = 0.0;
            Kind::Splash
        } else {
            contact.stride += movement.length();
            if contact.stride < 0.68 { return; }
            contact.stride %= 0.68;
            if world.terrain.is_deep_water_swim(cell.x, cell.y, cell.z) {
                Kind::Swim
            } else {
                contact.side = -contact.side;
                let foot = pos + direction.cross(Vec3::Y) * (0.17 * contact.side);
                let lo = cell.as_vec3();
                pos = foot.clamp(lo, lo + Vec3::new(0.999, 1.0, 0.999));
                Kind::Step
            }
        };
        self.waves.push(Wave { pos, direction, start: now, kind });
    }
}

impl Wave {
    //气泡上浮后再破裂，游泳尾波消散得稍慢。
    fn duration(&self) -> f32 {
        match self.kind { Kind::Bubble => 1.05, Kind::Swim => 0.94, Kind::Splash => 0.80, Kind::Step => 0.56 }
    }

    //短条和方形水滴共用场景粒子批次，越过岸线或高差的水纹分段裁掉。
    fn draw(&self, world: &GameWorld, cell: IVec3, age: f32, fade: f32, out: &mut Vec<InstanceRaw>) {
        let mut cube = |pos: Vec3, size: Vec3, alpha: f32| {
            out.push(InstanceRaw {
                model: Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, pos - size * 0.5).to_cols_array_2d(),
                tint: [0.55, 0.87, 0.98, alpha * fade],
            });
        };
        let rise = if self.kind == Kind::Bubble { 0.65 } else { 0.0 };
        if age < rise {
            let t = age / rise;
            cube(self.pos - Vec3::Y * (0.31 * (1.0 - t)), Vec3::splat(0.055 + 0.04 * t), 0.36 * t);
            return;
        }
        let t = (age - rise) / (self.duration() - rise);
        let radius = 0.09 + (t * (2.0 - t)) * match self.kind {
            Kind::Bubble => 0.21, Kind::Step => 0.48, Kind::Splash => 0.83, Kind::Swim => 0.78,
        };
        let wet = |p: Vec3| {
            let tile = IVec3::new(p.x.floor() as i32, cell.y, p.z.floor() as i32);
            tile == cell || level(world, tile) == Some(p.y)
        };
        if self.kind == Kind::Swim {
            let side = self.direction.cross(Vec3::Y);
            for sign in [-1.0, 1.0] {
                for i in 0..3 {
                    let f = i as f32 * 0.25;
                    let p = self.pos + (side * (sign * (0.6 + f)) - self.direction * f) * radius;
                    if wet(p) {
                        let w = 0.09 + radius * 0.09;
                        cube(p + Vec3::Y * 0.02, Vec3::new(w, 0.036, w), (1.0 - t) * (0.57 - f * 0.4));
                    }
                }
            }
            return;
        }
        for dir in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
            let forward = dir.dot(self.direction);
            let p = self.pos + dir * radius;
            if !wet(p) { continue; }
            let size = Vec3::new(0.054, 0.026, 0.054) + dir.cross(Vec3::Y).abs() * (radius * 0.84);
            cube(p + Vec3::Y * 0.018, size, (1.0 - t) * 0.50);
            if matches!(self.kind, Kind::Splash | Kind::Step) {
                let speed = if self.kind == Kind::Splash { 4.8 } else { 2.9 };
                let height = age * (speed + forward * 0.6 - 12.0 * age);
                if height > 0.0 {
                    let drop = self.pos + dir * (age * 1.55) + Vec3::Y * height;
                    cube(drop, Vec3::splat(0.10 * (1.0 - t)), 0.76);
                }
            }
        }
    }
}
