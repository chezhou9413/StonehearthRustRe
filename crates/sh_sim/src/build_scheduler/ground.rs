use sh_assets::i18n as lang;
use std::{cmp::Reverse, collections::{BinaryHeap, HashSet}};
use glam::{IVec3, Vec3};
use crate::nav::FailureCooldowns;
use crate::{BuildWorkKind, CitizenTask, ConstructionPhase, ConstructionSite, GameWorld, VoxelMaterial};

impl GameWorld {
    //地基随建筑保留原地貌，拆除时原位回填。
    pub(crate) fn clear_building_cell(&mut self, index: usize, cell: IVec3) -> bool {
        let mat = self.terrain.get(cell.x, cell.y, cell.z);
        if mat.is_air() || mat == VoxelMaterial::Bedrock || !self.set_terrain_voxel(cell, VoxelMaterial::Air) {
            return false;
        }
        if mat.is_solid() { self.buildings[index].original_ground.push((cell, mat as u8)); }
        true
    }

    //仅第一次挖开天然地层时结算产物，回填和人工铺设的地块已有地形差分。
    pub(super) fn excavate_building_cell(&mut self, index: usize, cell: IVec3, worker: usize) -> bool {
        let mat = self.terrain.get(cell.x, cell.y, cell.z);
        let natural = mat.is_solid() && !self.voxel_diffs.contains_key(&cell);
        if !self.clear_building_cell(index, cell) { return false; }
        if natural { self.drop_excavation_yield(cell, worker, mat); }
        true
    }

    //最后一层拆完再回填，保留后来修建的实体、梯子和已划定的货位。
    pub(super) fn restore_building_ground(&mut self, index: usize) {
        let ground = std::mem::take(&mut self.buildings[index].original_ground);
        let mut filled = HashSet::with_capacity(ground.len());
        for (p, mat) in ground {
            if !self.terrain.is_blocked(p.x, p.y, p.z) && !self.terrain.is_ladder(p.x, p.y, p.z)
                && !self.stockpile_lookup.contains_key(&p) && self.set_terrain_voxel(p, VoxelMaterial::from_u8(mat)) {
                filled.insert(p);
            }
        }
        if filled.is_empty() { return; }
        //取消挖到一半的工地时，坑内的工人、动物和拆出的物品随原地面抬升。
        let surface = |mut p: IVec3| {
            if !filled.contains(&p) { return None; }
            while filled.contains(&p) { p.y += 1; }
            Some(p.y)
        };
        for c in &mut self.citizens {
            if let Some(y) = surface(c.cell_pos()) {
                c.pos.y = y as f32;
                c.path.clear();
            }
        }
        for (pos, path) in self.wild_critters.iter_mut().map(|a| (&mut a.pos, &mut a.path))
            .chain(self.livestock.iter_mut().map(|a| (&mut a.pos, &mut a.path))) {
            if let Some(y) = surface(crate::world_gameplay::standing_cell(Vec3::from_array(*pos))) {
                pos[1] = y as f32;
                path.clear();
            }
        }
        for d in &mut self.dropped_items {
            if let Some(y) = surface(d.cell) {
                d.cell.y = y;
                d.pos.y = y as f32;
                d.haul_retry_at = 0.0;
                self.spatial.layout.items += 1;
            }
        }
    }
}

//清障表已按高度降序排列。预约、等待搬货或暂时不可达的格子仍属于当前开挖层。
fn top_layer(site: &ConstructionSite) -> impl Iterator<Item = (usize, &crate::mining::MiningCell)> {
    let mut pending = site.excavation.iter().enumerate().filter(|(_, cut)| !cut.done).peekable();
    let height = pending.peek().map(|(_, cut)| cut.cell.y);
    pending.take_while(move |(_, cut)| Some(cut.cell.y) == height)
}

//从高处向下剥离地基，同层就近开挖，避免先掏空工人的上层落脚点。
pub(super) fn pick_cut(world: &GameWorld, site: &ConstructionSite, start: IVec3, pos: Vec3,
    held: &HashSet<IVec3>) -> Option<(usize, Vec3, Vec<IVec3>)> {
    let region = world.topology.region_of(start);
    if region == 0 || !site.clear_nodes.is_empty() { return None; }
    let center = |cell: IVec3| cell.as_vec3() + Vec3::splat(0.5);
    let candidates: Vec<_> = top_layer(site).filter_map(|(idx, cut)| {
        if cut.reserved_by.is_some() || held.contains(&cut.cell) { return None; }
        //距离平方非负，浮点位序与距离同序。等距时沿用地基列表的先后顺序。
        let distance = pos.distance_squared(center(cut.cell));
        Some(Reverse((distance.to_bits(), idx)))
    }).collect();
    let mut nearest = BinaryHeap::from(candidates);
    while let Some(Reverse((_, idx))) = nearest.pop() {
        let cell = site.excavation[idx].cell;
        if world.cooldowns.is_cooling(FailureCooldowns::pack_cell(5, cell), world.tick_count) { continue; }
        let mut goals = world.mining_stand_goals(cell);
        goals.retain(|&p| world.topology.region_of(p) == region);
        if !goals.is_empty() { return Some((idx, center(cell), goals)); }
    }
    None
}

//路基按开工时的顺序查找，同层只挖工位四周未被占用的道路格。
fn next_road_cut(world: &GameWorld, site: &ConstructionSite, cell: IVec3, start: IVec3, budget: &mut usize)
    -> Option<(usize, IVec3, Vec<IVec3>)> {
    let held: HashSet<_> = world.clearance_items(site).map(|d| d.cell - IVec3::Y).collect();
    let find = |p: IVec3| site.excavation.binary_search_by_key(&(-p.y, p.z, p.x),
        |cut| (-cut.cell.y, cut.cell.z, cut.cell.x)).ok();
    let reachable = |stand: IVec3| {
        if find(stand - IVec3::Y).is_some_and(|i| site.excavation[i].reserved_by.is_some()) { return None; }
        crate::mining::MINE_SIDES.into_iter().find_map(|side| {
            let p = stand.with_y(cell.y) + side;
            if !site.plan.road_at(&site.voxels, p) { return None; }
            let idx = find(p)?;
            let cut = &site.excavation[idx];
            (!cut.done && cut.reserved_by.is_none() && !held.contains(&p)
                && !world.cooldowns.is_cooling(FailureCooldowns::pack_cell(5, p), world.tick_count)
                && world.can_mine_from(p, stand)
                && !world.citizens.iter().any(|c| c.cell_pos() == p + IVec3::Y)).then_some(idx)
        })
    };
    if let Some(idx) = reachable(start) { return Some((idx, start, Vec::new())); }
    let range = i32::from(world.resources.construction_rules().mine_continue_distance);
    if *budget == 0 || range == 0 { return None; }
    *budget -= 1;
    let path = crate::pathfinder::nearby_path(&world.terrain, start,
        |_, p| (p - start).length_squared() <= range * range,
        |p| p != start && reachable(p).is_some())?;
    if path.len() > range as usize { return None; }
    let stand = *path.last()?;
    Some((reachable(stand)?, stand, path))
}

//修路时直接预约下一格，避免逐格回城等派工。
pub(super) fn finish_cut(world: &mut GameWorld, site_id: u32, idx: usize, worker: usize, budget: &mut usize) -> bool {
    let Some(index) = world.building_index(site_id) else { return false; };
    let cut = &mut world.buildings[index].excavation[idx];
    let cell = cut.cell;
    cut.done = true;
    cut.reserved_by = None;
    if !world.excavate_building_cell(index, cell, worker) { return false; }
    world.record_excavation(cell, worker);

    let site = &world.buildings[index];
    let c = &world.citizens[worker];
    if !site.plan.road_at(&site.voxels, cell) || !site.clear_nodes.is_empty() || !c.backpack.is_empty()
        || world.town(c.owner).town_alert || world.current_order(c).0 != crate::PartyOrder::None
        || !crate::ai::JobCapabilities::for_citizen(world, c).build { return false; }
    let Some((next, stand, path)) = next_road_cut(world, site, cell, c.cell_pos(), budget) else { return false; };
    let cut = &mut world.buildings[index].excavation[next];
    cut.reserved_by = Some(c.id);
    let c = &mut world.citizens[worker];
    if !path.is_empty() {
        c.path = path.into();
        c.held_tool = None;
    }
    c.task = CitizenTask::BuildWork {
        stand, kind: BuildWorkKind::DigFoundation { site_id, idx: next },
        target_pos: cut.cell.as_vec3() + Vec3::splat(0.5),
        remaining: world.resources.construction_rules().mine_duration,
        swing_timer: 0.0,
    };
    true
}

//施工依赖被玩家撤销时保留草图，等玩家选择恢复，避免悄悄重发被取消的采集指令。
pub(super) fn advance(world: &mut GameWorld, index: usize) {
    let site = &mut world.buildings[index];
    let paused = site.phase == ConstructionPhase::Paused;
    let previous = site.clear_nodes.len();
    let mut cancelled = Vec::new();
    site.clear_nodes.retain(|&id| {
        let Some(i) = world.harvest_index.ids.get(id) else { return false };
        let node = &world.harvest_nodes[i];
        if !node.clear_permanently || node.harvest_owner.is_none() {
            cancelled.push(node.cell);
        }
        true
    });
    let mut changed = previous != site.clear_nodes.len();
    //工人开挖时直接标记完成，地形变化后才复核被采矿等其他作业提前挖走的格子。
    if paused || world.spatial.foundation_revision != Some(world.terrain.nav_revision) {
        for cut in &mut site.excavation {
            let p = cut.cell;
            if !cut.done && !world.terrain.get(p.x, p.y, p.z).is_solid() {
                cut.done = true;
                cut.reserved_by = None;
                changed = true;
            }
        }
    }
    if changed { world.rev_world_state = world.rev_world_state.wrapping_add(1); }
    if paused || !cancelled.is_empty() {
        //停工时只更新已完成的清障和被取消的目标，不自动恢复派工或推进工序。
        if !paused {
            let (owner, id) = (site.owner, site.id);
            world.toggle_building_pause(owner, id);
        }
        let reason = (!cancelled.is_empty()).then(|| lang::tr("sim.build_scheduler.barrier_clearance_instructions_have_cancelled").to_owned());
        super::monitor::set_issue(world, index, cancelled, reason);
        return;
    }
    let site = &world.buildings[index];
    let cleared = site.clear_nodes.is_empty()
        && site.excavation.iter().all(|c| c.done)
        && world.clearance_items(site).next().is_none();
    if cleared {
        let site = &mut world.buildings[index];
        site.plan_steps += u32::from(!site.excavation.is_empty());
        site.excavation.clear();
        site.missing_reason = None;
        site.unreachable_cells.clear();
        site.phase = ConstructionPhase::Building;
        site.plan.request_workers = true;
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
        return;
    }

    //和城镇库存刷新同步，每个工地每模拟秒检查一次，无需每名居民重复查找原因。
    if world.tick_count % 20 != 1 { return; }
    let mut blocked = Vec::new();
    let reason = if !site.clear_nodes.is_empty() {
        world.clearing_problem(site, &mut blocked)
    } else {
        ground_problem(world, site, &mut blocked)
    };
    let site = &mut world.buildings[index];
    if site.missing_reason.as_deref() != reason || site.unreachable_cells != blocked {
        site.missing_reason = reason.map(str::to_owned);
        site.unreachable_cells = blocked;
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }
}

//清货和开挖可以同时推进，货物正下方的地基不能当成可派工目标。
fn ground_problem(world: &GameWorld, site: &ConstructionSite, blocked: &mut Vec<IVec3>) -> Option<&'static str> {
    if site.excavation.iter().any(|c| !c.done && c.reserved_by.is_some()) { return None; }
    let mut held = HashSet::new();
    let mut free = HashSet::new();
    let feet: Vec<_> = world.builder_starts(site.owner).collect();
    for item in world.clearance_items(site) {
        held.insert(item.cell - IVec3::Y);
        if item.reserved_by.is_some() || !free.insert(item.cell) { continue; }
        let goals = crate::scheduler::adjacent_or_self_cells(&world.terrain, item.cell);
        if feet.iter().any(|&p| world.topology.any_connected(p, &goals)) {
            blocked.clear();
            return None;
        }
        if !feet.is_empty() { blocked.push(item.cell); }
    }
    if !free.is_empty() && feet.is_empty() {
        return Some(if world.town(site.owner).town_alert { lang::tr("sim.build_scheduler.town_alert_we_ll_clear") }
            else { lang::tr("sim.build_scheduler.one_s_clearing_block_please") });
    }
    let mut cuts = top_layer(site).map(|(_, c)| c).filter(|c| !held.contains(&c.cell)).peekable();
    if cuts.peek().is_none() && free.is_empty() {
        return Some(lang::tr("sim.build_scheduler.blocked_bulk_booked_removal_porters"));
    }
    if feet.is_empty() && world.town(site.owner).town_alert { return Some(lang::tr("sim.build_scheduler.town_alert_keep_digging_when")); }
    if feet.is_empty() { return Some(lang::tr("sim.build_scheduler.nobody_digs_foundations_please_start")); }
    for cut in cuts {
        if !crate::mining::can_dig(&world.terrain, cut.cell) {
            blocked.clear();
            blocked.push(cut.cell);
            return Some(lang::tr("sim.build_scheduler.base_s_hit_rock_please"));
        }
        let goals = world.mining_stand_goals(cut.cell);
        if feet.iter().any(|&p| world.topology.any_connected(p, &goals)) {
            blocked.clear();
            return None;
        }
        if free.is_empty() { blocked.push(cut.cell); }
    }
    Some(if free.is_empty() { lang::tr("sim.build_scheduler.t_dig_foundations_please_put") }
        else { lang::tr("sim.build_scheduler.t_get_block_put_foot") })
}
