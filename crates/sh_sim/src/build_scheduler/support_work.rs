use std::collections::{HashSet, VecDeque};

use glam::{IVec3, Vec3};
use crate::{BuildWorkKind, ConstructionPhase, ConstructionSite, GameWorld, SimEvent, StandaloneLadder, VoxelWorld};
use crate::nav::topology::can_step_between;
use crate::voxel_world::{NAV_LADDER, NAV_PORTAL, NAV_SCAFFOLD};
use super::{hammer_path, site_reach_cells};

const SIDES: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];

//判断独立木梯是否覆盖指定格。
fn standalone_covers(ladder: &StandaloneLadder, p: IVec3) -> bool {
    ladder.base.x == p.x && ladder.base.z == p.z && p.y >= ladder.base.y && p.y < ladder.base.y + ladder.height
}

//悬挑站板只能从脚下相连的永久结构或本工地尚未拆除的平台向外接一格。
fn supported(terrain: &VoxelWorld, site: &ConstructionSite, stand: IVec3, p: IVec3, ladder: bool) -> bool {
    if terrain.is_solid_support(p.x, p.y - 1, p.z) { return true; }
    let base = stand - IVec3::Y;
    if ladder {
        if terrain.is_ladder(p.x, p.y - 1, p.z) { return true; }
        //沿悬梯向下续接时，工人必须站在本工地已经搭好的上一节。
        if base == p {
            return terrain.is_ladder(stand.x, stand.y, stand.z)
                && site.ladders.iter().any(|l| l.cell == stand && l.built && !l.removed);
        }
    }
    //平台边缘既可以接出站板，也可以挂住第一节向下的木梯。
    base.y == p.y && (base - p).length_squared() == 1 && !terrain.is_ladder(p.x, p.y - 1, p.z)
        && (terrain.fixture_support_at(base) || site.scaffolds.iter()
            .any(|s| s.cell == base && s.built && !s.removed && s.reserved_by.is_none()))
}

//落锤前同时复核支点、净空和挥锤路径。
fn can_build(terrain: &VoxelWorld, site: &ConstructionSite, stand: IVec3, p: IVec3, ladder: bool) -> bool {
    terrain.is_walkable(stand.x, stand.y, stand.z)
        && terrain.in_bounds(p.x, p.y + if ladder { 2 } else { 3 }, p.z)
        && !terrain.is_blocked(p.x, p.y, p.z)
        && !terrain.is_blocked(p.x, p.y + 1, p.z)
        && (ladder || !terrain.is_blocked(p.x, p.y + 2, p.z))
        && terrain.nav_flags(p.x, p.y, p.z) & (NAV_LADDER | NAV_SCAFFOLD | NAV_PORTAL) == 0
        && supported(terrain, site, stand, p, ladder)
        && hammer_path(terrain, stand, p)
}

//目标格被其他通道占用，或下段支撑正在拆除、属于其他工地与独立木梯时不能落成。
fn support_blocked(world: &GameWorld, site_id: u32, cell: IVec3) -> bool {
    let below = cell - IVec3::Y;
    world.standalone_ladders.iter().any(|l| standalone_covers(l, cell) || standalone_covers(l, below))
        || world.unfinished_buildings().any(|b| {
            let foreign = b.id != site_id;
            b.scaffolds.iter().any(|s| !s.removed && (
                s.built && s.cell == below && (foreign || s.reserved_by.is_some())
                || foreign && s.cell == cell && (s.built || s.reserved_by.is_some())
            )) || b.ladders.iter().any(|l| !l.removed && (
                l.built && l.cell == below && (foreign || l.reserved_by.is_some())
                || foreign && l.cell == cell && (l.built || l.reserved_by.is_some())
            ))
        })
}

//分段搭架期间，实际建好的最高一节显示站板。
pub(super) fn set_top(site: &mut ConstructionSite, p: IVec3, value: bool) {
    if let Some(s) = site.scaffolds.iter_mut().find(|s| s.cell == p && s.built && !s.removed) {
        s.is_top_of_col = value;
    }
}

//任务抵达时重新确认预约，只有梯段实际落成并接到下一节时才保留工人。
pub(super) fn finish(world: &mut GameWorld, site_id: u32, idx: usize, worker: usize, ladder: bool) -> bool {
    let who = world.citizens[worker].id;
    let stand = world.citizens[worker].cell_pos();
    let Some(index) = world.building_index(site_id) else { return false; };
    let (cell, reserved_by, built, removed, phase) = {
        let site = &world.buildings[index];
        if ladder {
            let Some(l) = site.ladders.get(idx) else { return false; };
            (l.cell, l.reserved_by, l.built, l.removed, site.phase)
        } else {
            let Some(s) = site.scaffolds.get(idx) else { return false; };
            (s.cell, s.reserved_by, s.built, s.removed, site.phase)
        }
    };
    if reserved_by != Some(who) { return false; }
    let active = matches!(phase, ConstructionPhase::Clearing | ConstructionPhase::Building | ConstructionPhase::PlacingFixtures)
        || ladder && phase.evacuating();
    let blocked = !built && !removed && active
        && (!can_build(&world.terrain, &world.buildings[index], stand, cell, ladder) || support_blocked(world, site_id, cell));
    let site = &mut world.buildings[index];
    let (reserved, built, retry) = if ladder {
        let l = &mut site.ladders[idx];
        (&mut l.reserved_by, &mut l.built, &mut l.skip_until)
    } else {
        let s = &mut site.scaffolds[idx];
        (&mut s.reserved_by, &mut s.built, &mut s.skip_until)
    };
    *reserved = None;
    if *built || removed || !active { return false; }
    if blocked {
        *retry = world.sim_time + 0.45;
        return false;
    }
    *built = true;
    commit(world, index, cell, ladder);
    ladder && super::access::extend_ladder(world, index, idx, worker)
}

//每节实际落成后立即更新导航、撤离检查与工位索引。
pub(super) fn commit(world: &mut GameWorld, index: usize, cell: IVec3, ladder: bool) {
    let site = &mut world.buildings[index];
    site.plan.request_workers = true;
    site.plan.retreat.support_added();
    if ladder {
        world.terrain.add_built_ladder(cell);
    } else {
        let has_above = site.scaffolds.iter().any(|s| s.cell == cell + IVec3::Y && s.built && !s.removed);
        set_top(site, cell - IVec3::Y, false);
        set_top(site, cell, !has_above);
        world.terrain.add_built_scaffold(cell);
    }
    site.attach_stand(&world.terrain, if ladder { cell } else { cell + IVec3::Y });
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    world.events.push(SimEvent::ScaffoldChanged { pos: cell.as_vec3() + Vec3::splat(0.5) });
}

//检查指定站位格是否存在上段通道、其他工地预约、居民或其已排定的工位与路径。
fn cell_in_use(world: &GameWorld, top: IVec3) -> bool {
    world.terrain.nav_flags(top.x, top.y, top.z) & (NAV_SCAFFOLD | NAV_LADDER) != 0
        || world.standalone_ladders.iter().any(|l| standalone_covers(l, top))
        || world.unfinished_buildings().any(|b| {
            b.scaffolds.iter().any(|s| s.cell == top && !s.removed && (s.built || s.reserved_by.is_some()))
                || b.ladders.iter().any(|l| l.cell == top && !l.removed && (l.built || l.reserved_by.is_some()))
        })
        || world.citizens.iter().any(|c| c.cell_pos() == top || c.path.contains(&top)
            || c.build_stand().is_some_and(|(_, stand)| stand == top))
}

//判断支架是否仍服务于未完成的砌筑或配件。
fn scaffold_needed(site: &ConstructionSite, cell: IVec3) -> bool {
    let near = |target: IVec3| scaffold_covers(cell, target, super::hammer::TOOL.radius);
    site.needs_scaffold(cell)
        || site.fixtures.iter().enumerate().any(|(i, f)| !f.placed
            && site.plan.fixture_edges.get(i).map_or_else(
                || near(f.cell),
                |edges| edges.iter().copied().any(near),
            ))
}

//判断站位能否直接踏上非脚手架的梯子、地面或建筑楼面。
fn has_solid_exit(terrain: &VoxelWorld, cell: IVec3) -> bool {
    let is_exit = |q: IVec3| {
        terrain.is_walkable(q.x, q.y, q.z)
            && (terrain.is_ladder(q.x, q.y, q.z)
                || terrain.fixture_support_at(q - IVec3::Y))
    };
    for dir in SIDES {
        for dy in [0, 1, -1] {
            let q = cell + dir + IVec3::Y * dy;
            if is_exit(q) && can_step_between(terrain, cell, q) { return true; }
        }
    }
    for dy in [-1, 1] {
        let q = cell + IVec3::Y * dy;
        if is_exit(q) && (terrain.is_ladder(cell.x, cell.y, cell.z) || terrain.is_ladder(q.x, q.y, q.z)) {
            return true;
        }
    }
    false
}

//沿实际能迈过去的站板查找通道，去掉待拆格后检查两侧是否仍各有出口。
fn scaffold_neighbors(terrain: &VoxelWorld, cell: IVec3) -> impl Iterator<Item = IVec3> + '_ {
    SIDES.into_iter().flat_map(move |dir| [0, 1, -1].into_iter().filter_map(move |dy| {
        let q = cell + dir + IVec3::Y * dy;
        (terrain.nav_flags(q.x, q.y - 1, q.z) & NAV_SCAFFOLD != 0
            && terrain.is_walkable(q.x, q.y, q.z) && can_step_between(terrain, cell, q)).then_some(q)
    }))
}

//只检查与本次拆架相连的平台，避免为每根立柱复制整座工地。
fn disconnects_platform(world: &GameWorld, site: &ConstructionSite, p: IVec3) -> bool {
    let terrain = &world.terrain;
    let top = p + IVec3::Y;
    let mut visited = HashSet::from([top]);
    let mut any_exit = has_solid_exit(terrain, top);
    let mut stranded = false;
    for start in scaffold_neighbors(terrain, top) {
        if !visited.insert(start) { continue; }
        let mut queue = VecDeque::from([start]);
        let mut component = Vec::new();
        let mut exit = false;
        while let Some(u) = queue.pop_front() {
            component.push(u);
            exit |= has_solid_exit(terrain, u);
            for next in scaffold_neighbors(terrain, u) {
                if visited.insert(next) { queue.push_back(next); }
            }
        }
        any_exit |= exit;
        if !exit && !stranded {
            stranded = component.iter().any(|&q| cell_in_use(world, q) || scaffold_needed(site, q - IVec3::Y));
        }
        if any_exit && stranded { return true; }
    }
    false
}

//横向接出的栈道及其锚点留到撤场一起拆，避免中途切断唯一支撑。
fn supports_span(terrain: &VoxelWorld, p: IVec3) -> bool {
    SIDES.into_iter().any(|n| {
        let side = p + n;
        terrain.nav_flags(side.x, side.y, side.z) & NAV_SCAFFOLD != 0
            && !terrain.is_solid_support(side.x, side.y - 1, side.z)
    })
}

//平台上有人、通道还在使用或上段待搭时，都不能拆掉下面一节。
fn in_use(world: &GameWorld, site: &ConstructionSite, p: IVec3) -> bool {
    cell_in_use(world, p + IVec3::Y) || supports_span(&world.terrain, p) || disconnects_platform(world, site, p)
}

//拆架判断和竣工工序计数共用同一覆盖范围。
pub(super) fn scaffold_covers(scaffold: IVec3, target: IVec3, radius: i32) -> bool {
    let d = target - scaffold;
    d.x.abs() <= radius && d.z.abs() <= radius && d.y >= 0
}

//长方体构件内部连续，包围盒与覆盖范围相交即存在对应体素。
pub(super) fn scaffold_covers_box(scaffold: IVec3, lo: IVec3, hi: IVec3, radius: i32) -> bool {
    hi.y >= scaffold.y
        && lo.x <= scaffold.x + radius && hi.x >= scaffold.x - radius
        && lo.z <= scaffold.z + radius && hi.z >= scaffold.z - radius
}

//从上往下拆掉不再服务于砌筑或安装的部分。不可达的立柱不影响别处的撤架。
pub(super) fn reduce(world: &mut GameWorld, index: usize, who: u32, feet: IVec3)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let site = &world.buildings[index];
    let mut candidates = Vec::new();
    for (idx, s) in site.scaffolds.iter().enumerate() {
        if !s.built || s.removed || s.reserved_by.is_some() || s.skip_until > world.sim_time || !s.is_top_of_col { continue; }
        candidates.push(((s.cell - feet).length_squared(), idx, s.cell));
    }
    candidates.sort_unstable_by_key(|&(distance, idx, _)| (distance, idx));
    for (_, idx, cell) in candidates {
        if scaffold_needed(site, cell) || cell_in_use(world, cell + IVec3::Y) || supports_span(&world.terrain, cell) { continue; }
        let mut goals = site_reach_cells(world, feet, cell);
        goals.retain(|&p| p != cell + IVec3::Y);
        if goals.is_empty() || disconnects_platform(world, site, cell) { continue; }
        let site = &mut world.buildings[index];
        site.scaffolds[idx].reserved_by = Some(who);
        return Some((BuildWorkKind::TeardownScaffold { site_id: site.id, idx }, cell.as_vec3() + Vec3::splat(0.5), goals));
    }
    None
}

//走到工位前可能已经有其他居民踏上站板，最后一次检查通过才移除通行标记。
pub(super) fn remove(world: &mut GameWorld, site_id: u32, idx: usize, worker: usize) {
    let Some(index) = world.building_index(site_id) else { return; };
    let who = world.citizens[worker].id;
    let stand = world.citizens[worker].cell_pos();
    let active = matches!(world.buildings[index].phase, ConstructionPhase::Building | ConstructionPhase::PlacingFixtures);
    if active { world.buildings[index].prepare_plan(&world.terrain, &world.resources); }
    let site = &world.buildings[index];
    let Some(s) = site.scaffolds.get(idx) else { return; };
    if s.reserved_by != Some(who) { return; }
    let cell = s.cell;
    if !s.built || s.removed || !active {
        world.buildings[index].scaffolds[idx].reserved_by = None;
        return;
    }
    let blocked = !s.is_top_of_col || scaffold_needed(site, cell)
        || in_use(world, site, cell)
        || !world.terrain.is_walkable(stand.x, stand.y, stand.z)
        || !hammer_path(&world.terrain, stand, cell);
    let site = &mut world.buildings[index];
    let blocked = blocked || !site.safe_change(&world.terrain, &world.citizens, super::retreat::Change::Remove(cell), None);
    let s = &mut site.scaffolds[idx];
    s.reserved_by = None;
    if blocked { s.skip_until = world.sim_time + 0.45; return; }
    s.removed = true;
    set_top(site, cell - IVec3::Y, true);
    world.terrain.remove_built_scaffold(cell);
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    world.events.push(SimEvent::SupportRemoved { pos: cell.as_vec3() + Vec3::splat(0.5) });
}
