use sh_assets::i18n as lang;
use std::{cmp::Reverse, collections::{BinaryHeap, HashSet}};
use glam::{IVec3, Vec3};
use crate::nav::FailureCooldowns;
use crate::{ConstructionPhase, ConstructionSite, GameWorld};

//从高处向下剥离地基，同层就近开挖，避免先掏空工人的上层落脚点。
pub(super) fn pick_cut(world: &GameWorld, site: &ConstructionSite, start: IVec3, pos: Vec3,
    held: &HashSet<IVec3>) -> Option<(usize, Vec3, Vec<IVec3>)> {
    let region = world.topology.region_of(start);
    if region == 0 || !site.clear_nodes.is_empty() { return None; }
    let mut candidates = Vec::with_capacity(site.excavation.len());
    let center = |cell: IVec3| cell.as_vec3() + Vec3::splat(0.5);
    for (idx, cut) in site.excavation.iter().enumerate() {
        if cut.done || cut.reserved_by.is_some() || held.contains(&cut.cell) { continue; }
        //距离平方非负，浮点位序与距离同序。等距时沿用地基列表的先后顺序。
        let distance = pos.distance_squared(center(cut.cell));
        candidates.push(Reverse((-cut.cell.y, distance.to_bits(), idx)));
    }
    let mut nearest = BinaryHeap::from(candidates);
    while let Some(Reverse((_, _, idx))) = nearest.pop() {
        let cell = site.excavation[idx].cell;
        if world.cooldowns.is_cooling(FailureCooldowns::pack_cell(5, cell), world.tick_count) { continue; }
        let mut goals = world.mining_stand_goals(cell);
        goals.retain(|&p| world.topology.region_of(p) == region);
        if !goals.is_empty() { return Some((idx, center(cell), goals)); }
    }
    None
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
    let mut cuts = site.excavation.iter().filter(|c| !c.done && !held.contains(&c.cell)).peekable();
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
