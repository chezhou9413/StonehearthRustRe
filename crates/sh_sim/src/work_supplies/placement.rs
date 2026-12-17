use super::CraftDelivery;
use crate::nav::FailureCooldowns;
use crate::{CitizenTask, GameWorld};
use glam::{IVec3, Vec3};
use std::collections::HashSet;

//单格复核直接查占用物，批量找位置时只把附近的阻挡格收集一次。
fn occupied_cells(world: &GameWorld, worker: usize) -> impl Iterator<Item = IVec3> + '_ {
    let orders = world.workshops.iter().flat_map(|q| &q.orders)
        .filter(|o| o.bench_id.is_none()).filter_map(|o| o.supply_cell);
    let citizens = world.citizens.iter().enumerate().filter(move |(i, _)| *i != worker).flat_map(|(_, c)| {
        let target = match c.task {
            CitizenTask::CraftDelivery(CraftDelivery::Ground(p)) => Some(p),
            CitizenTask::HaulLoose { target } | CitizenTask::DropHarvest { target } => target,
            _ => None,
        };
        std::iter::once(c.cell_pos()).chain(target)
    });
    orders.chain(citizens).chain(world.dropped_items.iter().map(|item| item.cell))
}

//梯段和门洞可通行，不能在其中摆台、操作手工作业或堆放货物。
fn dry_floor(world: &GameWorld, p: IVec3) -> bool {
    let terrain = &world.terrain;
    terrain.is_walkable(p.x, p.y, p.z) && terrain.get(p.x, p.y, p.z).is_air()
        && !terrain.is_ladder(p.x, p.y, p.z) && !terrain.is_portal(p.x, p.y, p.z)
}

//堆场空位随时可能收到搬运任务。只避让货位所在楼层，允许在楼上手工制作。
fn open_floor(world: &GameWorld, cell: IVec3) -> bool {
    dry_floor(world, cell) && !world.construction_at(cell)
        && !world.stockpile_lookup.contains_key(&cell)
}

//工地开工、划定堆场、地面挖空或树木长大后必须重新选址。
pub(super) fn temporary_site(world: &GameWorld, cell: IVec3) -> bool {
    open_floor(world, cell) && !world.is_plot_blocked_by_obstacle(cell)
}

//放料、接手和收货都要能从操作位跨到台面。四周没有合适位置时允许原地制作。
pub(super) fn temporary_stands(world: &GameWorld, site: IVec3) -> Vec<IVec3> {
    let mut cells = crate::scheduler::adjacent_preferred_cells(&world.terrain, site);
    cells.retain(|&p| dry_floor(world, p) && crate::nav::topology::can_step_between(&world.terrain, site, p));
    if cells.is_empty() && dry_floor(world, site) { cells.push(site); }
    cells
}

//先试脚下，周围拥挤时沿实际通路跨层找空位，返回台面和走到操作位的同一条路线。
pub(super) fn temporary_route(world: &GameWorld, worker: usize) -> Option<(IVec3, Vec<IVec3>)> {
    let origin = world.citizens[worker].cell_pos();
    let nearby = |p: IVec3| (p - origin).abs().max_element() <= 30;
    let mut path = if temporary_site(world, origin) && !occupied_cells(world, worker).any(|p| p == origin) {
        Vec::new()
    } else {
        let blocked: HashSet<_> = occupied_cells(world, worker).filter(|&p| nearby(p)).collect();
        crate::pathfinder::nearby_path(&world.terrain, origin, |_, p| nearby(p),
            |p| !blocked.contains(&p) && temporary_site(world, p))?
    };
    let site = path.last().copied().unwrap_or(origin);
    let stands = temporary_stands(world, site);
    //从侧面抵达时少走最后一步。斜向抵达时先走到空台面，再移到可操作的一侧。
    let previous = path.iter().rev().nth(1).copied().unwrap_or(origin);
    if stands.contains(&previous) {
        path.pop();
    } else if !stands.contains(&site) {
        path.push(*stands.first()?);
    }
    Some((site, path))
}

//工坊成品留在本城，跨城雇工搬运的物资留在雇主领地，均避开堆场和工地。
fn ground_allowed(world: &GameWorld, worker: usize, cell: IVec3) -> bool {
    let c = &world.citizens[worker];
    let owner = if matches!(c.task, CitizenTask::HaulLoose { .. }) { c.work_player() } else { c.owner };
    open_floor(world, cell)
        && world.territory_at(cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)) == owner
}

//优先按原来的顺序在同层选空地。货位被封时暂时跳过，下一次再选其他位置。
pub(crate) fn ground_route(world: &mut GameWorld, worker: usize) -> Option<(IVec3, Vec<IVec3>)> {
    let origin = world.citizens[worker].cell_pos();
    let nearby = |p: IVec3| (p - origin).abs().max_element() <= 8;
    let blocked: HashSet<_> = occupied_cells(world, worker).filter(|&p| nearby(p)).collect();
    let available = |world: &GameWorld, p: IVec3| {
        !blocked.contains(&p) && !world.is_plot_blocked_by_obstacle(p) && ground_allowed(world, worker, p)
    };
    for p in world.placement_cells(origin, 2, 8) {
        let key = FailureCooldowns::pack_cell(10, p);
        if world.cooldowns.is_cooling(key, world.tick_count) || !world.topology.are_connected(origin, p)
            || !available(world, p) { continue; }
        if let Some(path) = crate::pathfinder::find_path(&world.terrain, origin, p) {
            return Some((p, path));
        }
        world.cooldowns.mark_failed(key, world.tick_count);
        return None;
    }

    //从大工地内部清货时允许走到八格外的边缘，超出占用表的落点单独复核。
    let leave_site = world.construction_at(origin);
    let allowed_step = |from, to| nearby(to) || leave_site && world.construction_at(from);
    let path = crate::pathfinder::nearby_path(&world.terrain, origin, allowed_step, |p| {
        available(world, p) && (nearby(p) || !occupied_cells(world, worker).any(|cell| cell == p))
    })?;
    Some((*path.last()?, path))
}

//走到空地后向最近的正交方向放下成品，前方受阻才放到脚下。
pub(crate) fn drop_target(world: &GameWorld, worker: usize) -> Option<IVec3> {
    let c = &world.citizens[worker];
    let heading = (c.yaw / std::f32::consts::FRAC_PI_2).round() as i32;
    let offset = [IVec3::Z, IVec3::X, IVec3::NEG_Z, IVec3::NEG_X][heading.rem_euclid(4) as usize];
    let stand = c.cell_pos();
    [stand + offset, stand].into_iter().find(|&p| ground_free(world, worker, p))
}

//放下动作结束时再确认目标没有被其他物资占用。
pub(crate) fn ground_free(world: &GameWorld, worker: usize, cell: IVec3) -> bool {
    ground_allowed(world, worker, cell) && !world.is_plot_blocked_by_obstacle(cell)
        && !occupied_cells(world, worker).any(|p| p == cell)
}
