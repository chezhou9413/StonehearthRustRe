mod blast;
mod impact;

use super::{InstanceRaw, Mat4, ParticleSystem, Quat, Vec3, geometry::Geometry};
use crate::{camera::Frustum, combat_vfx::streak, model_cache::ModelCache};
use ironvoxel_render::InstancedDraw;
use sh_assets::orbital::Kind;
use sh_sim::{GameWorld, calendar::FIXED_TICK_DT as DT, orbital::{Shot, ship}};

const HOT: [f32; 3] = [5.5, 2.7, 0.74];
const FIRE: [f32; 3] = [2.9, 0.38, 0.045];
const ICE: [f32; 3] = [0.4, 1.8, 4.2];

//只在相减后转浮点，长时间游戏仍有稳定的起爆和脉冲节奏。
fn seconds(world: &GameWorld, tick: u64) -> f32 {
    ((world.tick_count as i64 - tick as i64) as f32 + world.tick_fraction()) * DT
}

//爆闪先到，随后才有冲击和余震。只作用于渲染视图，不改变玩家的投球瞄点。
pub(crate) fn recoil(world: &GameWorld, eye: Vec3) -> (Mat4, f32) {
    if world.orbit.shots.is_empty() { return (Mat4::IDENTITY, 0.0); }
    let rules = world.resources.orbit.as_ref().unwrap();
    let mut kick = Vec3::ZERO;
    let mut flash = 0.0_f32;
    for s in &world.orbit.shots {
        let age = seconds(world, s.hit);
        if !(0.0..1.65).contains(&age) { continue; }
        let d = &rules.strikes[&s.kind];
        let force = match s.kind {
            Kind::Airburst => 0.52,
            Kind::Rail => 0.95,
            Kind::Laser => 0.38,
            Kind::Gatling => 0.072,
            _ => d.crater * 0.1,
        };
        let distance = eye.distance(s.pos);
        let weight = force * (1.0 - distance / (d.radius * 8.0)).max(0.0);
        if weight <= 0.0 { continue; }
        if age < 0.29 && force >= 0.5 && world.terrain.has_line_of_sight(eye, s.pos + Vec3::Y * 2.5) {
            flash = flash.max(weight * (1.0 - age / 0.29).powi(2));
        }
        let t = age - distance / 250.0;
        if !(0.0..0.86).contains(&t) { continue; }
        let phase = s.number as f32 * 2.4;
        let amp = weight * (1.0 - t / 0.86).powi(2);
        kick += Vec3::new((t * 63.0 + phase).sin(), (t * 44.0).cos(), (t * 33.0 + phase).sin()) * amp;
    }
    let k = kick.clamp_length_max(1.0);
    let translate = Mat4::from_translation(Vec3::new(k.x * 0.24, k.y * 0.34, 0.0));
    let rotate = Mat4::from_euler(glam::EulerRot::XYZ, k.y * 0.023, k.x * 0.011, k.z * 0.009);
    (translate * rotate, flash * 0.52)
}

//把热光抬到喷发中心，照亮坑沿和四周的墙面。持续场只保留贴地光源。
pub(crate) fn lights(world: &GameWorld, mut submit: impl FnMut(Vec3, f32, [f32; 4])) {
    let Some(rules) = &world.resources.orbit else { return };
    for c in &world.orbit.calls {
        if c.land != 0 && c.fired == 0 { submit(c.pos + Vec3::Y, 5.0, [2.1, 0.08, 0.03, 1.0]); }
    }
    for s in &world.orbit.shots {
        let age = seconds(world, s.hit);
        let d = &rules.strikes[&s.kind];
        if age < 0.0 {
            if age > -0.19 && s.kind != Kind::Rail {
                let head = s.muzzle.lerp(s.pos, seconds(world, s.fire) / ((s.hit - s.fire) as f32 * DT));
                submit(head, d.radius * 1.75, [3.9, 1.24, 0.29, 1.2]);
            }
            continue;
        }
        let life = if s.kind == Kind::Gatling { 0.26 } else { 1.24 };
        let burst = (1.0 - age / life).max(0.0).powi(2);
        let sustain = match s.kind {
            Kind::Laser => 0.82,
            Kind::Napalm | Kind::Ems => 0.32,
            Kind::Gas => 0.18,
            _ => 0.0,
        };
        let glow = if age < d.duration { sustain * (1.0 + 0.14 * (age * 17.0).sin()) } else { 0.0 };
        if burst + glow < 0.01 { continue; }
        let color = match s.kind {
            Kind::Ems | Kind::Rail => ICE,
            Kind::Gas => [0.49, 1.8, 0.19],
            Kind::Smoke => [0.78, 0.78, 0.84],
            _ => [4.6, 0.71 + 1.94 * burst, 0.09 + 0.79 * burst],
        };
        let height = 1.5 + d.crater * (0.4 + 0.62 * age.min(1.0)) * burst.sqrt();
        let radius = d.radius * (1.18 + 2.3 * burst + glow);
        submit(s.pos + Vec3::Y * height, radius, [color[0], color[1], color[2], burst * 3.7 + glow]);
    }
}

//粒子方块绕自身中心旋转，暗部使用受光材质，炽热部分叠加辉光。
fn block(out: &mut Vec<InstanceRaw>, at: Vec3, size: Vec3, rot: Quat, color: [f32;3], alpha: f32) {
    if alpha <= 0.008 { return; }
    let mat = Mat4::from_scale_rotation_translation(size, rot, at - rot * (size * 0.5));
    out.push(InstanceRaw { model: mat.to_cols_array_2d(), tint: [color[0],color[1],color[2],alpha] });
}

//亮芯和外围泛光共用位置，防止远端闪烁。
fn flare(g: &mut Geometry, p: Vec3, r: f32, color: [f32;3], a: f32) {
    block(g.combat(),p,Vec3::splat(r),Quat::IDENTITY,color,a);
    block(g.combat(),p,Vec3::splat(r*2.3),Quat::from_rotation_y(0.6),color,a*0.13);
}

//每发的粒子编号单独混合，避免烟团大小和飞散方向落在同一条螺线上。
fn seed(i: usize, s: &Shot) -> f32 {
    let mut n = i as u32 ^ (s.fire as u32).rotate_left(11)
        ^ (u32::from(s.number) << 18) ^ (u32::from(s.owner) << 24);
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
    ((n ^ (n >> 16)) >> 8) as f32 / 16777216.0
}

//水平环上的方位向量。
fn radial(angle: f32) -> Vec3 { Vec3::new(angle.cos(),0.0,angle.sin()) }

impl ParticleSystem {
    //实体模型参与正常深度测试。高空舰影不写入地面的近景阴影图。
    pub(crate) fn orbital<'a>(&mut self, world: &GameWorld, models: &'a ModelCache, view: &Frustum,
        staging: &mut Vec<InstanceRaw>, draws: &mut Vec<InstancedDraw<'a>>) {
        let Some((hull, ball)) = &models.orbital else { return };
        let rules = world.resources.orbit.as_ref().unwrap();
        let g = &mut self.geometry;
        let clock = (world.tick_count % 2400) as f32 * DT + world.tick_fraction()*DT;
        let start = staging.len() as u32;
        for p in world.room_players().filter(|p| p.online) {
            let (at, rot) = ship(world, rules, p.player_id);
            if !view.intersects_sphere(at,rules.length) { continue; }
            let mat = Mat4::from_scale_rotation_translation(Vec3::splat(rules.length/128.0),rot,at);
            staging.push(InstanceRaw { model: mat.to_cols_array_2d(), tint: [0.76,0.83,0.91,0.0] });
            for side in [-1.0,1.0] {
                let engine = at + rot * Vec3::new(side*0.087,0.075,0.44) * rules.length;
                streak(g.combat(),engine,engine + rot*Vec3::Z*4.2,1.45,[0.33,0.68,1.5],0.53);
                if (clock + side*0.55).rem_euclid(2.0) < 0.23 {
                    flare(g,at + rot*Vec3::new(side*0.17,0.06,0.28)*rules.length,1.0,FIRE,0.82);
                }
            }
        }
        let end = staging.len() as u32;
        if start < end { draws.push(InstancedDraw::new(hull,start..end)); }
        for c in &world.orbit.calls {
            if c.fired > 0 { continue; }
            let flying = c.land == 0;
            let pos = if flying { c.pos + c.vel * world.tick_fraction() * DT } else { c.pos };
            let rot = if flying { Quat::from_rotation_x(seconds(world,c.start)*13.0) } else { Quat::IDENTITY };
            let mat = Mat4::from_scale_rotation_translation(Vec3::splat(0.017),rot,pos - rot*Vec3::Y*0.17);
            staging.push(InstanceRaw { model: mat.to_cols_array_2d(), tint: [1.0,1.0,1.0,0.0] });
            let red = [3.8,0.036,0.012];
            flare(g,pos,0.21,red,0.6);
            if flying {
                streak(g.combat(),pos,pos-c.vel*0.064,0.055,red,0.45);
                continue;
            }
            let age = seconds(world,c.land);
            let top = pos + Vec3::Y * (age * 135.0).min(46.0);
            streak(g.combat(),pos,top,0.084,red,0.08);
            streak(g.combat(),pos,top,0.32,red,0.91);
            flare(g,pos+Vec3::Y*0.19,0.35+0.12*(age*11.0).sin(),red,0.91);
            for i in 0..4 {
                let leg = radial(i as f32 * std::f32::consts::FRAC_PI_2);
                let tip = pos + leg * (age*1.7).min(0.32) - Vec3::Y*0.08;
                streak(g.shaded(),pos,tip,0.09,[0.08,0.1,0.12],0.0);
                flare(g,tip,0.058,red,0.8);
            }
        }
        if staging.len() as u32 > end { draws.push(InstancedDraw::new(ball,end..staging.len() as u32)); }
        for s in &world.orbit.shots {
            let age = seconds(world,s.hit);
            if age < 0.0 { incoming(g,s,seconds(world,s.fire),age); }
            else if (s.kind == Kind::Laser && world.tick_count <= s.end)
                || (s.kind == Kind::Rail && age < 0.46)
                || view.intersects_sphere(s.pos, rules.strikes[&s.kind].radius * 3.3) {
                impact::draw(g, &world.terrain, s, &rules.strikes[&s.kind], age);
            }
        }
    }
}

//舰腹先出现短促炮焰与扩张气环，弹头在末段保留热芯和逐渐消散的尾迹。
fn incoming(g: &mut Geometry, s: &Shot, t: f32, age: f32) {
    let rail = s.kind == Kind::Rail;
    if rail && age < -0.11 {
        let lock = 1.0 + age / 0.95;
        streak(g.combat(), s.muzzle, s.pos, 0.15, [4.7, 0.052, 0.018], 0.05);
        flare(g, s.pos, 0.61 + lock * 0.6, FIRE, 0.94);
        flare(g, s.muzzle, 3.0 + lock * 6.0, ICE, lock);
        for i in 0..8 {
            let ray = radial(i as f32 * 0.785398 + lock * 2.7);
            let edge = s.pos + ray * (1.1 + 5.8 * (1.0 - lock)) + Vec3::Y * 0.16;
            streak(g.combat(), edge, edge + ray * 1.2, 0.1, FIRE, 0.12);
        }
        return;
    }
    let light = s.kind == Kind::Gatling;
    let color = if rail { ICE } else { HOT };
    let progress = if rail { 1.0 + age / 0.11 } else { t / (t - age) };
    let flash = if rail { progress } else { t / 0.42 };
    if flash < 1.0 {
        let r = match s.kind {
            Kind::Gatling => 3.2,
            Kind::Heavy | Kind::Precision | Kind::Rail => 12.0,
            _ => 7.8,
        };
        let center = s.muzzle - Vec3::Y * r * 0.24;
        flare(g, center, r * (1.0 - flash * 0.72), color, 1.0 - flash);
        let span = Vec3::X * r * 2.6;
        streak(g.combat(), center - span, center + span, 1.36, color, flash);
        if !light {
            let radius = r * (0.48 + 1.6 * flash);
            for i in 0..24 {
                let a = i as f32 * std::f32::consts::TAU / 24.0;
                let start = center + radial(a) * radius;
                let end = center + radial(a + std::f32::consts::TAU / 24.0) * radius;
                streak(g.combat(), start, end, 1.1, color, flash);
            }
        }
    }
    let head = s.muzzle.lerp(s.pos, progress);
    let length = if rail { 0.92 } else if light { 0.095 } else { 0.21 };
    let width = (1.0 - progress * 0.67) * if light { 0.74 } else { 1.92 };
    let tail = s.muzzle.lerp(s.pos, (progress - length).max(0.0));
    streak(g.combat(), tail, head, width * 0.56, color, 0.04);
    streak(g.combat(), tail, head, width * 1.7, if rail { ICE } else { FIRE }, 0.59);
    flare(g, head, width * 2.3, color, 0.94);
    if !light && !rail {
        for i in 1..=24 {
            let f = i as f32 / 24.0;
            if progress <= f * 0.36 { break; }
            let p = s.muzzle.lerp(s.pos, progress - f * 0.36) + Vec3::X * f * f * 3.8;
            let size = Vec3::new(1.7 + f * 4.8, 9.6, 1.7 + f * 4.8);
            block(g.shaded(), p, size, Quat::from_rotation_y(i as f32), [0.57, 0.51, 0.42], (1.0 - f) * 0.38);
        }
    }
}
