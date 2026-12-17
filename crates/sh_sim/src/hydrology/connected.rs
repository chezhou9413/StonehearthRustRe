use std::collections::{HashSet, VecDeque};
use glam::IVec3;
use crate::GameWorld;
use super::{DIRS, HORIZ, MAX_WATER_MASS, blocked, enqueue_neighbors, enqueue_water, get_mass, set_mass};

//同一根连续水柱的最高含水格，不能跨越中途的空气层和顶板。
pub(super) fn top(world: &GameWorld, mut p: IVec3) -> IVec3 {
    while get_mass(world, p + IVec3::Y) > 0 { p += IVec3::Y; }
    p
}

//湿石由水面升层。水柱被截断时，剩余体积只能沿相接的水格进入有空间的出口。
pub(super) fn fill(world: &mut GameWorld, base: IVec3, mut amount: u32) {
    let mut p = top(world, base);
    while !blocked(world, p) {
        amount = fill_cell(world, p, amount);
        if amount == 0 { return; }
        p += IVec3::Y;
    }
    let mut seen = HashSet::from([base]);
    let mut queue = VecDeque::from([base]);
    while let Some(p) = queue.pop_front() {
        amount = fill_cell(world, p, amount);
        if amount == 0 { return; }
        for d in DIRS {
            let next = p + d;
            if !blocked(world, next) && seen.insert(next) { queue.push_back(next); }
        }
    }
}

//每个受水格至多装满一格，余量交给相邻的格子。
fn fill_cell(world: &mut GameWorld, p: IVec3, amount: u32) -> u32 {
    let old = get_mass(world, p);
    let add = amount.min(u32::from(MAX_WATER_MASS - old)) as u8;
    if add > 0 {
        set_mass(world, p, old + add);
        enqueue_water(world, p);
        enqueue_neighbors(world, p);
    }
    amount - u32::from(add)
}

//沿水柱从底到顶收集受压的格子。遇到自由液面只记下接口，不把整片湖面放进搜索队列。
fn surfaces(world: &GameWorld, base: IVec3, checked: &mut HashSet<IVec3>) -> Vec<IVec3> {
    let mut ends = Vec::new();
    let mut seen = HashSet::new();
    let mut queue = VecDeque::from([base]);
    while let Some(p) = queue.pop_front() {
        if checked.contains(&p) { continue; }
        let surface = top(world, p);
        if !seen.insert(surface) { continue; }
        ends.push(surface);
        if !blocked(world, surface + IVec3::Y) { continue; }
        let mut q = surface;
        while get_mass(world, q) > 0 && checked.insert(q) {
            for d in HORIZ {
                let side = q + d;
                if checked.contains(&side) || get_mass(world, side) == 0 { continue; }
                queue.push_back(side);
            }
            q -= IVec3::Y;
        }
    }
    ends
}

//同一平面上先从水量最多的格子抽，每格一份轮流降水，避免水石提前露出水面。
pub(super) fn drain(world: &mut GameWorld, base: IVec3, mut amount: u32) {
    if get_mass(world, base) == 0 { return; }
    let mut layer = surfaces(world, base, &mut HashSet::new());
    if layer.len() == 1 {
        let p = layer[0];
        for d in HORIZ {
            if get_mass(world, p + d) > 0 { layer.push(top(world, p + d)); }
        }
    }
    //先分配本次抽水量，同一格只更新一次地形、寻路和联机差分。
    let mut columns: Vec<_> = layer.into_iter().map(|p| (p, get_mass(world, p))).collect();
    while amount > 0 && !columns.is_empty() {
        let high = columns.iter().map(|(p, m)| p.y * i32::from(MAX_WATER_MASS) + i32::from(*m)).max().unwrap();
        for (p, m) in columns.iter_mut().rev() {
            if p.y * i32::from(MAX_WATER_MASS) + i32::from(*m) < high { continue; }
            *m -= 1;
            amount -= 1;
            if *m == 0 {
                set_mass(world, *p, 0);
                enqueue_neighbors(world, *p);
                *p -= IVec3::Y;
                *m = get_mass(world, *p);
            }
            if amount == 0 { break; }
        }
        columns.retain(|(_, m)| *m != 0);
    }
    for (p, mass) in columns {
        if mass != get_mass(world, p) {
            set_mass(world, p, mass);
            enqueue_water(world, p);
            enqueue_neighbors(world, p);
        }
    }
}

//水位单位为十六分之一格，跨层连接以实际标高比较。
fn head(world: &GameWorld, p: IVec3) -> i32 {
    p.y * i32::from(MAX_WATER_MASS) + i32::from(get_mass(world, p))
}

//竖井、阶梯暗渠和有顶水池共用压力通路。每个进出口本轮只参与一次交换。
pub(super) fn equalize(world: &mut GameWorld, cell: IVec3, checked: &mut HashSet<IVec3>) {
    if checked.contains(&cell) || !blocked(world, cell + IVec3::Y) { return; }
    let ends = surfaces(world, cell, checked);
    if ends.len() < 2 { return; }
    let mut levels: Vec<_> = ends.iter().map(|&p| (head(world, p), p)).collect();
    levels.sort_unstable_by_key(|&(h, p)| (h, p.z, p.x));
    let mut high = levels.len();
    let mut moved = false;
    for (idx, &(h, p)) in levels.iter().enumerate() {
        let target = if get_mass(world, p) == MAX_WATER_MASS { p + IVec3::Y } else { p };
        if blocked(world, target) { continue; }
        if idx + 1 >= high { break; }
        let (height, source) = levels[high - 1];
        //单格截面的流量为压差的一半，低于一份的差值不往复交换。
        if height - h < 2 { break; }
        high -= 1;
        let from = get_mass(world, source);
        let to = get_mass(world, target);
        let flow = ((height - h) / 2).min(i32::from(from.min(MAX_WATER_MASS - to))) as u8;
        if flow == 0 { continue; }
        set_mass(world, source, from - flow);
        set_mass(world, target, to + flow);
        enqueue_water(world, source);
        enqueue_water(world, target);
        enqueue_neighbors(world, source);
        enqueue_neighbors(world, target);
        moved = true;
    }
    if moved { enqueue_water(world, cell); }
}
