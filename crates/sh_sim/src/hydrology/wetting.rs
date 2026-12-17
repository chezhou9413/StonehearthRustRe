use std::collections::HashSet;

use glam::IVec3;

use super::{GameWorld, HORIZ, MAX_WATER_MASS, enqueue_neighbors, get_mass, set_mass};

//原版润湿一格需要四分之一格水，补水后等一千游戏秒，此后每五百秒蒸发一格。
pub(super) const VOLUME: u8 = MAX_WATER_MASS / 4;
const DELAY: u64 = 100;
const PERIOD: u64 = 50;

//只有薄水层需要计时，补水会重新计算第一次蒸发的时间。
pub(super) fn changed(world: &mut GameWorld, cell: IVec3, old: u8, mass: u8) {
    if mass == 0 || mass > VOLUME {
        world.wetting.remove(&cell);
    } else if mass > old || old > VOLUME {
        world.wetting.insert(cell, world.water_ticks + DELAY);
    }
}

//连通薄水层只从暴露最多的边缘退去一格。与深水相连、有水流补入的区域不会整片消失。
pub(super) fn evaporate(world: &mut GameWorld) {
    if world.wetting.is_empty() || world.water_ticks % PERIOD != 0 { return; }
    let now = world.water_ticks;
    let mut seen = HashSet::new();
    let mut dry = Vec::new();
    for (&start, &due) in &world.wetting {
        if due > now || !seen.insert(start) { continue; }
        let mut stack = vec![start];
        let mut active = false;
        let mut edge = None;
        while let Some(p) = stack.pop() {
            if world.wetting[&p] > now || get_mass(world, p + IVec3::Y) != 0 { active = true; }
            let mut sides = 0;
            for d in HORIZ {
                let q = p + d;
                if world.wetting.contains_key(&q) {
                    if seen.insert(q) { stack.push(q); }
                } else if get_mass(world, q) > 0 {
                    active = true;
                } else {
                    sides += 1;
                }
            }
            let key = (sides, -(get_mass(world, p) as i32), p.z, p.x);
            if edge.is_none_or(|(best, _)| key > best) { edge = Some((key, p)); }
        }
        if !active && let Some((_, p)) = edge { dry.push(p); }
    }
    dry.sort_unstable_by_key(|p| (p.y, p.z, p.x));
    for p in dry {
        set_mass(world, p, 0);
        enqueue_neighbors(world, p);
    }
}
