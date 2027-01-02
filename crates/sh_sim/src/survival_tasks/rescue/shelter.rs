use std::collections::HashSet;
use glam::IVec3;
use crate::scheduler::{town_safety_center, try_push_stand_cell};
use crate::{CitizenTask, GameWorld};

//寻找无可用床位时的安全地面安置点与精确路径，优先原地安置，再按圈由近到远挑选。
pub(super) fn find(world: &GameWorld, start: IVec3, carrier: usize, patient: usize) -> Option<(IVec3, Vec<IVec3>)> {
    let owner = world.citizens[patient].owner;
    let patient_cell = world.citizens[patient].cell_pos();
    let radius = world.resources.sleep_rules().rescue.camp_radius
        .min(world.terrain.size_x().max(world.terrain.size_z()));
    let safety = town_safety_center(world, owner).floor().as_ivec3();
    let camp = world.player_camp(owner).floor().as_ivec3();
    let centers = [Some(safety), (camp != safety).then_some(camp)];
    let mut visited = HashSet::new();
    let try_path = |goals: &[IVec3]| {
        world.site_path(world.citizens[carrier].owner, start, goals)
            .map(|path| (path.last().copied().unwrap_or(start), path))
    };
    let in_range = |c: IVec3| {
        (patient_cell.x - c.x).abs().max((patient_cell.z - c.z).abs()) <= radius
            && (patient_cell.y - c.y).abs() <= 1
    };
    if centers.into_iter().flatten().any(in_range)
        && visited.insert(patient_cell)
        && usable(world, patient_cell, carrier, patient)
        && world.topology.are_connected(start, patient_cell)
        && let Some(found) = try_path(&[patient_cell])
    {
        return Some(found);
    }
    let mut ring_cells = Vec::new();
    let mut fallback = Vec::new();
    for center in centers.into_iter().flatten() {
        for ring in 0..=radius {
            collect_ring(world, center, ring, &mut ring_cells);
            ring_cells.sort_by_key(|&cell| (cell - patient_cell).length_squared());
            let mut iter = ring_cells.iter().copied().filter(|&cell| {
                visited.insert(cell)
                    && world.topology.are_connected(start, cell)
                    && usable(world, cell, carrier, patient)
            });
            let Some(nearest) = iter.next() else {
                continue;
            };
            //先对距离伤员最近的候选做精确寻路，失败后再对同圈其余候选做一次多目标寻路。
            if let Some(found) = try_path(&[nearest]) {
                return Some(found);
            }
            fallback.clear();
            fallback.extend(iter);
            if !fallback.is_empty() && let Some(found) = try_path(&fallback) {
                return Some(found);
            }
        }
    }
    //矿井或孤岛通不到营地时，沿实际可走的台阶和梯子就近寻找干燥空地。
    let path = crate::pathfinder::nearby_path(&world.terrain, start,
        |_, next| (next.x - start.x).abs().max((next.z - start.z).abs()) <= radius,
        |cell| usable(world, cell, carrier, patient))?;
    Some((*path.last()?, path))
}

//准备拆掉的楼板需要转移伤员，也不能继续接收其他人。
pub(in crate::survival_tasks) fn removing_floor(world: &GameWorld, cell: IVec3) -> bool {
    world.unfinished_buildings().any(|site| site.phase == crate::ConstructionPhase::Demolishing
        && site.voxels.iter().any(|v| v.placed && v.world_cell == cell - IVec3::Y))
}

//判断地面落点是否可站立、空旷且未被其他倒地居民或护送预约占用。
pub(super) fn usable(world: &GameWorld, cell: IVec3, carrier: usize, patient: usize) -> bool {
    world.terrain.is_walkable(cell.x, cell.y, cell.z)
        && world.terrain.get(cell.x, cell.y, cell.z).is_air()
        && !world.terrain.is_ladder(cell.x, cell.y, cell.z)
        && !world.is_plot_blocked_by_obstacle(cell)
        && !world.terrain.is_shallow_water_stand(cell.x, cell.y, cell.z)
        && !world.terrain.is_deep_water_swim(cell.x, cell.y, cell.z)
        && !world.construction_at(cell)
        && !removing_floor(world, cell)
        && !world.citizens.iter().enumerate().any(|(idx, c)| {
            (idx != patient && c.is_incapacitated() && c.cell_pos() == cell)
                || (idx != carrier && matches!(c.task, CitizenTask::Rescue { bed_id: None, dest_cell, .. } if dest_cell == cell))
        })
}

//收集指定方形圈上的候选落脚点，避免四角重复遍历。
fn collect_ring(world: &GameWorld, center: IVec3, ring: i32, out: &mut Vec<IVec3>) {
    out.clear();
    if ring == 0 {
        try_push_stand_cell(&world.terrain, center.x, center.z, center.y, out);
        return;
    }
    for dx in -ring..=ring {
        try_push_stand_cell(&world.terrain, center.x + dx, center.z - ring, center.y, out);
        try_push_stand_cell(&world.terrain, center.x + dx, center.z + ring, center.y, out);
    }
    for dz in (-ring + 1)..ring {
        try_push_stand_cell(&world.terrain, center.x - ring, center.z + dz, center.y, out);
        try_push_stand_cell(&world.terrain, center.x + ring, center.z + dz, center.y, out);
    }
}
