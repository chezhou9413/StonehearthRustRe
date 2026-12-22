use super::{Frustum, GameWorld, InstanceRaw, Mat4, Vec3};
use glam::Quat;
use std::f32::consts::TAU;

//海鸟沿气流盘旋，短促拍翼后展翼滑行，翼尖略晚于肩膀抬起。
fn gulls(view: &Frustum, center: Vec3, radius: f32, time: f32, out: &mut Vec<InstanceRaw>) {
    if !view.intersects_sphere(center, radius + 12.0) { return; }
    for i in 0..9 {
        let phase = i as f32 * 2.41;
        let angle = phase + time * (0.28 + i as f32 * 0.012);
        let radial = Vec3::new(angle.cos(), 0.0, angle.sin());
        let pos = center + radial * (radius * (0.78 + 0.19 * phase.sin()))
            + Vec3::Y * (phase.cos() * 6.0 + (angle * 1.8).sin() * 2.5);
        let turn = Quat::from_rotation_y(-angle) * Quat::from_rotation_z(0.23);
        let mut part = |p: Vec3, size: Vec3, rot: Quat, tint| {
            out.push(InstanceRaw {
                model: Mat4::from_scale_rotation_translation(size, rot, p - rot * (size * 0.5)).to_cols_array_2d(),
                tint,
            });
        };
        let white = [0.92, 0.96, 1.0, 1.0];
        part(pos, Vec3::new(0.29, 0.28, 0.92), turn, white);
        let beat = (time * 1.6 + phase).cos().max(0.0);
        for side in [-1.0, 1.0] {
            let wing = turn * Quat::from_rotation_z(side * (0.24 + beat * (time * 9.0 + phase).sin() * 0.7));
            let span = wing * Vec3::X * side;
            part(pos + span * 0.48, Vec3::new(0.98, 0.14, 0.43), wing, white);
            let tip = turn * Quat::from_rotation_z(side * (-0.16 + beat * (time * 9.0 + phase - 0.6).sin() * 0.8));
            part(pos + span * 0.95 + tip * Vec3::X * (side * 0.31), Vec3::new(0.65, 0.11, 0.29), tip,
                [0.18, 0.25, 0.33, 1.0]);
        }
    }
}

//风道和水花只提交可见的场景粒子，不向水体模拟持续注水。
pub(super) fn collect(world: &GameWorld, motion: &crate::motion::RenderMotion, view: &Frustum, time: f32, out: &mut Vec<InstanceRaw>) {
    let sea = world.terrain.water_level as f32 + 0.5;
    for gate in &world.terrain.sea_gates {
        let center = Vec3::new(gate.x as f32, sea + 23.0, gate.y as f32);
        gulls(view, center, 26.0, time + center.x, out);
    }
    for lift in &world.terrain.updrafts {
        let center = Vec3::new(lift.x as f32 - 21.0, sea + 93.0, lift.y as f32);
        gulls(view, center, 28.0, time * 0.8 + center.z, out);
    }
    let mut drop = |p: Vec3, size: Vec3, tint| {
        out.push(InstanceRaw {
            model: Mat4::from_scale_rotation_translation(size, Quat::IDENTITY,p-size*0.5).to_cols_array_2d(),
            tint,
        });
    };

    //上升的雾丝提示迎风坡。
    for lift in &world.terrain.updrafts {
        let a = world.resources.biomes[world.biome.slot as usize].archipelago.as_ref().unwrap();
        let r = a.lift_radius;
        let base = Vec3::new(lift.x as f32, sea, lift.y as f32);
        if !view.intersects_sphere(base + Vec3::Y*86.0, r as f32+90.0) { continue; }
        for i in 0..96 {
            let t = (time*0.095 + i as f32*0.618).fract();
            let angle = TAU*t + i as f32*1.95;
            let radius = r as f32 * (0.32 + (i%12) as f32*0.041);
            let p = base + Vec3::new(radius*angle.cos(), t*175.0, radius*angle.sin());
            drop(p,Vec3::new(0.48,2.8,0.48),[0.84,0.98,1.0,0.48*(TAU*0.5*t).sin()]);
        }
        //瀑布分成宽窄不同的三股，沿实际崖面逐格跌落，入海处升起水雾。
        for i in (-17..=-14).chain(-9..=2).chain(7..=12) {
            let z = base.z as i32+i;
            let edge = (base.x as i32..base.x as i32+r+24).find_map(|x| {
                world.terrain.surface_y(x,z).filter(|&h| h > a.sea+80).map(|h| (x,h))
            });
            let Some((x,y)) = edge else { continue };
            let mut top = y as f32 + 1.8;
            for col in (base.x as i32-r..x).rev() {
                let Some(bed) = world.terrain.surface_y(col, z) else { break };
                let bottom = if bed < a.sea { sea } else { bed as f32 + 1.1 };
                let fall = (top - bottom).max(0.0);
                let sparkling = (time * 4.0 + top * 0.28 + i as f32 * 0.3).sin() * 0.11;
                let p = Vec3::new(col as f32 + 0.48, bottom + fall * 0.5, z as f32 + 0.5);
                drop(p, Vec3::new(1.38, fall + 1.2, 1.06), [0.45+sparkling,0.81+sparkling,0.98,0.82]);
                if bottom == sea {
                    for j in 0..7 {
                        let age = (time * 0.62 + i as f32 * 0.32 + j as f32 / 7.0).rem_euclid(1.0);
                        let mist = p.with_y(sea) + Vec3::new(-age * 13.0, age * 8.0, (j as f32 - 3.0) * age * 2.0);
                        drop(mist, Vec3::splat(2.0 + age * 4.0), [0.78,0.95,1.0,0.43*(1.0-age)]);
                    }
                    break;
                }
                top = bottom + 0.7;
            }
        }
    }

    //按翼尖附近真实水面取样，内陆湖泊和海面都能拉出水线。
    for m in world.walkers.keys().filter_map(|&id| motion.walker_mount(world, id)).filter(|m| m.airborne) {
        if !view.intersects_sphere(m.pos,20.0) { continue; }
        let back = Quat::from_rotation_y(m.yaw) * Vec3::Z;
        for sign in [-1.0,1.0] {
            let offset = Vec3::new(sign*(8.6-2.2*m.tuck),m.flap*(m.phase-0.7).sin()*5.4,0.0);
            let tip = m.center()+m.rotation()*offset;
            let cell = tip.floor().as_ivec3();
            let Some(level) = (cell.y - 3..=cell.y + 6).rev().find(|&y|
                world.terrain.get(cell.x, y, cell.z).is_water() && world.terrain.get(cell.x, y + 1, cell.z).is_air())
                else { continue };
            for i in 0..44 {
                let t = (time*1.7+i as f32/44.0).fract();
                let mut p = tip.with_y(level as f32 + 0.5)+back*(t*12.0);
                if !world.terrain.get(p.x as i32,level,p.z as i32).is_water() { continue; }
                let rise = (i%7) as f32*0.24;
                p.y += 0.07 + 4.0*t*(1.0-t)*rise;
                drop(p,Vec3::splat(0.09+0.18*(1.0-t)),[0.75,0.98,1.0,0.9*(1.0-t)]);
            }
        }
    }
}
