use super::herd::topology_can_reach_any;
use super::*;
use crate::calendar::SIM_SECONDS_PER_HOUR as HOUR;
use crate::nav::FailureCooldowns;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::{adjacent_or_self_cells, adjacent_preferred_cells};
use crate::work_supplies::route_to_source;

const MAX_DISPATCH_ATTEMPTS: usize = 4;

//同一只动物可能被多座牧场选中，寻路失败后按动物编号暂缓再次派工。
fn stock_route(id: u32) -> u64 {
    FailureCooldowns::pack_id(13, id)
}

//返栏寻路失败后按牧场编号暂缓重复领料。
pub(super) fn feed_route_key(id: u32) -> u64 {
    FailureCooldowns::pack_id(19, id)
}

//返程失联和在外寻路失败使用同一冷却，先照看其余可达动物。
pub(super) fn defer_stock(world: &mut GameWorld, id: u32) {
    world.cooldowns.mark_failed(stock_route(id), world.tick_count);
}

//记录每位牧羊人上次找到动物的时间与下次允许出城的时间。
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Search {
    last_found: Option<f32>,
    ready_at: Option<f32>,
}

//派工前先筛选连通且可回栏的目标，按距离优先寻路后再冻结动物。
fn visit_stock(world: &mut GameWorld, i: usize, budget: &mut usize,
               job: fn(&LivestockAnimal, &sh_assets::defs::ResourceCatalog) -> Option<Action>) -> bool {
    if *budget == 0 { return false; }
    let (owner, start, c_pos) = {
        let c = &world.citizens[i];
        (c.owner, c.cell_pos(), c.pos)
    };
    let mut candidates = Vec::new();
    for (li, a) in world.livestock.iter_mut().enumerate() {
        if a.activity != HerdAction::Roam || a.is_egg(&world.resources) || a.hp == 0 { continue; }
        let Some(action) = job(a, &world.resources) else { continue };
        if world.cooldowns.is_cooling(stock_route(a.id), world.tick_count) { continue; }
        let Some(p) = world.pasture_zones.iter().find(|p| p.id == a.pasture_id
            && p.owner == owner && p.animal_kind == Some(a.kind)) else { continue };
        let target = Vec3::from_array(a.pos).floor().as_ivec3();
        if matches!(action, Action::Approach(_)) {
            if p.contains(target) {
                a.stray = false;
                continue;
            }
            if p.reachable_destination_for(&world.terrain, &world.topology, start, Some(target)).is_none() {
                continue;
            }
        }
        let goals = adjacent_preferred_cells(&world.terrain, target);
        if goals.is_empty() || !topology_can_reach_any(&world.terrain, &world.topology, start, &goals) {
            continue;
        }
        let dist = (start - target).length_squared();
        candidates.push((dist, li, a.pasture_id, action, goals));
    }
    candidates.sort_unstable_by_key(|&(dist, li, ..)| (dist, world.livestock[li].id));
    for (_, li, pasture, action, goals) in candidates.into_iter().take(MAX_DISPATCH_ATTEMPTS.min(*budget)) {
        *budget -= 1;
        let Some(mut path) = find_path_to_any(&world.terrain, start, &goals) else {
            world.cooldowns.mark_failed(stock_route(world.livestock[li].id), world.tick_count);
            continue;
        };
        let a = &mut world.livestock[li];
        let pos = a.pos;
        if matches!(action, Action::Approach(_)) {
            stop_near(&mut path, c_pos, pos, world.resources.herding.whistle_distance);
        }
        a.stop_for(HerdAction::Waiting);
        let worker = &mut world.citizens[i];
        worker.path = path.into();
        worker.task = CitizenTask::AnimalWork(AnimalWork { pasture, action });
        return true;
    }
    false
}

//先照料热量最低的畜群，再按距离和牧场编号安排送料。
pub(super) fn feed(world: &mut GameWorld, i: usize, budget: &mut usize) -> bool {
    if *budget == 0 || world.pasture_zones.is_empty() { return false; }
    let c = &world.citizens[i];
    let (owner, start) = (c.owner, c.cell_pos());
    let mut candidates: Vec<(f32, i32, u32, usize)> = Vec::new();
    let mut areas = std::collections::HashMap::new();
    for a in world.livestock.iter().filter(|a| a.hungry(&world.resources)) {
        let Some(index) = world.pasture_zones.iter().position(|p| p.id == a.pasture_id && p.owner == owner
            && p.waiting_for_feed(a, &world.resources)) else { continue };
        let cell = Vec3::from_array(a.pos).floor().as_ivec3();
        if !world.topology.are_connected(start, cell) { continue; }
        let p = &world.pasture_zones[index];
        if !p.feed_piles.is_empty() && areas.entry(index)
            .or_insert_with(|| super::feed_areas::FeedAreas::new(p, &world.terrain)).supplied(cell) { continue; }
        if let Some(existing) = candidates.iter_mut().find(|entry| entry.2 == p.id) {
            existing.0 = existing.0.min(a.calories);
        } else {
            candidates.push((a.calories, (start - p.center).length_squared(), p.id, index));
        }
    }
    candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| (a.1, a.2).cmp(&(b.1, b.2))));
    //每栏同一时间只派一人送一袋，同类饲料没有可达货源时本轮不再寻路。
    let mut missing = Vec::new();
    let resources = world.resources.clone();
    for (_, _, _, index) in candidates {
        let p = &world.pasture_zones[index];
        if world.cooldowns.is_cooling(feed_route_key(p.id), world.tick_count)
            || world.citizens.iter().any(|c| c.feed_destination() == Some(p.id)) { continue; }
        let Some(def) = p.definition(&resources) else { continue };
        let required = p.animal_kind;
        if missing.contains(&required) { continue; }
        let pasture = p.id;
        if *budget == 0 { return false; }
        *budget -= 1;
        let Some((source, feed, path)) = route_to_source(world, i, |r| def.feeds.contains_key(&r)) else {
            missing.push(required);
            continue;
        };
        let worker = &mut world.citizens[i];
        worker.path = path.into();
        worker.task = CitizenTask::AnimalWork(AnimalWork { pasture, action: Action::Fetch { source, feed } });
        return true;
    }
    false
}

//送料单独参与派工，避免提高饥饿牲畜的优先级时连带提前屠宰。
#[derive(Clone, Copy)]
pub(crate) enum HerdWork {
    Feed,
    Butcher,
    ReturnStrays,
    ShearAndStock,
}

//只检查当次选中的工序，不提前占用牧场和野生动物。
pub(crate) fn dispatch(world: &mut GameWorld, i: usize, kind: HerdWork, budget: &mut usize) -> bool {
    if world.citizens[i].carrying.is_some() || world.citizens[i].carrying_reserve.is_some() { return false; }
    match kind {
        HerdWork::Feed => feed(world, i, budget),
        HerdWork::Butcher => visit_stock(world, i, budget, |a, r| (a.slaughter_marked && !a.malnourished(r)).then_some(Action::Butcher(a.id))),
        HerdWork::ReturnStrays => world.town(world.citizens[i].work_player()).preferences.default_pasture_collect_strays
            && visit_stock(world, i, budget, |a, _| a.stray.then_some(Action::Approach(a.id))),
        HerdWork::ShearAndStock => visit_stock(world, i, budget, |a, r| a.wool_ready(r).then_some(Action::Shear(a.id)))
            || collect_stock(world, i, budget),
    }
}

//只补到最低种群，空余容量留给牧场繁殖。
fn collect_stock(world: &mut GameWorld, i: usize, budget: &mut usize) -> bool {
    if *budget == 0 { return false; }
    let c = &world.citizens[i];
    let (who, owner, start) = (c.id, c.owner, c.cell_pos());
    let mut shortage = None;
    let mut candidates = Vec::new();
    for p in world.pasture_zones.iter().filter(|p| p.owner == owner) {
        let Some(kind) = p.animal_kind else { continue };
        let incoming = incoming_stock(world, p, kind);
        if !p.needs_stock(&world.resources, &world.livestock, incoming) { continue; }
        if p.reachable_destination_for(&world.terrain, &world.topology, start, None).is_none() { continue; }
        shortage.get_or_insert((p.id, kind));
        for (wi, w) in world.wild_critters.iter().enumerate() {
            if !wild_candidate(world, w, owner, kind) { continue; }
            let cell = Vec3::from_array(w.pos).floor().as_ivec3();
            let goals = adjacent_or_self_cells(&world.terrain, cell);
            if goals.is_empty() || !topology_can_reach_any(&world.terrain, &world.topology, start, &goals) { continue; }
            let Some(home) = p.reachable_destination_for(&world.terrain, &world.topology, start, Some(cell)) else { continue };
            let d = (start - cell).length_squared();
            candidates.push((d, wi, (cell - home).length_squared(), p.id, goals));
        }
    }
    //同一只动物只保留返栏距离较短的牧场，给其他候选留出寻路预算。
    candidates.sort_unstable_by_key(|&(d, wi, back, pasture, _)| (d, world.wild_critters[wi].id, back, pasture));
    candidates.dedup_by_key(|entry| entry.1);
    for (_, wi, _, pasture, goals) in candidates.into_iter().take(MAX_DISPATCH_ATTEMPTS.min(*budget)) {
        *budget -= 1;
        if let Some(path) = find_path_to_any(&world.terrain, start, &goals) {
            approach(world, i, wi, pasture, path);
            return true;
        }
        world.cooldowns.mark_failed(stock_route(world.wild_critters[wi].id), world.tick_count);
    }
    if let Some((pasture, kind)) = shortage {
        let now = world.sim_time;
        let search = world.wildlife.searches.entry(who).or_default();
        let ready = *search.ready_at.get_or_insert(now + HOUR / 6.0);
        if now >= ready && *budget > 0 && world.citizens[i].buffs.stench().is_none() {
            *budget -= 1;
            if search_outside(world, i, pasture, kind) { return true; }
        }
    } else if let Some(search) = world.wildlife.searches.get_mut(&who) {
        search.ready_at = None;
    }
    false
}

//正在接近或吹哨的野生动物也占补栏名额。已跟随的成员已在牧场名册内。
pub(super) fn incoming_stock(world: &GameWorld, p: &PastureZone, kind: LivestockKind) -> usize {
    world.citizens.iter().filter(|c| c.owner == p.owner && !c.is_incapacitated()
        && matches!(c.task, CitizenTask::AnimalWork(AnimalWork { pasture, action: Action::Approach(id) | Action::Whistle(id) })
            if pasture == p.id && world.wild_critters.iter().any(|w| w.id == id && w.handler == Some(c.id)
                && can_join_pasture(w, p.owner, kind)))).count()
}

//普通派工和连续吹哨都避开他人预约、城镇专属动物、宠物和猎场已引来的个体。
fn wild_candidate(world: &GameWorld, w: &crate::ecology::WildCritter, owner: u8, kind: LivestockKind) -> bool {
    w.handler.is_none() && can_join_pasture(w, owner, kind)
        && !world.cooldowns.is_cooling(stock_route(w.id), world.tick_count)
}

//同栏近旁的动物可以逐只吹哨后一起返程，先找回走失牲畜，再按剩余名额补栏。
pub(super) fn call_nearby(world: &mut GameWorld, i: usize, p: &PastureZone) -> bool {
    let Some(kind) = p.animal_kind else { return false };
    let c = &world.citizens[i];
    let (pos, start) = (c.pos, c.cell_pos());
    let nearby = |target: [f32; 3]| {
        let location = Vec3::from_array(target);
        let cell = location.floor().as_ivec3();
        pos.distance_squared(location) <= world.resources.herding.whistle_distance.powi(2)
            && p.reachable_destination_for(&world.terrain, &world.topology, start, Some(cell)).is_some()
    };
    let stray = world.livestock.iter().enumerate().filter(|(_, a)| {
        world.town(p.owner).preferences.default_pasture_collect_strays
            && a.pasture_id == p.id && a.kind == kind && a.hp > 0 && !a.is_egg(&world.resources) && a.stray
            && a.activity == HerdAction::Roam && !a.slaughter_marked
            && !p.contains(Vec3::from_array(a.pos).floor().as_ivec3())
            && !world.cooldowns.is_cooling(stock_route(a.id), world.tick_count) && nearby(a.pos)
    }).min_by_key(|(_, a)| ((start - Vec3::from_array(a.pos).floor().as_ivec3()).length_squared(), a.id));
    if let Some((idx, a)) = stray {
        let id = a.id;
        world.livestock[idx].stop_for(HerdAction::Waiting);
        world.citizens[i].task = CitizenTask::AnimalWork(AnimalWork { pasture: p.id, action: Action::Approach(id) });
        return true;
    }
    if !p.needs_stock(&world.resources, &world.livestock, incoming_stock(world, p, kind)) { return false; }
    let animal = world.wild_critters.iter().enumerate()
        .filter(|(_, w)| nearby(w.pos) && wild_candidate(world, w, p.owner, kind))
        .min_by_key(|(_, w)| ((start - Vec3::from_array(w.pos).floor().as_ivec3()).length_squared(), w.id));
    let Some((wi, _)) = animal else { return false };
    approach(world, i, wi, p.id, Vec::new());
    true
}

//斜向移动或高低差会改变实际距离，取路径上首个进入吹哨范围的落脚点。
fn stop_near(path: &mut Vec<IVec3>, start: Vec3, target: [f32; 3], range: f32) {
    let target = Vec3::from_array(target);
    if start.distance_squared(target) <= range * range {
        path.clear();
    } else if let Some(i) = path.iter().position(|cell|
        (cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).distance_squared(target) <= range * range) {
        path.truncate(i + 1);
    }
}

//沿实际路径靠近，到吹哨范围内再停下。
fn approach(world: &mut GameWorld, i: usize, wi: usize, pasture: u32, mut path: Vec<IVec3>) {
    let w = &mut world.wild_critters[wi];
    let c = &mut world.citizens[i];
    w.handler = Some(c.id);
    w.path.clear();
    w.moving = false;
    stop_near(&mut path, c.pos, w.pos, world.resources.herding.whistle_distance);
    c.path = path.into();
    c.task = CitizenTask::AnimalWork(AnimalWork { pasture, action: Action::Approach(w.id) });
}

//首次必定找到，此后按距上次成功的时间、搜寻专长和同情心计算。空手返回也会走到搜寻地点。
fn search_outside(world: &mut GameWorld, i: usize, pasture: u32, kind: LivestockKind) -> bool {
    let c = &world.citizens[i];
    let (who, start, compassion) = (c.id, c.cell_pos(), c.compassion(world));
    let rate = if world.job_benefits(c).quick_search { world.resources.careers.improved_search_multiplier } else { 1.0 };
    let Some((cell, path)) = crate::traveler::departure::choose(world, start, false) else {
        world.wildlife.searches.get_mut(&who).unwrap().ready_at = Some(world.sim_time + HOUR);
        return false;
    };
    let search = world.wildlife.searches[&who];
    let success = search.last_found.is_none_or(|last| {
        let days = (world.sim_time - last) / (24.0 * HOUR);
        let chance = days * 100.0 * rate + compassion * world.resources.animal_care().search_bonus;
        ((1 + world.next_rand_u32() % 100) as f32) < chance
    });
    let search = world.wildlife.searches.get_mut(&who).unwrap();
    search.ready_at = None;
    if success {
        search.last_found = Some(world.sim_time);
        let species = if kind == LivestockKind::Rabbit { CritterKind::Rabbit } else { CritterKind::Grazing(kind) };
        let visit = crate::ecology::PastureVisit::new(world, world.citizens[i].owner, false);
        let wi = world.spawn_critter(species, cell);
        world.wild_critters[wi].pasture_visit = Some(visit);
        approach(world, i, wi, pasture, path);
    } else {
        let c = &mut world.citizens[i];
        c.path = path.into();
        c.task = CitizenTask::AnimalWork(AnimalWork { pasture, action: Action::Search });
    }
    true
}
