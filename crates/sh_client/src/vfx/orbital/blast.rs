use super::{FIRE, Geometry, HOT, ICE, Kind, Quat, Shot, Vec3, block, flare, radial, seed, streak};
use sh_assets::orbital::Strike;
use std::f32::consts::TAU;

//火球按战备的覆盖半径展开，弹坑只决定地形破坏，不再限制空爆和燃烧弹的视觉规模。
pub(super) fn draw(g: &mut Geometry, s: &Shot, d: &Strike, age: f32) {
    let small = s.kind == Kind::Gatling;
    let air = s.kind == Kind::Airburst;
    let time = if small { age * 4.0 } else { age };
    let radius = d.radius * match s.kind {
        Kind::Airburst => 0.42,
        Kind::Gatling => 0.38,
        Kind::Rail => 0.86,
        Kind::Napalm => 0.61,
        _ => 0.68,
    };
    let core = if s.kind == Kind::Rail { ICE } else { HOT };
    if time < 0.55 {
        let f = time / 0.55;
        let center = s.pos + Vec3::Y * radius * if air { 0.0 } else { 0.24 + f * 0.34 };
        flare(g, center, radius * (0.67 + f * 0.4), core, (1.0 - f).powi(2));
        if !small {
            for axis in [Vec3::X, Vec3::Z] {
                let span = axis * d.radius * (0.65 + f * 0.66);
                streak(g.combat(), center - span, center + span, radius * 0.045, core, f);
            }
        }
    }
    if !small && !air && time < 2.5 { shockwave(g, s, d.radius, time); }
    if time < 3.55 { ejecta(g, s, radius, time, small); }
    let life = if small { 6.0 } else { s.aftermath() };
    if time < life { plume(g, s, radius, time, life, small); }
}

//白热前锋先向外扫过，尘墙滞后抬升。厚重的外层尘土会在余焰退去后继续翻滚。
fn shockwave(g: &mut Geometry, s: &Shot, radius: f32, t: f32) {
    let phase = (t / 0.94).min(1.0);
    let front = radius * (1.0 - (1.0 - phase).powi(3));
    let center = s.pos + Vec3::Y * (0.36 + t * 0.66);
    let step = TAU / 48.0;
    for i in 0..48 {
        let angle = i as f32 * step;
        let dir = radial(angle);
        let q = seed(i + 421, s);
        if phase < 1.0 {
            let a = center + dir * front;
            let b = center + radial(angle + step) * front;
            streak(g.combat(), a, b, radius * 0.026, [2.9, 1.44, 0.56], phase);
            streak(g.shaded(), a, b, radius * 0.057, [0.95, 0.78, 0.59], 0.36 + phase * 0.64);
        }
        let fade = (1.0 - t / 2.5) * (t * 6.0).min(1.0);
        let size = radius * (0.068 + 0.085 * q + t * 0.072);
        let dist = front * (0.74 + q * 0.18) + t * radius * 0.14;
        let at = center + dir * dist + Vec3::Y * size * (0.17 + q * t * 0.45);
        let rot = Quat::from_rotation_y(-angle) * Quat::from_rotation_z(-t * (0.41 + q));
        let light = (1.0 - t * 1.5).max(0.0);
        block(g.shaded(), at, Vec3::new(size, size * 1.54, size), rot,
            [0.42 + light * 0.62, 0.29 + light * 0.27, 0.19 + light * 0.08], fade * 0.84);
    }
}

//成束的土柱向外喷发，炽热碎片沿抛物线分离。尾迹使用上一时刻的位置，向下落时也与速度一致。
fn ejecta(g: &mut Geometry, s: &Shot, r: f32, t: f32, small: bool) {
    let count = if small { 12 } else { 84 };
    let speed = r.sqrt();
    for i in 0..count {
        let group = i / 6;
        let q = seed(i + 123, s);
        let angle = group as f32 * 2.39996 + seed(456, s) * TAU + (q - 0.5) * 0.36;
        let dir = radial(angle);
        let lift = seed(group + 244, s);
        let v = (dir * (3.1 + 4.5 * (1.0 - lift)) + Vec3::Y * (3.7 + 7.3 * lift))
            * speed * (0.55 + 0.52 * seed(i + 580, s));
        let position = |time: f32| s.pos + v * time - Vec3::Y * (13.5 * time * time);
        let p = position(t);
        if p.y < s.pos.y - 0.45 { continue; }
        let rot = Quat::from_rotation_y(angle) * Quat::from_rotation_x(t * (3.0 + q * 9.0));
        let heat = t / (0.49 + q * 1.08);
        if heat < 1.0 {
            let tail = position((t - 0.13).max(0.0));
            let width = 0.038 + r * (0.006 + 0.012 * q);
            streak(g.combat(), tail, p, width, if i % 4 == 0 { HOT } else { FIRE }, heat);
            if !small && i % 3 == 0 {
                let dust = r * (0.064 + 0.075 * heat);
                streak(g.shaded(), position((t - 0.32).max(0.0)), p, dust, [0.19, 0.12, 0.081], 0.32 + heat * 0.68);
            }
        }
        if i % 2 == 0 {
            let size = 0.09 + r * (0.011 + q * 0.043);
            block(g.shaded(), p, Vec3::new(size, size * 1.62, size), rot, [0.15, 0.086, 0.047], 0.96);
        }
    }
}

//热气沿中心上升，在烟柱顶部向外卷。暗烟和亮焰分开绘制，保留火球内部的明暗层次。
fn plume(g: &mut Geometry, s: &Shot, r: f32, t: f32, life: f32, small: bool) {
    let count = if small { 8 } else { 54 };
    for i in 0..count {
        let q = seed(i, s);
        let h = seed(i + 71, s);
        let age = t - q * 0.24;
        if age <= 0.0 { continue; }
        let crown = i % 3 != 0;
        let unfold = 1.0 - (-age * 3.2).exp();
        let roll = age * (0.68 + 0.42 * h);
        let angle = i as f32 * 2.39996 + roll * 0.29;
        let rise = if crown { 0.65 + h * 0.72 } else { 0.1 + h * 0.66 };
        let spread = if crown { 0.44 + q * 0.57 + 0.16 * roll.sin() } else { 0.25 + q * 0.28 };
        let height = (age + 0.024).sqrt() * rise + 0.15;
        let wind = Vec3::new(1.0, 0.0, -0.31) * age * height * 0.57;
        let at = s.pos + (radial(angle) * spread * unfold + Vec3::Y * height) * r + wind;
        let rot = Quat::from_rotation_y(-angle) * Quat::from_rotation_z(roll + h * TAU);
        let size = Vec3::splat(r * (0.22 + 0.27 * h + 0.26 * unfold + 0.05 * age));
        let heat = (1.0 - age / (0.8 + 0.94 * q)).max(0.0);
        let density = (1.0 - t / life).min(0.84);
        let gray = 0.043 + 0.056 * h + 0.16 * t / life;
        block(g.shaded(), at, size * 1.19, rot, [gray + 0.51 * heat, gray + 0.097 * heat, gray * 0.86],
            density * (1.0 - heat * 0.51));
        if heat > 0.0 {
            let tint = [1.55 + heat, 0.078 + heat.powi(3) * 0.86, 0.017 + 0.12 * heat.powi(3)];
            block(g.combat(), at - Vec3::Y * size.y * 0.18, size * 0.92, rot, tint, heat * (0.53 + q * 0.4));
        }
    }
}
