use glam::IVec3;
use sh_assets::vanilla::items::FurnitureSpec;

use super::{BuildWorkKind, ConstructionSite, GameWorld, VoxelWorld, hammer, hammer_path, work_stations};
use crate::building::SiteFixture;
use crate::pathfinder::FastSet;

//工人领取物资、返回工地和落锤时必须仍持有同一项施工预约。
pub(crate) fn assigned(world: &mut GameWorld, kind: BuildWorkKind, worker: usize) -> Option<usize> {
    let (BuildWorkKind::BuildVoxel { site_id, .. } | BuildWorkKind::PlaceSiteFixture { site_id, .. }
        | BuildWorkKind::DigFoundation { site_id, .. }) = kind else {
        return None;
    };
    let who = world.citizens[worker].id;
    let owner = world.citizens[worker].work_player();
    let index = world.building_index(site_id).filter(|&i| world.buildings[i].owner == owner)?;
    if let BuildWorkKind::DigFoundation { idx, .. } = kind {
        let site = &world.buildings[index];
        let cut = site.excavation.get(idx)?;
        return (site.phase == crate::ConstructionPhase::Clearing && !cut.done && cut.reserved_by == Some(who)
            && crate::mining::can_dig(&world.terrain, cut.cell)).then_some(index);
    }
    let site = &mut world.buildings[index];
    let valid = match kind {
        BuildWorkKind::BuildVoxel { idx, .. } if site.phase == crate::ConstructionPhase::Building => site.voxels.get(idx)
            .is_some_and(|v| !v.placed && v.reserved_by == Some(who)),
        BuildWorkKind::PlaceSiteFixture { idx, .. } if matches!(site.phase,
            crate::ConstructionPhase::Building | crate::ConstructionPhase::PlacingFixtures) => site.fixtures.get(idx)
            .is_some_and(|f| !f.placed && f.reserved_by == Some(who)),
        _ => false,
    };
    if !valid { return None; }
    //读档后，正在送料的工人可能先于新一轮派工到达。
    site.prepare_plan(&world.terrain, &world.resources);
    Some(index)
}

//头顶和身体所在的一列要给挥锤动作留出空间。
fn outside_voxel(feet: IVec3, target: IVec3) -> bool {
    feet.x != target.x || feet.z != target.z || target.y < feet.y || target.y > feet.y + 2
}

//初次派工和工人领料回程按同样的距离、净空和遮挡挑选工位。
pub(super) fn voxel_stands(terrain: &VoxelWorld, target: IVec3, reach: sh_assets::vanilla::construction::HammerReach) -> Vec<IVec3> {
    hammer::stands(target, reach).filter(|&p| outside_voxel(p, target) && terrain.is_walkable(p.x, p.y, p.z)
        && hammer::allows(terrain, p, target, reach)).collect()
}

//优先站在墙线与家具占地之外。狭窄工地仍允许从尚未封闭的内部施工。
pub(super) fn prefer_clear(site: &ConstructionSite, goals: &mut Vec<IVec3>) {
    let clear = |p: &IVec3| !site.plan.protected(*p) && !site.plan.protected(*p + IVec3::Y);
    if goals.iter().any(clear) { goals.retain(clear); }
}

//实心摆件按落成后的通行净空避让，门窗与可通行装饰只检查身体范围。
fn overlaps<'a>(terrain: &'a VoxelWorld, origin: IVec3, yaw: f32, spec: Option<&'a FurnitureSpec>) -> impl Fn(IVec3) -> bool + 'a {
    let angle = (yaw.to_degrees() / 90.0).round() as i32 * 90;
    let solid = spec.is_some_and(|s| s.blocks_walk && !s.is_portal);
    move |p| {
        let feet = p - origin;
        let height = if solid { terrain.stand_clearance(p) } else { 2 };
        let top = feet + IVec3::Y * (height - 1);
        spec.map_or_else(|| feet.x == 0 && feet.z == 0 && (-1..=0).contains(&feet.y), |s| s.rotated_regions(angle).any(|(lo, hi)|
            top.cmpge(lo).all() && feet.cmplt(hi).all()))
    }
}

//派工、搭架和落锤共用配件的旋转占地。可通行装饰在外侧受阻时允许就地安装。
pub(super) fn fixture_footprint<'a>(world: &'a GameWorld, f: &SiteFixture) -> (bool, impl Fn(IVec3) -> bool + 'a) {
    let spec = world.resources.find(&f.uri).and_then(|id| world.resources.get(id).meta.furniture.as_ref());
    (spec.is_none_or(|s| s.blocks_walk || s.is_portal), overlaps(&world.terrain, f.cell, f.yaw, spec))
}

//优先使用当前工人能到达的外侧工位。只有外围不通时，才允许在可通行的装饰范围内安装。
pub(super) fn fixture_stands(world: &GameWorld, site: &ConstructionSite, idx: usize, start: IVec3) -> Vec<IVec3> {
    let f = &site.fixtures[idx];
    let (strict, inside) = fixture_footprint(world, f);
    let mut seen = FastSet::default();
    let mut goals = Vec::new();
    let mut fallback = Vec::new();
    for &edge in &site.plan.fixture_edges[idx] {
        for p in work_stations(&world.terrain, edge) {
            if !seen.insert(p) { continue; }
            if !inside(p) {
                goals.push(p);
            } else if !strict {
                fallback.push(p);
            }
        }
    }
    site.plan.retreat.avoid_inside(f.cell, &mut goals);
    if !fallback.is_empty() && !world.topology.any_connected(start, &goals) {
        site.plan.retreat.avoid_inside(f.cell, &mut fallback);
        goals.extend(fallback);
    }
    goals
}

//查出挡住实心配件的居民或已预约的工位。可通行的门和装饰没有这项限制。
pub(super) fn fixture_blocker(world: &GameWorld, f: &SiteFixture) -> Option<usize> {
    let spec = world.resources.find(&f.uri).and_then(|id| world.resources.get(id).meta.furniture.as_ref());
    blocking_citizen(world, f.cell, f.yaw, spec)
}

//工地配件与独立摆件共用碰撞范围，独立安装时可以请空闲居民走到外围。
pub(crate) fn blocking_citizen(world: &GameWorld, cell: IVec3, yaw: f32, spec: Option<&FurnitureSpec>) -> Option<usize> {
    let spec = spec.filter(|s| s.blocks_walk && !s.is_portal)?;
    let inside = overlaps(&world.terrain, cell, yaw, Some(spec));
    world.citizens.iter().position(|c| inside(c.cell_pos()) || c.build_stand().is_some_and(|(_, p)| inside(p)))
}

//送达与落锤时只检查脚下的格子。长桌或宽门朝最近的可触及边缘安装。
pub(crate) fn contact(world: &GameWorld, index: usize, kind: BuildWorkKind, feet: IVec3) -> Option<IVec3> {
    if !world.terrain.is_walkable(feet.x, feet.y, feet.z) { return None; }
    let site = &world.buildings[index];
    match kind {
        BuildWorkKind::DigFoundation { idx, .. } => {
            let cell = site.excavation[idx].cell;
            world.can_mine_from(cell, feet).then_some(cell)
        }
        BuildWorkKind::BuildVoxel { idx, .. } => {
            let target = site.voxels[idx].world_cell;
            (outside_voxel(feet, target) && hammer::allows(&world.terrain, feet, target, site.plan.reach)).then_some(target)
        }
        BuildWorkKind::PlaceSiteFixture { idx, .. } => {
            let f = &site.fixtures[idx];
            let (strict, inside) = fixture_footprint(world, f);
            if strict && inside(feet) { return None; }
            site.plan.fixture_edges[idx].iter().copied()
                .filter(|&p| hammer_path(&world.terrain, feet, p))
                .min_by_key(|p| (*p - feet).length_squared())
        }
        _ => None,
    }
}

//用一次多目标寻路选择当前可到达的工位，保留原来的砌块或配件预约。
pub(crate) fn route(world: &GameWorld, owner: u8, index: usize, kind: BuildWorkKind, start: IVec3) -> Option<(IVec3, Vec<IVec3>)> {
    let site = &world.buildings[index];
    let goals = match kind {
        BuildWorkKind::DigFoundation { idx, .. } => world.mining_stand_goals(site.excavation[idx].cell),
        BuildWorkKind::BuildVoxel { idx, .. } => {
            let mut goals = voxel_stands(&world.terrain, site.voxels[idx].world_cell, site.plan.reach);
            site.plan.retreat.avoid_inside(site.voxels[idx].world_cell, &mut goals);
            goals.retain(|&p| world.topology.are_connected(start, p));
            site.filter_stands(world, idx, &mut goals);
            prefer_clear(site, &mut goals);
            goals
        }
        BuildWorkKind::PlaceSiteFixture { idx, .. } => {
            let mut goals = fixture_stands(world, site, idx, start);
            goals.retain(|&p| world.topology.are_connected(start, p));
            prefer_clear(site, &mut goals);
            goals
        }
        _ => return None,
    };
    if goals.is_empty() { return None; }
    let path = world.site_path(owner, start, &goals)?;
    Some((path.last().copied().unwrap_or(start), path))
}
