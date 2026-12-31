use super::{FIRE, Geometry, HOT, ICE, Kind, Quat, Shot, Vec3, blast, block, flare, radial, seed, streak};
use sh_assets::orbital::Strike;
use sh_sim::{VoxelWorld, orbital::BURST_HEIGHT};
use std::f32::consts::TAU;

//持续效果只在生效时显示。弹幕烟尘从实际命中时刻算起。
pub(super) fn draw(g: &mut Geometry, terrain: &VoxelWorld, s: &Shot, d: &Strike, age: f32) {
    match s.kind {
        Kind::Confetti => confetti(g, s, d.radius, age),
        Kind::Laser => laser(g, s, d, age),
        Kind::Gas | Kind::Ems | Kind::Smoke => field(g, s, d, age),
        _ => {
            if s.kind == Kind::Rail && age < 0.46 {
                streak(g.combat(), s.muzzle, s.pos, 1.25, ICE, age / 0.46);
                streak(g.combat(), s.muzzle, s.pos, 5.6, ICE, 0.72 + age * 0.61);
            }
            blast::draw(g, s, d, age);
            if s.kind == Kind::Airburst && age < 0.92 { fragments(g, terrain, s, d.radius, age); }
            if s.kind == Kind::Napalm && age < d.duration { flames(g, terrain, s, d, age); }
        }
    }
}

//弹片从空爆位置扇形向下散射，接触屋顶或坡面时短促爆亮。
fn fragments(g: &mut Geometry, terrain: &VoxelWorld, s: &Shot, radius: f32, age: f32) {
    for i in 0..96 {
        let q = seed(i, s);
        let delta = radial(i as f32 * 2.4) * radius * q.sqrt() - Vec3::Y * BURST_HEIGHT;
        let dir = delta.normalize();
        let Some(hit) = terrain.raycast_solid(s.pos, dir, delta.length() + 3.0) else { continue };
        let travel = hit.distance / (42.0 + 24.0 * seed(i + 213, s));
        let end = s.pos + dir * (hit.distance - 0.08);
        if age < travel {
            let f = age / travel;
            let tail = s.pos.lerp(end, (f - 0.34).max(0.0));
            streak(g.combat(), tail, s.pos.lerp(end, f), 0.115, HOT, 0.18);
        } else if age < travel + 0.36 {
            let f = (age - travel) / 0.36;
            flare(g, end, 0.88 + q * 0.64, FIRE, (1.0 - f).powi(2));
            block(g.shaded(), end + Vec3::Y * f * 1.8, Vec3::splat(0.65 + f * 1.6),
                Quat::from_rotation_y(i as f32), [0.37, 0.25, 0.16], (1.0 - f) * 0.82);
        }
    }
}

//热芯直连舰腹，外圈向落点输送脉冲，熔渣和蒸汽向上喷发。
fn laser(g: &mut Geometry, s: &Shot, d: &Strike, t: f32) {
    if t >= d.duration { return; }
    let pulse = 1.0 + (t * 24.0).sin() * 0.06;
    for (width, color, fade) in [(1.22, FIRE, 0.91), (0.56, [3.6, 0.48, 0.018], 0.48), (0.24, HOT, 0.0)] {
        streak(g.combat(), s.muzzle, s.pos, d.radius * width * pulse, color, fade);
    }
    for i in 0..6 {
        let phase = (t * 0.72 + i as f32 / 6.0).fract();
        let from = s.muzzle.lerp(s.pos, phase);
        let to = s.muzzle.lerp(s.pos, (phase + 0.038).min(1.0));
        streak(g.combat(), from, to, d.radius * 0.93, HOT, 0.83);
    }
    flare(g, s.muzzle, 10.2, HOT, 0.8);
    flare(g, s.pos, d.radius * 0.75 * pulse, HOT, 0.95);
    for i in 0..60 {
        let q = seed(i, s);
        let f = (t * (0.79 + q) + q).fract();
        let dir = radial(i as f32 * 2.4);
        let v = dir * (3.7 + q * 6.8) + Vec3::Y * (9.0 + seed(i + 174, s) * 12.8);
        let p = s.pos + v * f - Vec3::Y * f * f * 12.0;
        streak(g.combat(), p - (v - Vec3::Y * 24.0 * f) * 0.069, p, 0.144, HOT, f);
        if i % 3 == 0 {
            let h = (q + t * 0.47).fract();
            let vapor = s.pos + dir * (2.6 + h * 4.2) + Vec3::Y * h * 13.0;
            block(g.shaded(), vapor, Vec3::splat(1.2 + 3.8 * h), Quat::from_rotation_y(q * TAU),
                [0.31, 0.24, 0.19], 0.76 * (1.0 - h));
        }
    }
}

//火场贴合被炸开的地面，低处持续燃烧，火舌与浓烟向不同方向翻卷。
fn flames(g: &mut Geometry, terrain: &VoxelWorld, s: &Shot, d: &Strike, t: f32) {
    let fade = (d.duration - t).min(1.0);
    for i in 0..56 {
        let q = seed(i, s);
        let f = (q + t * (0.88 + q)).fract();
        let mut at = s.pos + radial(i as f32 * 2.4) * d.radius * q.sqrt();
        let cell = at.floor().as_ivec3();
        if let Some(y) = terrain.surface_y(cell.x, cell.z) {
            let floor = y as f32 + 1.0;
            if (floor - at.y).abs() < d.crater + 1.0 { at.y = floor; }
        }
        let p = at + Vec3::Y * f * (3.4 + 4.1 * q) + Vec3::X * f * f * 2.1;
        let rot = Quat::from_rotation_z(0.34 * (t * 6.0 + q * 35.0).sin());
        block(g.combat(), at, Vec3::new(2.9, 1.7, 2.9), rot, FIRE, fade * 0.42);
        block(g.combat(), p, Vec3::new(2.3 - f, 3.6 - f, 2.2 - f), rot,
            [2.1, 0.15 + 0.82 * (1.0 - f), 0.03], fade * (1.0 - f));
        if i % 3 == 0 {
            let h = (q + 0.23 * t).fract();
            block(g.shaded(), at + Vec3::Y * (2.6 + h * 14.8) + Vec3::X * h * 5.1,
                Vec3::splat(2.1 + 4.4 * h), rot, [0.078, 0.062, 0.054], (1.0 - h) * fade * 0.77);
        }
    }
}

//烟幕和毒气向外翻滚，电磁场在落点之间形成分叉电弧。
fn field(g: &mut Geometry, s: &Shot, d: &Strike, t: f32) {
    if t >= d.duration { return; }
    let ems = s.kind == Kind::Ems;
    let gas = s.kind == Kind::Gas;
    let fade = (d.duration - t).min(1.0);
    let radius = d.radius * (t * 1.8).min(1.0).sqrt();
    if t < 0.57 {
        let tint = if ems { ICE } else if gas { [1.6, 2.4, 0.31] } else { HOT };
        flare(g, s.pos, 6.3, tint, 1.0 - t / 0.57);
    }
    for i in 0..if ems { 19 } else { 108 } {
        let q = seed(i, s);
        let dir = radial(i as f32 * 2.4 + t * 0.075);
        if ems {
            let mut from = s.pos + Vec3::Y * 0.41;
            for j in 1..=8 {
                let noise = (q * 67.0 + (t * 11.0).floor() + j as f32 * 4.0).sin();
                let side = dir.cross(Vec3::Y) * noise;
                let to = s.pos + dir * radius * j as f32 / 8.0 + Vec3::Y * (0.5 + noise.abs() * 2.7) + side * 1.55;
                streak(g.combat(), from, to, 0.094 + q * 0.1, ICE, 1.0 - fade * (0.55 + 0.32 * noise));
                if j % 3 == 0 {
                    streak(g.combat(), to, to + side * 3.4 + Vec3::Y * (q * 5.8), 0.087, ICE, 1.0 - fade * 0.58);
                }
                from = to;
            }
        } else {
            let height = (0.55 + (t * 0.54 + i as f32).sin() * 0.38) * if gas { 4.7 } else { 9.9 };
            let p = s.pos + dir * radius * q.sqrt() + Vec3::Y * height;
            let color = if gas { [0.32, 0.5 + q * 0.18, 0.052] } else { [0.52 + q * 0.2, 0.56 + q * 0.2, 0.65] };
            let rot = Quat::from_rotation_y(t * 0.24 + q * TAU) * Quat::from_rotation_x(q + t * 0.23);
            block(g.shaded(), p, Vec3::splat(radius * (0.29 + q * 0.17)), rot, color, fade * if gas { 0.48 } else { 0.83 });
            if gas && i % 3 == 0 {
                let f = (t * 0.43 + q).fract();
                flare(g, p + Vec3::Y * f * 5.2, 0.22, [0.63, 1.7, 0.11], fade * (1.0 - f));
            }
        }
    }
}

//礼炮喷出两层金蓝纸片，初段向外迸射金色星火。
fn confetti(g: &mut Geometry, s: &Shot, r: f32, t: f32) {
    if t > 6.0 { return; }
    if t < 0.48 { flare(g, s.pos, 5.6, HOT, 1.0 - t / 0.48); }
    for i in 0..260 {
        let q = seed(i, s);
        let offset = radial(i as f32 * 2.4 + t * 0.16) * r * q.sqrt() * (1.0 - (-2.2 * t).exp());
        let h = (1.0 - (-4.0 * t).exp()) * q * 7.0 - t * 2.5 + (q * 78.0 + t * 4.0).sin() * 0.5;
        let p = s.pos + offset + Vec3::Y * h;
        let rot = Quat::from_rotation_z(6.0 * t + i as f32) * Quat::from_rotation_y(4.0 * t + q);
        block(g.shaded(), p, Vec3::new(0.32, 0.6, 0.072), rot,
            if i % 3 == 0 { [0.12, 0.45, 0.93] } else { [1.4, 0.78, 0.06] }, (6.0 - t).min(1.0));
        if t < 0.92 && i % 5 == 0 {
            streak(g.combat(), p - offset * 0.21, p, 0.099, HOT, t / 0.92);
        }
    }
}
