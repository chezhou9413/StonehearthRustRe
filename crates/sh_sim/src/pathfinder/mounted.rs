use std::{cmp::Reverse, collections::BinaryHeap};
use glam::IVec3;
use super::{FastMap, FastSet, MAX_EXPANDED_NODES, VoxelWorld};
use crate::voxel_world::{NAV_LADDER, NAV_SCAFFOLD};

//骑乘需要三格净高，跨台阶时还要让较低一端的头部通过。
fn clear(world: &VoxelWorld, feet: IVec3, top: i32) -> bool {
    (feet.y..=top).all(|y| !world.is_blocked(feet.x, y, feet.z)
        && world.nav_flags(feet.x, y, feet.z) & (NAV_LADDER | NAV_SCAFFOLD) == 0)
}

//脚下必须有实体支撑，不能借用梯子或临时脚手架。
pub fn mounted_stand(world: &VoxelWorld, p: IVec3) -> bool {
    world.in_bounds(p.x, p.y, p.z) && world.fixture_support_at(p - IVec3::Y)
        && world.is_walkable(p.x, p.y, p.z) && clear(world, p, p.y + 2)
}

//骑乘可以跨两格，步行连通域不能用于排除目标。四向搜索避免骑手穿过对角墙缝。
pub fn mounted_path(world: &VoxelWorld, start: IVec3, goals: &[IVec3]) -> Option<Vec<IVec3>> {
    if !mounted_stand(world, start) { return None; }
    let goals: FastSet<_> = goals.iter().copied().filter(|&p| mounted_stand(world, p)).collect();
    let min = goals.iter().copied().reduce(IVec3::min)?;
    let max = goals.iter().copied().reduce(IVec3::max)?;
    let estimate = |p: IVec3| {
        let d = (p - p.clamp(min, max)).abs();
        (d.x + d.z).max((d.y + 1) / 2) * 10 + d.y * 5
    };
    let mut reached = FastMap::default();
    let mut open = BinaryHeap::new();
    reached.insert(start, (0, start));
    open.push(Reverse((estimate(start), 0, start.to_array())));
    let mut expanded = 0;
    while let Some(Reverse((_, cost, coords))) = open.pop() {
        let p = IVec3::from_array(coords);
        if cost != reached[&p].0 { continue; }
        if goals.contains(&p) {
            let mut path = Vec::new();
            let mut cell = p;
            while cell != start {
                path.push(cell);
                cell = reached[&cell].1;
            }
            path.reverse();
            return Some(path);
        }
        if expanded >= MAX_EXPANDED_NODES { break; }
        expanded += 1;
        for dir in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
            for dy in [0i32, 1, -1, 2, -2] {
                let next = p + dir + IVec3::Y * dy;
                let g = cost + 10 + dy.abs() * 5;
                if reached.get(&next).is_some_and(|&(prev, _)| prev <= g) || !mounted_stand(world, next) { continue; }
                let low = if dy > 0 { p } else { next };
                if dy != 0 && !clear(world, low + IVec3::Y * 3, p.y.max(next.y) + 2) { continue; }
                reached.insert(next, (g, p));
                open.push(Reverse((g + estimate(next), g, next.to_array())));
            }
        }
    }
    None
}
