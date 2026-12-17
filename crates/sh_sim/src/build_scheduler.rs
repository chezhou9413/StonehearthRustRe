use glam::{IVec3, Vec3};
use sh_assets::building_template::BuildVoxelKind;

use crate::building::{BuildWorkKind, ConstructionPhase, ConstructionSite};
use crate::entity::{AnimState, CitizenTask, HeldTool};
use crate::resources::SimEvent;
use crate::voxel_world::VoxelWorld;
use crate::world::GameWorld;

mod access;
mod clearance;
mod ground;
mod masonry;
mod monitor;
mod pickup;
use pickup::{Access, Need, Pickups};
pub(crate) mod stations;
mod support_work;
mod teardown;
pub(crate) mod completion;
mod demolition;
pub(crate) mod plan;

//清障、砌筑和配件完成后，先让附近居民撤出，再分批拆除施工支架。
pub fn update_construction_phases(world: &mut GameWorld) {
    for index in (0..world.buildings.len()).rev() {
        let site = &mut world.buildings[index];
        match site.phase {
            ConstructionPhase::Clearing => ground::advance(world, index),
            //停工不撤掉已经派出的采集指令，每模拟秒同步一次仍需清理的位置。
            ConstructionPhase::Paused if site.work_phase() == ConstructionPhase::Clearing
                && world.tick_count % 20 == 1 => ground::advance(world, index),
            ConstructionPhase::Building if site.voxels.iter().all(|v| v.placed) => {
                if site.fixtures.iter().any(|f| !f.placed) {
                    site.unreachable_cells.clear();
                    site.missing_reason = None;
                    site.phase = ConstructionPhase::PlacingFixtures;
                    world.rev_world_state = world.rev_world_state.wrapping_add(1);
                } else {
                    completion::begin(world, index);
                }
            }
            ConstructionPhase::PlacingFixtures if site.fixtures.iter().all(|f| f.placed) => completion::begin(world, index),
            ConstructionPhase::TeardownScaffolding => completion::advance(world, index),
            ConstructionPhase::Demolishing => demolition::advance(world, index),
            _ => {}
        }
    }
}

//居民到位后依次完成取件、挥锤或安装动作。
pub fn step_citizen_build_work(world: &mut GameWorld, c_idx: usize, dt: f32, budget: &mut usize) {
    let CitizenTask::BuildWork {
        stand,
        kind,
        mut target_pos,
        mut remaining,
        mut swing_timer,
    } = world.citizens[c_idx].task
    else {
        return;
    };

    if let BuildWorkKind::ClearSiteItem { site_id, item_id } = kind {
        clearance::advance(world, c_idx, site_id, item_id);
        return;
    }
    let feet = world.citizens[c_idx].cell_pos();
    let elapsed = dt * world.citizens[c_idx].effective_work_speed(&world.resources);
    let mut cast_duration = None;
    if let BuildWorkKind::BuildStandaloneFurniture { furn_id } = kind {
        let c = &mut world.citizens[c_idx];
        if c.idle_timer > 0.0 {
            c.idle_timer -= dt;
            if c.idle_timer > 0.0 { return; }
        }
        //取件、到位和实际交付时检查场地，动作播放期间不反复扫描周围的家具。
        let working = match c.anim_state {
            AnimState::CastGeomancer => c.anim_time < c.geomancer_cast_seconds(&world.resources),
            AnimState::Work => swing_timer > 0.0 && remaining > elapsed,
            _ => false,
        };
        let action = if feet == stand && working {
            c.anim_state
        } else {
            let Some(action) = world.advance_installation(c_idx, furn_id, stand, budget) else { return; };
            action
        };
        if action == AnimState::CastGeomancer {
            cast_duration = Some(world.citizens[c_idx].geomancer_cast_seconds(&world.resources));
        }
    }
    if matches!(kind, BuildWorkKind::BuildVoxel { .. } | BuildWorkKind::PlaceSiteFixture { .. }
        | BuildWorkKind::DigFoundation { .. }) {
        //派工和取货之间可能暂停、转派或拆除，先核对工地和预约再拿走材料。
        let Some(site) = stations::assigned(world, kind, c_idx) else {
            crate::scheduler::interrupt_citizen_task(world, c_idx, false);
            return;
        };
        if !crate::work_supplies::prepare_build(world, c_idx, site, kind, stand, target_pos, remaining, budget) { return; }
        //只在到位和落锤时检查遮挡，避免每帧重复扫描配件轮廓。
        if feet != stand || swing_timer == 0.0 || remaining <= elapsed {
            if feet == stand && let Some(edge) = stations::contact(world, site, kind, feet) {
                target_pos = edge.as_vec3() + Vec3::splat(0.5);
            } else {
                if *budget == 0 { return; }
                *budget -= 1;
                let Some((stand, path)) = stations::route(world, site, kind, feet) else {
                    crate::scheduler::interrupt_citizen_task(world, c_idx, true);
                    return;
                };
                let c = &mut world.citizens[c_idx];
                c.task = CitizenTask::BuildWork { stand, kind, target_pos, remaining, swing_timer };
                c.path = path.into();
                c.held_tool = None;
                return;
            }
        }
    } else if matches!(kind, BuildWorkKind::BuildLadder { .. } | BuildWorkKind::BuildScaffold { .. }
        | BuildWorkKind::BuildStandaloneLadder { .. } | BuildWorkKind::TeardownStandaloneLadder { .. }
        | BuildWorkKind::TeardownScaffold { .. }) && feet != stand {
        if *budget == 0 { return; }
        *budget -= 1;
        if let Some(path) = crate::pathfinder::find_path(&world.terrain, feet, stand) {
            world.citizens[c_idx].path = path.into();
        } else { crate::scheduler::interrupt_citizen_task(world, c_idx, true); }
        return;
    }
    let dir = target_pos - world.citizens[c_idx].pos;
    if dir.x * dir.x + dir.z * dir.z > 1e-4 {
        world.citizens[c_idx].yaw = dir.x.atan2(dir.z);
    }

    if let Some(duration) = cast_duration {
        //召唤石留在手上，等一轮施法动画结束才交付。中途打断仍然按搬运任务返还。
        let c = &mut world.citizens[c_idx];
        c.held_tool = None;
        if c.anim_state != AnimState::CastGeomancer {
            c.set_anim(AnimState::CastGeomancer, true);
        }
        remaining = duration - c.anim_time;
    } else {
        let digging = matches!(kind, BuildWorkKind::DigFoundation { .. });
        let rules = world.resources.construction_rules();
        let c = &mut world.citizens[c_idx];
        if !digging && elapsed > 0.0 {
            //只提交这一模拟步实际跨过的时点。暂停、改道和等待让路期间不预排声效。
            let end = if remaining <= elapsed { rules.duration } else { swing_timer + elapsed };
            for &at in &rules.hammer_cues {
                if at > end { break; }
                if swing_timer > 0.0 && at <= swing_timer { continue; }
                let is_stone = matches!(kind, BuildWorkKind::BuildVoxel { site_id, idx } if world.buildings.iter()
                    .find(|s| s.id == site_id).is_some_and(|s| s.voxels[idx].mat != sh_assets::building_template::BuildMaterial::Wood));
                world.events.push(SimEvent::BuildHammerHit { pos: c.pos, yaw: c.yaw, at, is_stone });
            }
        }
        //从动作第一帧面向工位挥锤。音轨和扬尘由同一动作时间触发。
        if swing_timer == 0.0 || c.anim_state != AnimState::Work {
            c.set_anim(AnimState::Work, true);
        }
        swing_timer += elapsed;
        c.anim_time = swing_timer * rules.speed;
        c.held_tool = Some(if digging { HeldTool::Pickaxe } else { HeldTool::Hammer });
        remaining -= elapsed;
    }
    if remaining > 0.0 {
        world.citizens[c_idx].task = CitizenTask::BuildWork {
            stand,
            kind,
            target_pos,
            remaining,
            swing_timer,
        };
        return;
    }

    if let BuildWorkKind::BuildVoxel { site_id, idx } = kind {
        if masonry::finish(world, site_id, idx, c_idx) { return; }
    } else {
        complete_build_work(world, kind, c_idx, budget);
    }
    world.citizens[c_idx].held_tool = None;
    world.citizens[c_idx].task = CitizenTask::Idle;
    if cast_duration.is_some() { world.citizens[c_idx].set_anim(AnimState::Idle, true); }
    world.citizens[c_idx].idle_timer = 0.01;
}

//完成一项现场工序，只有建成的部件才更新碰撞与通行。
fn complete_build_work(world: &mut GameWorld, kind: BuildWorkKind, c_idx: usize, budget: &mut usize) {
    let owner = world.citizens[c_idx].work_player();
    match kind {
        BuildWorkKind::DigFoundation { site_id, idx } => {
            if let Some(cut) = world.buildings.iter_mut().find(|s| s.id == site_id).and_then(|s| s.excavation.get_mut(idx)) {
                let cell = cut.cell;
                cut.done = true;
                cut.reserved_by = None;
                world.complete_mine_voxel(cell, owner, world.citizens[c_idx].cell_pos());
            }
        }
        BuildWorkKind::BuildStandaloneLadder { ladder_id, segment } => world.finish_ladder_work(ladder_id, segment, c_idx, false),
        BuildWorkKind::TeardownStandaloneLadder { ladder_id, segment } => world.finish_ladder_work(ladder_id, segment, c_idx, true),
        BuildWorkKind::BuildLadder { site_id, idx } => support_work::finish(world, site_id, idx, c_idx, true),
        BuildWorkKind::BuildScaffold { site_id, idx } => support_work::finish(world, site_id, idx, c_idx, false),
        BuildWorkKind::BuildVoxel { .. } | BuildWorkKind::ClearSiteItem { .. } =>
            unreachable!("砌筑与清障搬运由各自的工序结算"),
        BuildWorkKind::PlaceSiteFixture { site_id, idx } => {
            let Some(site) = world.buildings.iter().position(|s| s.id == site_id) else { return; };
            let f = &world.buildings[site].fixtures[idx];
            let who = world.citizens[c_idx].id;
            if !world.fixture_supported(f) {
                release_build_lock(world, kind, who, true);
                return;
            }
            if let Some(other) = stations::fixture_blocker(world, f) {
                //只请空闲居民移到配件外围。已送到的成品保留在工地，下次派工无需重复领料。
                if *budget > 0 && world.may_step_aside(other, owner) {
                    let start = world.citizens[other].cell_pos();
                    let goals = stations::fixture_stands(world, &world.buildings[site], idx, start);
                    if !goals.is_empty() { world.step_aside(other, &goals, budget); }
                }
                release_build_lock(world, kind, who, true);
                return;
            }
            if !world.buildings[site].free_build && !f.delivered_to_site() {
                world.buildings[site].fixtures[idx].reserved_by = None;
                return;
            }
            let plant = world.resources.find(&f.uri).is_some_and(|id| world.resources.get(id).meta.raw_category == "plants");
            let (pos, furniture_id) = world.finish_site_fixture(site, idx);
            if plant { crate::world_gameplay::traits::plant_contact(world, c_idx); }
            world.events.push(SimEvent::FurnitureBuilt { pos, owner: world.buildings[site].owner, furniture_id });
        }
        BuildWorkKind::TeardownScaffold { site_id, idx } => support_work::remove(world, site_id, idx, c_idx),
        BuildWorkKind::TeardownLadder { site_id, idx } => {
            if let Some(site) = world.buildings.iter_mut().find(|s| s.id == site_id)
                && let Some(lad) = site.ladders.get_mut(idx)
            {
                lad.removed = true;
                lad.reserved_by = None;
                let cell = lad.cell;
                world.terrain.remove_built_ladder(cell);
                world.events.push(SimEvent::SupportRemoved {
                    pos: cell.as_vec3() + Vec3::splat(0.5),
                });
            }
        }
        BuildWorkKind::BuildStandaloneFurniture { furn_id } => {
            if let Some(fidx) = world.furniture.iter().position(|f| f.id == furn_id) {
                world.finish_installation(fidx, Some(c_idx));
            }
        }
    }
}

//先按连通区筛出能走到的出口，再从中挑选近处的落脚点。
pub fn rooftop_evacuation_goals(world: &GameWorld, c_cell: IVec3) -> Option<Vec<IVec3>> {
    for site in &world.buildings {
        if !site.phase.evacuating() {
            continue;
        }
        if !needs_exit(&world.terrain, site, c_cell) {
            continue;
        }
        let mut goals = collect_exterior_ground_cells(&world.terrain, site, c_cell);
        goals.retain(|p| world.topology.are_connected(c_cell, *p));
        goals.truncate(16);
        if !goals.is_empty() {
            return Some(goals);
        }
    }
    None
}

//低处支架和梯子也可能是唯一落脚点，撤离派工与收架必须检查同一组位置。
fn needs_exit(terrain: &VoxelWorld, site: &ConstructionSite, cell: IVec3) -> bool {
    let (mn, mx) = site.bounds_xz();
    let below = cell - IVec3::Y;
    if terrain.nav_flags(below.x, below.y, below.z) & crate::voxel_world::NAV_SCAFFOLD != 0
        && site.scaffolds.iter().any(|s| s.built && !s.removed && s.cell == below) { return true; }
    if terrain.is_ladder(cell.x, cell.y, cell.z) && !terrain.is_solid_support(below.x, below.y, below.z)
        && site.ladders.iter().any(|l| l.built && !l.removed && l.cell == cell) { return true; }
    if cell.x < mn.x || cell.x > mx.x || cell.z < mn.y || cell.z > mx.y { return false; }
    let high = cell.y >= site.origin.y + 3;
    let evacuate = if site.phase == ConstructionPhase::Demolishing {
        high || !terrain.get(cell.x, below.y - 1, cell.z).is_solid()
    } else {
        high && !site.plan.exits.reachable(terrain, cell)
    };
    evacuate
        && site.voxels.iter().any(|v| v.placed && v.world_cell == below)
}

//沿外墙向外检查三圈，包括窄巷和贴地铺设的道路，按居民到出口的距离排序。
fn collect_exterior_ground_cells(terrain: &VoxelWorld, site: &ConstructionSite, ref_cell: IVec3) -> Vec<IVec3> {
    let (mn, mx) = site.bounds_xz();
    let mut perim = Vec::new();
    let mut consider = |x: i32, z: i32| {
        let Some(y) = terrain.surface_y(x, z) else { return; };
        if !terrain.is_dry_ground(x, z) { return; }
        let paved = terrain.nav_flags(x, y + 1, z) & crate::voxel_world::NAV_BUILT_SOLID != 0;
        let feet = y + 1 + i32::from(paved);
        if terrain.is_walkable(x, feet, z) {
            perim.push(IVec3::new(x, feet, z));
        }
    };
    for margin in 1..=3 {
        for x in mn.x - margin..=mx.x + margin {
            consider(x, mn.y - margin);
            consider(x, mx.y + margin);
        }
        for z in mn.y - margin + 1..mx.y + margin {
            consider(mn.x - margin, z);
            consider(mx.x + margin, z);
        }
    }
    perim.sort_by_key(|p| (p.x - ref_cell.x).abs() + (p.z - ref_cell.z).abs());
    perim
}

//取料前后都优先选择本城附近的工地，按与建筑边界的距离排序。
fn nearby_sites(world: &GameWorld, owner: u8, pos: Vec3) -> Vec<(usize, f32)> {
    let mut sites = world.buildings.iter().enumerate().filter(|(_, site)| site.owner == owner
        && matches!(site.phase, ConstructionPhase::Clearing | ConstructionPhase::Building | ConstructionPhase::PlacingFixtures))
        .map(|(idx, site)| {
            let min = site.origin.as_vec3();
            let max = min + site.size.as_vec3();
            (idx, pos.distance_squared(pos.clamp(min, max)))
        }).collect::<Vec<_>>();
    sites.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    sites
}

//有余料时直接寻找能继续砌筑的工位，不为换一面墙先回仓再取同一件货。
pub(crate) fn reuse_material(world: &mut GameWorld, worker: usize, kind: crate::ResourceId)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let c = &world.citizens[worker];
    let (who, owner, pos) = (c.id, c.work_player(), c.pos);
    let compatible = sh_assets::building_template::BuildMaterial::ALL.map(|mat| {
        Some(if world.matches_build_material(kind, mat) { Access::Ready } else { Access::Empty })
    });
    for (index, _) in nearby_sites(world, owner, pos) {
        let site = &mut world.buildings[index];
        if site.free_build || site.phase != ConstructionPhase::Building { continue; }
        let Some(y) = site.active_build_y() else { continue; };
        site.prepare_plan(&world.terrain, &world.resources);
        let mut available = compatible;
        if let Some((idx, goals)) = pick_buildable_voxel(world, &world.buildings[index], y, pos, world.sim_time,
            &mut available, &mut monitor::AccessCheck::default(), None) {
            return Some(reserve_voxel(world, index, idx, who, goals));
        }
    }
    None
}

//预约施工目标后由批量寻路阶段确认站位。
fn reserve_voxel(world: &mut GameWorld, index: usize, idx: usize, who: u32, goals: Vec<IVec3>)
    -> (BuildWorkKind, Vec3, Vec<IVec3>) {
    monitor::set_issue(world, index, Vec::new(), None);
    let site = &mut world.buildings[index];
    let v = &mut site.voxels[idx];
    v.reserved_by = Some(who);
    (BuildWorkKind::BuildVoxel { site_id: site.id, idx }, v.world_cell.as_vec3() + Vec3::splat(0.5), goals)
}

//独立家具只要求安装资格。需要地术师的物品仍由在职地术师接单。
fn pick_installation(world: &mut GameWorld, worker_idx: usize) -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let worker = &world.citizens[worker_idx];
    let (citizen_id, citizen_pos, owner) = (worker.id, worker.pos, worker.work_player());
    let geomancer = worker.job == crate::JobId::Geomancer;
    let start = worker.cell_pos();
    let mut best_furn = None;
    let mut best_distance = f32::INFINITY;
    for (idx, f) in world.furniture.iter().enumerate() {
        if f.owner != owner || f.built || f.reserved_by.is_some() { continue; }
        if world.cooldowns.is_cooling(crate::nav::FailureCooldowns::pack_cell(5, f.cell), world.tick_count) { continue; }
        if !geomancer && f.requires_geomancer(&world.resources) { continue; }
        let distance = f.pos.distance_squared(citizen_pos);
        if distance >= best_distance || world.installation_plants(f).next().is_some() { continue; }
        let goals = match f.delivery {
            delivery @ (crate::installation::Delivery::Waiting(_) | crate::installation::Delivery::Relocating(_)) => {
                let unload = world.installation_stands(f);
                if !world.topology.any_connected(start, &unload) { continue; }
                world.installation_pickup(delivery)
            }
            crate::installation::Delivery::AwaitingReplacement | crate::installation::Delivery::Carrying(_) => continue,
            crate::installation::Delivery::OnSite => world.installation_stands(f),
        };
        if world.topology.any_connected(start, &goals) {
            best_distance = distance;
            best_furn = Some((idx, goals));
        }
    }
    if let Some((idx, goals)) = best_furn {
        let f = &mut world.furniture[idx];
        f.reserved_by = Some(citizen_id);
        return Some((BuildWorkKind::BuildStandaloneFurniture { furn_id: f.id }, f.pos, goals));
    }
    None
}

//撤离工地的临时通道先于日常劳作，独立梯子不占用施工组的任务。
pub(crate) fn pick_egress(world: &mut GameWorld, worker_idx: usize)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let worker = &world.citizens[worker_idx];
    let (who, start, owner) = (worker.id, worker.cell_pos(), worker.work_player());
    for index in 0..world.buildings.len() {
        let site = &world.buildings[index];
        if site.owner == owner && site.phase.evacuating() && !site.unreachable_cells.is_empty()
            && let Some(job) = access::egress(world, index, who, start) {
            return Some(job);
        }
    }
    None
}

//具备安装资格的居民也能送装门窗和建筑内家具。搭设临时通道仍需建造资格。
pub(crate) fn pick_placement(world: &mut GameWorld, worker_idx: usize, can_build: bool)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    if let Some(job) = pick_installation(world, worker_idx) { return Some(job); }
    let worker = &world.citizens[worker_idx];
    let (who, start, owner) = (worker.id, worker.cell_pos(), worker.work_player());
    let mut pickups = Pickups::new(owner);
    for (index, _) in nearby_sites(world, owner, worker.pos) {
        let site = &mut world.buildings[index];
        if !matches!(site.phase, ConstructionPhase::Building | ConstructionPhase::PlacingFixtures)
            || !site.fixtures.iter().any(|f| !f.placed && f.reserved_by.is_none()) { continue; }
        let building = site.phase == ConstructionPhase::Building;
        site.prepare_plan(&world.terrain, &world.resources);
        if let Some(job) = pick_fixtures(world, index, who, start, building, &mut pickups, can_build) {
            return Some(job);
        }
    }
    None
}

//建造组负责场地清理、地基、主体和工地支架。
pub(crate) fn pick_next_build_job(world: &mut GameWorld, worker_idx: usize)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let worker = &world.citizens[worker_idx];
    let (citizen_id, citizen_pos, owner) = (worker.id, worker.pos, worker.work_player());
    let start = worker.cell_pos();
    let now = world.sim_time;
    //一次派工内复用货源查询。下一位工人再根据刚刚产生的预约重新核算。
    let mut pickups = Pickups::new(owner);
    for (s_idx, _) in nearby_sites(world, owner, citizen_pos) {
        let phase = world.buildings[s_idx].phase;
        let site_id = world.buildings[s_idx].id;

        match phase {
            ConstructionPhase::Clearing => {
                let mut held = std::collections::HashSet::new();
                if let Some(job) = clearance::pick(world, s_idx, citizen_id, start, &mut held) { return Some(job); }
                let site = &world.buildings[s_idx];
                if !site.clear_nodes.is_empty() { continue; }
                //等货物先离开将被挖掉的地面，其他位置仍允许并行开挖。
                let mut nearest = f32::INFINITY;
                let mut next = None;
                for (idx, cut) in site.excavation.iter().enumerate() {
                    if cut.done || cut.reserved_by.is_some() || held.contains(&cut.cell) { continue; }
                    let target = cut.cell.as_vec3() + Vec3::splat(0.5);
                    let distance = citizen_pos.distance_squared(target);
                    if distance >= nearest { continue; }
                    let goals = crate::mining::mining_stand_goals(&world.terrain, cut.cell);
                    if world.topology.any_connected(start, &goals) {
                        nearest = distance;
                        next = Some((idx, target, goals));
                    }
                }
                if let Some((idx, target, goals)) = next {
                    world.buildings[s_idx].unreachable_cells.clear();
                    world.buildings[s_idx].missing_reason = None;
                    world.buildings[s_idx].excavation[idx].reserved_by = Some(citizen_id);
                    return Some((BuildWorkKind::DigFoundation { site_id, idx }, target, goals));
                }
            }
            ConstructionPhase::Building => {
                world.buildings[s_idx].prepare_plan(&world.terrain, &world.resources);
                let Some(active_y) = world.buildings[s_idx].active_build_y() else {
                    continue;
                };

                //缺少某种材料时继续查找同一工地其他可施工结构。
                let mut available = [None; 4];
                let mut check = monitor::AccessCheck::default();
                let picked = pick_buildable_voxel(world, &world.buildings[s_idx], active_y, citizen_pos, now,
                    &mut available, &mut check, Some(&mut pickups));
                if let Some((v_idx, goals)) = picked {
                    return Some(reserve_voxel(world, s_idx, v_idx, citizen_id, goals));
                }
                if let Some(job) = access::pick(world, s_idx, citizen_id, start, &check.blocked, false) { return Some(job); }
                if let Some(job) = support_work::reduce(world, s_idx, citizen_id, start) { return Some(job); }
                let site_ro = &world.buildings[s_idx];
                //等待中的工人可能马上补上支撑，只在所有剩余体素都无支撑时报告具体位置。
                if available.iter().all(Option::is_none)
                    && !site_ro.voxels.iter().any(|v| !v.placed && (v.reserved_by.is_some() || v.skip_until > now))
                    && let Some((_, v)) = site_ro.voxels.iter().enumerate().find(|(i, v)| !v.placed && site_ro.plan.ready(*i))
                {
                    let cell = v.world_cell;
                    let cells = site_ro.voxels.iter().enumerate().filter(|(i,v)| !v.placed && site_ro.plan.ready(*i))
                        .map(|(_,v)| v.world_cell).collect();
                    let reason = format!("结构悬空，请在 ({}, {}, {}) 附近补建支撑", cell.x, cell.y, cell.z);
                    monitor::set_issue(world, s_idx, cells, Some(reason));
                    continue;
                }
                if let Some((cell, reason)) = check.pickup_issue(world) {
                    monitor::set_issue(world, s_idx, vec![cell], Some(reason));
                    continue;
                }
                //货源暂时为空时，已有人领料的部分不能再次报告缺货。
                let missing = if available.contains(&Some(Access::Empty)) {
                    let unpaid = world.site_materials(site_ro).unpaid();
                    sh_assets::building_template::BuildMaterial::ALL.into_iter().enumerate()
                        .filter(|(i, _)| available[*i] == Some(Access::Empty) && unpaid[*i] > 0)
                        .map(|(_, mat)| {
                            let name = &world.resources.building_resource(mat).name;
                            match world.building_crafter(mat) {
                                Some(job) => format!("{name}（{}工坊）", job.localized_label()),
                                None => name.clone(),
                            }
                        })
                        .collect::<Vec<_>>()
                } else { Vec::new() };
                let blocked = check.unreachable();
                let cells = blocked.iter().map(|&i| site_ro.voxels[i].world_cell).collect();
                let reason = if !blocked.is_empty() { Some("等待可达的施工位置或梯子".to_owned()) }
                    else { (!missing.is_empty()).then(|| format!("等待建材　{}", missing.join("、"))) };
                monitor::set_issue(world, s_idx, cells, reason);
            }
            ConstructionPhase::PlacingFixtures => {
                if let Some(job) = access::for_installers(world, s_idx, citizen_id, start) { return Some(job); }
            }
            ConstructionPhase::TeardownScaffolding | ConstructionPhase::Demolishing => {}
            ConstructionPhase::Designing | ConstructionPhase::Completed | ConstructionPhase::Paused => {}
        }
    }
    None
}

impl crate::Citizen {
    //现场作业和仍在取料的居民都跟随工地编号，独立家具与手动梯子不属于工地。
    pub fn construction_site(&self) -> Option<u32> {
        match self.task {
            CitizenTask::BuildWork { kind: BuildWorkKind::BuildVoxel { site_id, .. }
                | BuildWorkKind::ClearSiteItem { site_id, .. }
                | BuildWorkKind::DigFoundation { site_id, .. } | BuildWorkKind::PlaceSiteFixture { site_id, .. }
                | BuildWorkKind::BuildLadder { site_id, .. } | BuildWorkKind::BuildScaffold { site_id, .. }
                | BuildWorkKind::TeardownLadder { site_id, .. } | BuildWorkKind::TeardownScaffold { site_id, .. }, .. } => Some(site_id),
            CitizenTask::WorkSupply(trip) => trip.material_job().or_else(|| trip.fixture_job()).map(|(site, _)| site),
            _ => None,
        }
    }
}

//只撤销目标建筑的工人和送料预约。手持的物资由正常搬运流程回收。
pub(crate) fn cancel_site_jobs(world: &mut GameWorld, id: u32) {
    completion::dismiss(world, id);
    for i in 0..world.citizens.len() {
        if world.citizens[i].construction_site() == Some(id) {
            crate::scheduler::interrupt_citizen_task(world, i, false);
        }
    }
}

//结束或取消单项施工任务，只有预约人可以释放工位。
pub fn release_build_lock(world: &mut GameWorld, kind: BuildWorkKind, citizen_id: u32, backoff: bool) {
    let skip_to = if backoff { world.sim_time + 0.45 } else { 0.0 };
    match kind {
        BuildWorkKind::ClearSiteItem { item_id, .. } => clearance::release(world, item_id, citizen_id, backoff),
        BuildWorkKind::DigFoundation { site_id, idx } => {
            if let Some(c) = world.buildings.iter_mut().find(|s| s.id == site_id).and_then(|s| s.excavation.get_mut(idx))
                && c.reserved_by == Some(citizen_id) { c.reserved_by = None; }
        }
        BuildWorkKind::BuildStandaloneLadder { ladder_id, .. }
        | BuildWorkKind::TeardownStandaloneLadder { ladder_id, .. } => {
            if let Some(l) = world.standalone_ladders.iter_mut().find(|l| l.id == ladder_id && l.reserved_by == Some(citizen_id)) {
                l.reserved_by = None;
            }
        }
        BuildWorkKind::BuildLadder { site_id, idx }
        | BuildWorkKind::TeardownLadder { site_id, idx } => {
            if let Some(site) = world.buildings.iter_mut().find(|s| s.id == site_id)
                && let Some(l) = site.ladders.get_mut(idx)
                && l.reserved_by == Some(citizen_id)
            {
                l.reserved_by = None;
                if backoff { l.skip_until = skip_to; }
            }
        }
        BuildWorkKind::BuildScaffold { site_id, idx }
        | BuildWorkKind::TeardownScaffold { site_id, idx } => {
            if let Some(site) = world.buildings.iter_mut().find(|s| s.id == site_id)
                && let Some(s) = site.scaffolds.get_mut(idx)
                && s.reserved_by == Some(citizen_id)
            {
                s.reserved_by = None;
                if backoff { s.skip_until = skip_to; }
            }
        }
        BuildWorkKind::BuildVoxel { site_id, idx } => {
            if let Some(site) = world.buildings.iter_mut().find(|s| s.id == site_id)
                && let Some(v) = site.voxels.get_mut(idx)
                && v.reserved_by == Some(citizen_id)
            {
                v.reserved_by = None;
                if backoff { v.skip_until = skip_to; }
            }
        }
        BuildWorkKind::PlaceSiteFixture { site_id, idx } => {
            if let Some(site) = world.buildings.iter_mut().find(|s| s.id == site_id)
                && let Some(f) = site.fixtures.get_mut(idx)
                && f.reserved_by == Some(citizen_id)
            {
                f.reserved_by = None;
                if backoff { f.skip_until = skip_to; }
            }
        }
        BuildWorkKind::BuildStandaloneFurniture { furn_id } => {
            world.return_installation(furn_id, citizen_id);
            if let Some(f) = world.furniture.iter_mut().find(|f| f.id == furn_id)
                && f.reserved_by == Some(citizen_id)
            {
                if backoff {
                    world.cooldowns.mark_failed(crate::nav::FailureCooldowns::pack_cell(5, f.cell), world.tick_count);
                }
                f.reserved_by = None;
            }
        }
    }
}

//门窗边框或室内地板建成即可送装，缺少配件时其余结构照常施工。
fn pick_fixtures(world: &mut GameWorld, site_idx: usize, who: u32, start: IVec3, building: bool,
                 pickups: &mut Pickups, can_build: bool)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let site = &world.buildings[site_idx];
    let mut best = None;
    let mut best_dist = i32::MAX;
    let mut check = monitor::AccessCheck::placement();
    let mut missing = None;
    let mut unsupported = Vec::new();
    for (idx,f) in site.fixtures.iter().enumerate() {
        if f.placed || f.reserved_by.is_some() || f.skip_until > world.sim_time { continue; }
        if building && !site.plan.fixture_ready(idx) { continue; }
        let dist = (f.cell-start).length_squared();
        if dist >= best_dist { continue; }
        if !world.fixture_supported(f) {
            if !building { unsupported.push(f.cell); }
            continue;
        }
        let need = if site.free_build || f.delivered_to_site() {
            None
        } else {
            let Some(id) = world.resources.find(&f.uri) else {
                if !building && missing.is_none() {
                    missing = Some(format!("图纸中的配件「{}」未登记", f.uri));
                }
                continue;
            };
            let need = Need::Fixture(id, f.requested_quality());
            match check.stocked(world, site.owner, start, pickups, need) {
                Access::Ready => Some(need),
                Access::Blocked(_) => continue,
                Access::Empty => {
                    if !building && missing.is_none() {
                        missing = Some(format!("等待配件「{}」送到本城库存", need.label(world)));
                    }
                    continue;
                }
            }
        };
        let mut goals = stations::fixture_stands(world, site, idx, start);
        check.filter(world, site.owner, start, idx, &mut goals, need.map(|n| (&mut *pickups, n)));
        if goals.is_empty() { continue; }
        best_dist = dist;
        best = Some((idx, goals));
    }
    if let Some((idx, goals)) = best {
        monitor::set_issue(world, site_idx, Vec::new(), None);
        let s = &mut world.buildings[site_idx];
        s.fixtures[idx].reserved_by = Some(who);
        return Some((BuildWorkKind::PlaceSiteFixture { site_id: s.id, idx }, s.fixtures[idx].cell.as_vec3()+Vec3::splat(0.5),goals));
    }
    if can_build && let Some(job) = access::pick(world, site_idx, who, start, &check.blocked, true) { return Some(job); }
    if !building {
        let blocked = check.unreachable();
        let (cells, reason) = if !unsupported.is_empty() {
            (unsupported, Some("配件缺少支撑，请补齐底面或背后的墙面".into()))
        } else if let Some((cell, reason)) = check.pickup_issue(world) {
            (vec![cell], Some(reason))
        } else if !blocked.is_empty() {
            let cells = blocked.iter().map(|&i| world.buildings[site_idx].fixtures[i].cell).collect();
            (cells, Some("配件位置需要可达的工位".into()))
        } else {
            (Vec::new(), missing)
        };
        monitor::set_issue(world, site_idx, cells, reason);
    }
    None
}


//挑出最近的施工候选格，再按距离和蓝图顺序检查站位。
fn pick_buildable_voxel(
    world: &GameWorld, site: &ConstructionSite, active_y: i32, feet: Vec3, now: f32,
    available: &mut [Option<Access>; 4], check: &mut monitor::AccessCheck, mut pickups: Option<&mut Pickups>,
) -> Option<(usize, Vec<IVec3>)> {
    let start = feet.floor().as_ivec3();
    let rules = world.resources.construction_rules();
    let height = rules.height[world.city_tier(site.owner).clamp(1, 3) as usize - 1];
    let permits = site.plan.permits(&site.voxels, height, rules.permits.voxels_per_worker);
    let mut candidates = Vec::new();
    for (idx, v) in site.voxels.iter().enumerate() {
        if v.placed || v.reserved_by.is_some() || v.skip_until > now || !site.plan.ready(idx)
            || !structural_support(&world.terrain, v.world_cell, v.kind) { continue; }
        let (top, slots) = permits[site.plan.group[idx]];
        if slots == 0 || v.world_cell.y > top { continue; }
        let mat = v.mat as usize;
        //复用余料时四种材质已按手持物填好，只有空手的工人需要查库存。
        let stock = available[mat].get_or_insert_with(|| match pickups.as_deref_mut() {
            Some(sources) if !site.free_build => check.stocked(world, site.owner, start, sources, Need::Material(v.mat)),
            _ => Access::Ready,
        });
        if *stock != Access::Ready { continue; }
        candidates.push((idx, v.world_cell.y - active_y, v.world_cell.as_vec3().distance_squared(feet)));
    }
    let compare = |a: &(usize, i32, f32), b: &(usize, i32, f32)| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)).then(a.0.cmp(&b.0));
    let first = candidates.len().min(24);
    if candidates.len() > first { candidates.select_nth_unstable_by(first, compare); }
    let (front, rest) = candidates.split_at_mut(first);
    for group in [front, rest] {
        group.sort_unstable_by(compare);
        for &(idx, _, _) in group.iter() {
            let target = site.voxels[idx].world_cell;
            let mut goals = stations::voxel_stands(&world.terrain, target);
            let supply = pickups.as_deref_mut().filter(|_| !site.free_build)
                .map(|sources| (sources, Need::Material(site.voxels[idx].mat)));
            check.filter(world, site.owner, start, idx, &mut goals, supply);
            if goals.is_empty() { continue; }
            //暂时有人占用时等待工位，不将其误报成断路或搭建多余的脚手架。
            if site.plan.work_band(idx, height).1 >= rules.permits.reserve_stand_at {
                goals.retain(|&p| site.stand_available(&world.citizens, idx, p));
            }
            if !goals.is_empty() { return Some((idx, goals)); }
        }
    }
    None
}

//工人从相邻楼板、脚手架或梯子施工，举锤范围按脚部所在格计算。
fn within_build_reach(stand: IVec3, target: IVec3) -> bool {
    let d = target - stand;
    (-1..=3).contains(&d.y) && d.x * d.x + d.z * d.z <= 4
}

//工具与目标之间要有能挥锤的空间，门窗能从边框任意一侧安装。
pub(crate) fn hammer_path(terrain: &VoxelWorld, stand: IVec3, target: IVec3) -> bool {
    if !within_build_reach(stand, target) { return false; }
    let hand = stand.as_vec3() + Vec3::new(0.5,1.25,0.5);
    let delta = target.as_vec3() + Vec3::splat(0.5) - hand;
    terrain.raycast_visible(hand, delta.normalize_or_zero(), delta.length(), |c| c == target, |c| c == target).is_none()
}

//地板从地面或梁柱展开，墙和屋檐必须与已成形的结构相接。
fn structural_support(terrain: &VoxelWorld, cell: IVec3, kind: BuildVoxelKind) -> bool {
    fixed_support(terrain, cell, kind, true)
}

//规划阶段只允许使用开挖之后会留下的地形，脚手架只作工位。
pub(crate) fn fixed_support(terrain: &VoxelWorld, cell: IVec3, kind: BuildVoxelKind, ground: bool) -> bool {
    //坡屋面及镂空楼梯相邻两级在下侧棱边相接。
    if matches!(kind, BuildVoxelKind::Roof | BuildVoxelKind::Stairs)
        && [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z].into_iter().any(|d| {
            let p = cell + d - IVec3::Y;
            terrain.nav_flags(p.x, p.y, p.z) & crate::voxel_world::NAV_BUILT_SOLID != 0
        }) { return true; }
    let below = terrain.nav_flags(cell.x, cell.y - 1, cell.z);
    if below & crate::voxel_world::NAV_BUILT_SOLID != 0
        || ground && below & crate::voxel_world::NAV_TERRAIN_SOLID != 0 { return true; }
    [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::Y].into_iter().any(|d| {
        let p = cell + d;
        terrain.nav_flags(p.x, p.y, p.z) & crate::voxel_world::NAV_BUILT_SOLID != 0
    })
}

//先枚举能站立并且锤路畅通的工作面，断开的楼层也能据此找到接梯位置。
fn work_stations(terrain: &VoxelWorld, target: IVec3) -> impl Iterator<Item = IVec3> + '_ {
    [0, -1, 1, -2, -3].into_iter().flat_map(move |dy| (-2..=2).flat_map(move |dz|
        (-2..=2).map(move |dx| target + IVec3::new(dx, dy, dz))))
        .filter(move |&p| within_build_reach(p, target) && terrain.is_walkable(p.x, p.y, p.z)
            && hammer_path(terrain, p, target))
}

//直接派工只允许选中与当前工人连通的工位。
fn site_reach_cells(world: &GameWorld, start: IVec3, target: IVec3) -> Vec<IVec3> {
    work_stations(&world.terrain, target).filter(|&p| world.topology.are_connected(start, p)).collect()
}
