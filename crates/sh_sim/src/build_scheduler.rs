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
mod retreat;
use pickup::{Access, Need, Pickups};
pub(crate) mod stations;
mod support_work;
mod teardown;
pub(crate) mod completion;
mod demolition;
pub(crate) mod plan;

//清障、砌筑和配件完成后，先让附近居民撤出，再分批拆除施工支架。
pub fn update_construction_phases(world: &mut GameWorld) {
    let _timing = sh_assets::profile::subsystem("建筑推进", concat!(module_path!(), "::update_construction_phases"));
    let revision = world.terrain.nav_revision;
    //倒序推进，竣工和拆除只移走当前项，前面尚未处理的下标保持有效。
    for slot in (0..world.spatial.buildings.open.len()).rev() {
        let index = world.spatial.buildings.open[slot];
        let site = &mut world.buildings[index];
        if world.tick_count % 10 == 1 && matches!(site.phase,
            ConstructionPhase::Building | ConstructionPhase::PlacingFixtures) {
            site.watch_exits(&world.terrain, &world.topology, &world.citizens);
        }
        match site.phase {
            ConstructionPhase::Clearing => ground::advance(world, index),
            //停工不撤掉已经派出的采集指令，每模拟秒同步一次仍需清理的位置。
            ConstructionPhase::Paused if site.work_phase() == ConstructionPhase::Clearing
                && world.tick_count % 20 == 1 => ground::advance(world, index),
            ConstructionPhase::Building if site.placed_voxel_count() == site.voxels.len() => {
                if site.fixtures.iter().any(|f| !f.placed) {
                    site.unreachable_cells.clear();
                    site.missing_reason = None;
                    site.phase = ConstructionPhase::PlacingFixtures;
                    site.plan.request_workers = true;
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
    world.spatial.foundation_revision = Some(revision);
}

//居民到位后依次完成取件、挥锤或安装动作。
pub fn step_citizen_build_work(world: &mut GameWorld, c_idx: usize, dt: f32, budget: &mut usize) {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::step_citizen_build_work"));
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
    let elapsed = dt * world.citizens[c_idx].effective_work_speed(world);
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
        if let Some(path) = world.site_path(feet, &[stand]) {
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
        if !digging && elapsed > 0.0 {
            //只提交这一模拟步实际跨过的时点。暂停、改道和等待让路期间不预排声效。
            let end = if remaining <= elapsed { rules.duration } else { swing_timer + elapsed };
            for &at in &rules.hammer_cues {
                if at > end { break; }
                if swing_timer > 0.0 && at <= swing_timer { continue; }
                let is_stone = matches!(kind, BuildWorkKind::BuildVoxel { site_id, idx } if world.building(site_id)
                    .is_some_and(|s| s.voxels[idx].mat != sh_assets::building_template::BuildMaterial::Wood));
                let c = &world.citizens[c_idx];
                world.events.push(SimEvent::BuildHammerHit { pos: c.pos, yaw: c.yaw, at, is_stone });
            }
        }
        //从动作第一帧面向工位挥锤。音轨和扬尘由同一动作时间触发。
        let c = &mut world.citizens[c_idx];
        if swing_timer == 0.0 || c.anim_state != AnimState::Work {
            c.set_anim(AnimState::Work, true);
        }
        swing_timer += elapsed;
        c.anim_time = swing_timer * if digging { rules.mine_speed } else { rules.speed };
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
        if masonry::finish(world, site_id, idx, c_idx, budget) { return; }
    } else if let BuildWorkKind::BuildLadder { site_id, idx } | BuildWorkKind::BuildScaffold { site_id, idx } = kind {
        let ladder = matches!(kind, BuildWorkKind::BuildLadder { .. });
        if support_work::finish(world, site_id, idx, c_idx, ladder) { return; }
    } else if let BuildWorkKind::BuildStandaloneLadder { ladder_id, segment }
        | BuildWorkKind::TeardownStandaloneLadder { ladder_id, segment } = kind {
        let teardown = matches!(kind, BuildWorkKind::TeardownStandaloneLadder { .. });
        if world.finish_ladder_work(ladder_id, segment, c_idx, teardown) { return; }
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
            if let Some(cut) = world.building_mut(site_id).and_then(|s| s.excavation.get_mut(idx)) {
                let cell = cut.cell;
                cut.done = true;
                cut.reserved_by = None;
                world.complete_mine_voxel(cell, c_idx);
            }
        }
        BuildWorkKind::BuildStandaloneLadder { .. } | BuildWorkKind::TeardownStandaloneLadder { .. } =>
            unreachable!("独立木梯由同一名工人连续施工"),
        BuildWorkKind::BuildVoxel { .. } | BuildWorkKind::ClearSiteItem { .. }
        | BuildWorkKind::BuildLadder { .. } | BuildWorkKind::BuildScaffold { .. } =>
            unreachable!("砌筑、搭架与清障搬运由各自的工序结算"),
        BuildWorkKind::PlaceSiteFixture { site_id, idx } => {
            let Some(site) = world.building_index(site_id) else { return; };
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
            let meta = world.resources.find(&f.uri).map(|id| &world.resources.get(id).meta);
            let plant = meta.is_some_and(|m| m.raw_category == "plants");
            if let Some(spec) = meta.and_then(|m| m.furniture.as_ref()).filter(|s| s.blocks_walk && !s.is_portal) {
                let angle = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
                let target = f.cell;
                let cells: Vec<_> = spec.fixture_cells(angle).map(|p| p + target).collect();
                if !world.buildings[site].safe_change(&world.terrain, &world.citizens,
                    retreat::Change::Close(&cells), Some(target)) {
                    release_build_lock(world, kind, who, true);
                    return;
                }
            }
            let (pos, furniture_id) = world.finish_site_fixture(site, idx);
            if plant { crate::world_gameplay::traits::plant_contact(world, c_idx); }
            world.events.push(SimEvent::FurnitureBuilt { pos, owner: world.buildings[site].owner, furniture_id });
        }
        BuildWorkKind::TeardownScaffold { site_id, idx } => support_work::remove(world, site_id, idx, c_idx),
        BuildWorkKind::TeardownLadder { site_id, idx } => {
            if let Some(site) = world.building_mut(site_id)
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

//封口避让与撤场优先于派工。暂时没有任务的高处居民也沿现有通道回到地面。
pub(crate) fn rooftop_evacuation_goals(world: &GameWorld, c: &crate::entity::Citizen, idle: bool,
    search: &mut BuildSearch) -> Option<Vec<IVec3>> {
    let c_cell = c.cell_pos();
    let mut support = None;
    for site in world.unfinished_buildings() {
        let active = matches!(site.work_phase(), ConstructionPhase::Building | ConstructionPhase::PlacingFixtures);
        if !(active && site.leaving_site(&world.terrain, c)
            || (site.phase.evacuating() || idle && active)
                && support.get_or_insert_with(|| ExitCheck::new(&world.terrain, c_cell)).required(&world.terrain, site)) { continue; }
        let region = world.topology.region_of(c_cell);
        if region == 0 { return None; }
        let exits = search.exits.entry((site.id, region)).or_insert_with(|| {
            let mut cells = exterior_ground(&world.terrain, site);
            cells.retain(|&p| world.topology.region_of(p) == region);
            cells
        });
        if exits.is_empty() { continue; }
        //相同距离按外圈的原始枚举顺序取舍，避免改变撤离目标。
        let mut order: Vec<_> = exits.iter().enumerate().map(|(i, p)|
            ((p.x - c_cell.x).abs() + (p.z - c_cell.z).abs(), i)).collect();
        if order.len() > 16 { order.select_nth_unstable(16); order.truncate(16); }
        order.sort_unstable();
        return Some(order.into_iter().map(|(_, i)| exits[i]).collect());
    }
    None
}

//低处支架和梯子也可能是唯一落脚点，撤离派工与收架必须检查同一组位置。
fn needs_exit(terrain: &VoxelWorld, site: &ConstructionSite, cell: IVec3) -> bool {
    ExitCheck::new(terrain, cell).required(terrain, site)
}

//检查多处工地时，居民当前依赖的梯子和脚手架只查一次。
struct ExitCheck {
    cell: IVec3,
    scaffold: bool,
    ladder: bool,
}

impl ExitCheck {
    //判断撤除支撑后当前格还能否站立。
    fn new(t: &VoxelWorld, cell: IVec3) -> Self {
        let scaffold = t.nav_flags(cell.x, cell.y - 1, cell.z) & crate::voxel_world::NAV_SCAFFOLD != 0;
        let ladder = t.is_ladder(cell.x, cell.y, cell.z) && !t.walkable_after_teardown(cell, false);
        Self { cell, scaffold, ladder }
    }

    //先检查临时支撑，墙外的梯架也需要撤离。
    fn required(&self, terrain: &VoxelWorld, site: &ConstructionSite) -> bool {
        let cell = self.cell;
        let below = cell - IVec3::Y;
        if self.scaffold && site.scaffolds.iter().any(|s| s.built && !s.removed && s.cell == below) { return true; }
        if self.ladder && site.ladders.iter().any(|l| l.built && !l.removed && l.cell == cell) { return true; }
        if site.phase == ConstructionPhase::TeardownScaffolding {
            return site.inside_structure(cell) && !site.permanent_exit(terrain, cell);
        }
        let (mn, mx) = site.bounds_xz();
        if cell.x < mn.x || cell.x > mx.x || cell.z < mn.y || cell.z > mx.y { return false; }
        let high = cell.y >= site.origin.y + 2;
        let evacuate = if site.phase == ConstructionPhase::Demolishing {
            high || !terrain.get(cell.x, below.y - 1, cell.z).is_solid()
        } else {
            high
        };
        evacuate && site.plan.built_at(&site.voxels, below)
    }
}

//沿外墙向外检查三圈，包括窄巷和贴地铺设的道路。
fn exterior_ground(terrain: &VoxelWorld, site: &ConstructionSite) -> Vec<IVec3> {
    let (mn, mx) = site.bounds_xz();
    let mut perim = Vec::new();
    let mut consider = |x: i32, z: i32| {
        if let Some(p) = retreat::ground(terrain, x, z) { perim.push(p); }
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
    perim
}

//搭梯、拆架按距参考点由近及远选择出口。
fn collect_exterior_ground_cells(terrain: &VoxelWorld, site: &ConstructionSite, ref_cell: IVec3) -> Vec<IVec3> {
    let mut perim = exterior_ground(terrain, site);
    perim.sort_by_key(|p| (p.x - ref_cell.x).abs() + (p.z - ref_cell.z).abs());
    perim
}

//同轮共享待装家具、施工顺序和同区无工可派的结果，工位预约仍逐人核对。
#[derive(Default)]
pub(crate) struct BuildSearch {
    fronts: crate::pathfinder::FastMap<u32, plan::WorkFront>,
    workers: monitor::WorkerRegions,
    regions: crate::pathfinder::FastMap<(u32, u32), bool>,
    exits: crate::pathfinder::FastMap<(u32, u32), Vec<IVec3>>,
    waiting: crate::pathfinder::FastSet<(u32, u32, Option<crate::ResourceId>)>,
    waiting_fixtures: crate::pathfinder::FastSet<(u32, u32, bool)>,
    pub(crate) installations: Vec<usize>,
    worker: Option<u32>,
    nearby: Vec<(usize, f32)>,
}

impl BuildSearch {
    //同一工人查找安装和砌筑任务时只按距离排一次序。
    fn rank_sites(&mut self, world: &GameWorld, worker: &crate::Citizen) {
        if self.worker == Some(worker.id) { return; }
        self.worker = Some(worker.id);
        self.nearby.clear();
        let owner = worker.work_player();
        let region = world.topology.region_of(worker.cell_pos());
        for &i in &world.spatial.buildings.open {
            let site = &world.buildings[i];
            if site.owner != owner || !matches!(site.phase, ConstructionPhase::Clearing
                | ConstructionPhase::Building | ConstructionPhase::PlacingFixtures) { continue; }
            //工地附近可能已有断开的屋顶。按连通区公用筛选结果，接梯救援走独立通道。
            //清障还要清运工区外的物品，读档后的首次派工需要先恢复真实占地。
            if site.phase != ConstructionPhase::Clearing && site.plan.has_footprint()
                && !*self.regions.entry((site.id, region)).or_insert_with(|| site.has_access_region(world, region)) {
                sh_assets::profile::count("跳过不连通工区", 1);
                continue;
            }
            let min = site.origin.as_vec3();
            let max = min + site.size.as_vec3();
            self.nearby.push((i, worker.pos.distance_squared(worker.pos.clamp(min, max))));
        }
        self.nearby.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    }
}

//整料和余料都按工地认可的材质续工，未开封的整料仍在首次落锤时结算。
pub(crate) fn reuse_material(world: &mut GameWorld, worker: usize, kind: crate::ResourceId, search: &mut BuildSearch)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let c = &world.citizens[worker];
    let (who, pos) = (c.id, c.pos);
    let materials = world.resources.materials_for_item(kind);
    if materials.is_empty() { return None; }
    let mut available = vec![Some(Access::Empty); world.resources.building_materials().len()];
    for mat in materials { available[mat.slot()] = Some(Access::Ready); }
    let region = world.topology.region_of(c.cell_pos());
    search.rank_sites(world, c);
    for slot in 0..search.nearby.len() {
        let index = search.nearby[slot].0;
        let site = &mut world.buildings[index];
        if site.free_build || site.phase != ConstructionPhase::Building { continue; }
        let key = (site.id, region, Some(kind));
        if search.waiting.contains(&key) { continue; }
        site.prepare_plan(&world.terrain, &world.resources);
        let mut check = monitor::AccessCheck::new(&mut search.workers, site.owner, false);
        let front = search.fronts.entry(key.0).or_insert_with(|| plan::WorkFront::collect(world, index));
        if let Some((idx, goals)) = pick_buildable_voxel(world, index, pos, front,
            &mut available, &mut check, None) {
            return Some(reserve_voxel(world, index, idx, who, goals));
        }
        search.waiting.insert(key);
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
fn pick_installation(world: &mut GameWorld, worker_idx: usize, pending: &[usize]) -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let worker = &world.citizens[worker_idx];
    let (citizen_id, citizen_pos, owner) = (worker.id, worker.pos, worker.work_player());
    let geomancer = worker.job == crate::JobId::Geomancer;
    let start = worker.cell_pos();
    let mut best_furn = None;
    let mut best_distance = f32::INFINITY;
    for &idx in pending {
        let f = &world.furniture[idx];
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
            crate::installation::Delivery::AwaitingReplacement | crate::installation::Delivery::AwaitingPlant(_)
                | crate::installation::Delivery::Carrying(_) => continue,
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
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::pick_egress"));
    let worker = &world.citizens[worker_idx];
    let (who, start, owner) = (worker.id, worker.cell_pos(), worker.work_player());
    let region = world.topology.region_of(start);
    if region == 0 { return None; }
    //每次巡查撤离情况或地形变化后重算。只复用无可派梯段的结果，成功预约后仍能接其他楼层。
    let check = (world.terrain.nav_revision, world.tick_count.saturating_sub(1) / 10);
    for slot in 0..world.spatial.buildings.open.len() {
        let index = world.spatial.buildings.open[slot];
        let site = &mut world.buildings[index];
        if site.owner != owner || !site.needs_rescue() { continue; }
        let retreat = &mut site.plan.retreat;
        if retreat.check != check {
            retreat.check = check;
            retreat.waiting.clear();
        } else if retreat.waiting.contains(&region) {
            continue;
        }
        if let Some(job) = access::egress(world, index, who, start) {
            return Some(job);
        }
        world.buildings[index].plan.retreat.waiting.push(region);
    }
    None
}

//具备安装资格的居民也能送装门窗和建筑内家具。搭设临时通道仍需建造资格。
pub(crate) fn pick_placement(world: &mut GameWorld, worker_idx: usize, can_build: bool, search: &mut BuildSearch)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::pick_placement"));
    if let Some(job) = pick_installation(world, worker_idx, &search.installations) { return Some(job); }
    let worker = &world.citizens[worker_idx];
    let (who, start, owner) = (worker.id, worker.cell_pos(), worker.work_player());
    let mut pickups = Pickups::new(owner);
    search.rank_sites(world, worker);
    let region = world.topology.region_of(start);
    for &(index, _) in &search.nearby {
        let site = &mut world.buildings[index];
        if !matches!(site.phase, ConstructionPhase::Building | ConstructionPhase::PlacingFixtures)
            || site.fixtures.is_empty() { continue; }
        //派工期间只会增加预约。不同连通区、能搭梯和只能安装的工人分别判断。
        let key = (site.id, region, can_build);
        if search.waiting_fixtures.contains(&key) { continue; }
        if !site.fixtures.iter().any(|f| !f.placed && f.reserved_by.is_none() && f.skip_until <= world.sim_time) {
            search.waiting_fixtures.insert(key);
            continue;
        }
        let building = site.phase == ConstructionPhase::Building;
        site.prepare_plan(&world.terrain, &world.resources);
        let mut check = monitor::AccessCheck::new(&mut search.workers, owner, true);
        if let Some(job) = pick_fixtures(world, index, who, start, building, &mut pickups, can_build, &mut check) {
            return Some(job);
        }
        search.waiting_fixtures.insert(key);
    }
    None
}

//建造组负责场地清理、地基、主体和工地支架。
pub(crate) fn pick_next_build_job(world: &mut GameWorld, worker_idx: usize, search: &mut BuildSearch)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::pick_next_build_job"));
    let worker = &world.citizens[worker_idx];
    let (citizen_id, citizen_pos, owner) = (worker.id, worker.pos, worker.work_player());
    let start = worker.cell_pos();
    let now = world.sim_time;
    //一次派工内复用货源查询。下一位工人再根据刚刚产生的预约重新核算。
    let mut pickups = Pickups::new(owner);
    search.rank_sites(world, worker);
    for slot in 0..search.nearby.len() {
        let s_idx = search.nearby[slot].0;
        let phase = world.buildings[s_idx].phase;
        let site_id = world.buildings[s_idx].id;

        match phase {
            ConstructionPhase::Clearing => {
                let mut held = std::collections::HashSet::new();
                if let Some(job) = clearance::pick(world, s_idx, citizen_id, start, &mut held) { return Some(job); }
                let site = &world.buildings[s_idx];
                if let Some((idx, target, goals)) = ground::pick_cut(world, site, start, citizen_pos, &held) {
                    world.buildings[s_idx].unreachable_cells.clear();
                    world.buildings[s_idx].missing_reason = None;
                    world.buildings[s_idx].excavation[idx].reserved_by = Some(citizen_id);
                    return Some((BuildWorkKind::DigFoundation { site_id, idx }, target, goals));
                }
                //全城都到不了的开挖面才需临时通道，等待搬货和采集时不重复搭架。
                if site.clear_nodes.is_empty() && !site.unreachable_cells.is_empty() {
                    let blocked: std::collections::HashSet<_> = site.unreachable_cells.iter().copied().collect();
                    let mut targets: Vec<_> = site.excavation.iter().enumerate().filter_map(|(i, c)|
                        (!c.done && c.reserved_by.is_none() && blocked.contains(&c.cell) && !held.contains(&c.cell)
                            && crate::mining::can_dig(&world.terrain, c.cell)).then_some(i)).collect();
                    if let Some(job) = access::pick(world, s_idx, citizen_id, start, &mut targets, access::Target::Foundation) {
                        return Some(job);
                    }
                }
            }
            ConstructionPhase::Building => {
                let key = (site_id, world.topology.region_of(start), None);
                if search.waiting.contains(&key) { continue; }
                world.buildings[s_idx].prepare_plan(&world.terrain, &world.resources);
                //缺少某种材料时继续查找同一工地其他可施工结构。
                let mut available = vec![None; world.resources.building_materials().len()];
                let mut check = monitor::AccessCheck::new(&mut search.workers, owner, false);
                let front = search.fronts.entry(site_id).or_insert_with(|| plan::WorkFront::collect(world, s_idx));
                let picked = pick_buildable_voxel(world, s_idx, citizen_pos, front,
                    &mut available, &mut check, Some(&mut pickups));
                if let Some((v_idx, goals)) = picked {
                    return Some(reserve_voxel(world, s_idx, v_idx, citizen_id, goals));
                }
                if let Some(job) = access::pick(world, s_idx, citizen_id, start, &mut check.blocked, access::Target::Voxel) {
                    return Some(job);
                }
                //只在等建材时回收闲置支架。有人在接梯或还有受阻工作面时保留高层通道。
                let building_access = world.buildings[s_idx].building_access();
                if !building_access && check.blocked.is_empty() && available.contains(&Some(Access::Empty))
                    && let Some(job) = support_work::reduce(world, s_idx, citizen_id, start) { return Some(job); }
                search.waiting.insert(key);
                let site_ro = &world.buildings[s_idx];
                if building_access { continue; }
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
                    world.resources.building_materials().enumerate()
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
            if let Some(c) = world.building_mut(site_id).and_then(|s| s.excavation.get_mut(idx))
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
            if let Some(site) = world.building_mut(site_id)
                && let Some(l) = site.ladders.get_mut(idx)
                && l.reserved_by == Some(citizen_id)
            {
                l.reserved_by = None;
                if backoff { l.skip_until = skip_to; }
            }
        }
        BuildWorkKind::BuildScaffold { site_id, idx }
        | BuildWorkKind::TeardownScaffold { site_id, idx } => {
            if let Some(site) = world.building_mut(site_id)
                && let Some(s) = site.scaffolds.get_mut(idx)
                && s.reserved_by == Some(citizen_id)
            {
                s.reserved_by = None;
                if backoff { s.skip_until = skip_to; }
            }
        }
        BuildWorkKind::BuildVoxel { site_id, idx } => {
            if let Some(site) = world.building_mut(site_id)
                && let Some(v) = site.voxels.get_mut(idx)
                && v.reserved_by == Some(citizen_id)
            {
                v.reserved_by = None;
                if backoff { v.skip_until = skip_to; }
            }
        }
        BuildWorkKind::PlaceSiteFixture { site_id, idx } => {
            if let Some(site) = world.building_mut(site_id)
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
                 pickups: &mut Pickups, can_build: bool, check: &mut monitor::AccessCheck<'_>)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let site = &world.buildings[site_idx];
    let mut best = None;
    let mut best_dist = i32::MAX;
    let mut missing = None;
    let mut unsupported = Vec::new();
    for (idx,f) in site.fixtures.iter().enumerate() {
        if f.placed || f.reserved_by.is_some() || f.skip_until > world.sim_time { continue; }
        //主体施工期间先装不挡路的门窗和挂件，实心家具等楼板和屋顶完工后再进场。
        if building && (!site.plan.fixture_ready(idx) || world.resources.find(&f.uri)
            .and_then(|id| world.resources.get(id).meta.furniture.as_ref())
            .is_some_and(|s| s.blocks_walk && !s.is_portal)) { continue; }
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
            match check.stocked(world, start, pickups, need) {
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
        check.filter(world, start, idx, &mut goals, need.map(|n| (&mut *pickups, n)));
        if goals.is_empty() { continue; }
        best_dist = dist;
        best = Some((idx, goals));
    }
    if let Some((idx, mut goals)) = best {
        //先确认取货和工位连通，再避开邻近床柜的占地，免得两名安装工互相挡住。
        stations::prefer_clear(site, &mut goals);
        monitor::set_issue(world, site_idx, Vec::new(), None);
        let s = &mut world.buildings[site_idx];
        s.fixtures[idx].reserved_by = Some(who);
        return Some((BuildWorkKind::PlaceSiteFixture { site_id: s.id, idx }, s.fixtures[idx].cell.as_vec3()+Vec3::splat(0.5),goals));
    }
    if !building && can_build && let Some(job) = access::pick(world, site_idx, who, start, &mut check.blocked, access::Target::Fixture) {
        return Some(job);
    }
    if !building {
        let blocked = check.unreachable();
        let (cells, reason) = if !unsupported.is_empty() {
            (unsupported, Some("配件缺少支撑，请补齐底面或背后的墙面".into()))
        } else if let Some((cell, reason)) = check.pickup_issue(world) {
            (vec![cell], Some(reason))
        } else if let Some(&first) = blocked.first() {
            let site = &world.buildings[site_idx];
            if site.building_access() {
                //前一名工人已接下通道任务，其他人本轮找不到工位不代表断路。
                (Vec::new(), None)
            } else {
                let f = &site.fixtures[first];
                let name = world.resources.find(&f.uri).map_or(f.uri.as_str(), |id| world.resources.get(id).display_name.as_str());
                let cells = blocked.iter().map(|&i| site.fixtures[i].cell).collect();
                (cells, Some(format!("「{name}」没有可达的安装位置")))
            }
        } else {
            (Vec::new(), missing)
        };
        monitor::set_issue(world, site_idx, cells, reason);
    }
    None
}


//取料前按工序分散人手，带料工人就近续砌，先用已有通道再考虑搭架。
fn pick_buildable_voxel(
    world: &mut GameWorld, index: usize, feet: Vec3, work: &mut plan::WorkFront,
    available: &mut [Option<Access>], check: &mut monitor::AccessCheck<'_>, mut pickups: Option<&mut Pickups>,
) -> Option<(usize, Vec<IVec3>)> {
    let site = &world.buildings[index];
    let start = feet.floor().as_ivec3().with_y(feet.y.round() as i32);
    let mut candidates = Vec::new();
    for (idx, front) in work.candidates(site) {
        let v = &site.voxels[idx];
        let mat = v.mat.slot();
        //复用余料时全部材质已按手持物填好，只有空手的工人需要查库存。
        let stock = available[mat].get_or_insert_with(|| match pickups.as_deref_mut() {
            Some(sources) if !site.free_build => check.stocked(world, start, sources, Need::Material(v.mat)),
            _ => Access::Ready,
        });
        if *stock != Access::Ready { continue; }
        let distance = (v.world_cell - start).length_squared();
        //隔墙目标虽然直线距离短，仍可能要下梯再绕行。带料时优先选脚下确实能砌的格子。
        let near = pickups.is_none() && within_build_reach(start, v.world_cell)
            && stations::contact(world, index, BuildWorkKind::BuildVoxel { site_id: site.id, idx }, start).is_some();
        let priority = if pickups.is_none() { distance } else { v.world_cell.y };
        candidates.push((!near, front, priority, !site.plan.is_core(idx), distance, idx));
    }
    let first = candidates.len().min(24);
    if candidates.len() > first { candidates.select_nth_unstable(first); }
    let (front, rest) = candidates.split_at_mut(first);
    for group in [front, rest] {
        group.sort_unstable();
        for &(_, _, _, _, _, idx) in group.iter() {
            let target = world.buildings[index].voxels[idx].world_cell;
            let mut goals = world.buildings[index].plan.voxel_stands(&world.terrain, idx, target);
            let site = &world.buildings[index];
            site.plan.retreat.avoid_inside(target, &mut goals);
            let supply = pickups.as_deref_mut().filter(|_| !site.free_build)
                .map(|sources| (sources, Need::Material(site.voxels[idx].mat)));
            check.filter(world, start, idx, &mut goals, supply);
            if goals.is_empty() { continue; }
            //暂时有人占用时等待工位，不将其误报成断路或搭建多余的脚手架。
            if work.claim(world, site, idx, start, &mut goals) {
                return Some((idx, goals));
            }
        }
    }
    None
}

//工人从相邻楼板、脚手架或梯子施工，举锤范围按脚部所在格计算。
fn within_build_reach(stand: IVec3, target: IVec3) -> bool {
    let d = target - stand;
    (-1..=3).contains(&d.y) && d.x * d.x + d.z * d.z <= 4
}

//横向两格、向下一格至向上三格，按相对位置定位锤路。
fn hammer_index(d: IVec3) -> usize {
    ((d.y + 1) * 25 + (d.z + 2) * 5 + d.x + 2) as usize
}

//把手到目标中心的射线只算一次。每次挥锤仍要核对中间格的实时地形和墙体。
pub(crate) fn hammer_path(terrain: &VoxelWorld, stand: IVec3, target: IVec3) -> bool {
    use std::sync::LazyLock;
    static PATHS: LazyLock<[Vec<IVec3>; 125]> = LazyLock::new(|| {
        let mut paths = std::array::from_fn(|_| Vec::new());
        let hand = Vec3::new(0.5, 1.25, 0.5);
        for end in hammer_stands(IVec3::ZERO).map(|p| -p) {
            let offsets = &mut paths[hammer_index(end)];
            let delta = end.as_vec3() + Vec3::splat(0.5) - hand;
            VoxelWorld::trace_cells(hand, delta.normalize_or_zero(), delta.length(), |cell| {
                if cell == end { return true; }
                offsets.push(cell);
                false
            });
        }
        paths
    });
    if !within_build_reach(stand, target) { return false; }
    PATHS[hammer_index(target - stand)].iter().all(|&offset| {
        let p = stand + offset;
        terrain.get(p.x, p.y, p.z).is_air()
            && terrain.nav_flags(p.x, p.y, p.z) & crate::voxel_world::NAV_BUILT_SOLID == 0
    })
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

//半径两格的圆盘只有十三个位置，现有工位和计划搭设的站板共用相同范围。
fn hammer_stands(target: IVec3) -> impl Iterator<Item = IVec3> {
    const ROW: [(i32, i32); 13] = [
        (0, 0), (1, 0), (-1, 0), (0, 1), (0, -1),
        (1, 1), (-1, 1), (1, -1), (-1, -1),
        (2, 0), (-2, 0), (0, 2), (0, -2),
    ];
    [0, -1, 1, -2, -3].into_iter().flat_map(move |dy|
        ROW.into_iter().map(move |(x, z)| target + IVec3::new(x, dy, z)))
}

//先枚举能站立并且锤路畅通的工作面，断开的楼层也能据此找到接梯位置。
fn work_stations(terrain: &VoxelWorld, target: IVec3) -> impl Iterator<Item = IVec3> + '_ {
    hammer_stands(target).filter(move |&p| terrain.is_walkable(p.x, p.y, p.z) && hammer_path(terrain, p, target))
}

//直接派工只允许选中与当前工人连通的工位。
fn site_reach_cells(world: &GameWorld, start: IVec3, target: IVec3) -> Vec<IVec3> {
    let home = world.topology.region_of(start);
    if home == 0 { return Vec::new(); }
    hammer_stands(target).filter(|&p| world.topology.region_of(p) == home
        && world.terrain.is_walkable(p.x, p.y, p.z) && hammer_path(&world.terrain, p, target)).collect()
}
