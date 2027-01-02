use super::{Action, AnimalWork, FeedPile, PastureZone};
use super::feed_areas::FeedAreas;
use crate::scheduler::interrupt_citizen_task;
use crate::work_supplies::{Source, take_unit};
use crate::{AnimState, CitizenTask, GameWorld, ResourceId, SimEvent};
use glam::{IVec3, Vec3};

impl GameWorld {
    //普通散货只在本城、同层且适合该畜种的牧场内投喂，仓储和预约物品另有去向。
    pub(crate) fn feed_zone(&self, item: &crate::resources::DroppedItem) -> Option<usize> {
        if item.reserved_by.is_some() || item.loot_requested_by.is_some() || item.clear_requested_by.is_some()
            || !self.intact_unit(item) { return None; }
        let owner = self.drop_owner(item)?;
        self.pasture_zones.iter().position(|p| p.owner == owner && p.contains(item.cell)
            && p.definition(&self.resources).is_some_and(|def| def.feeds.contains_key(&item.kind)))
    }

    //每个缺料的连通区域只拆一袋。先记下标再倒序取货，避免一袋被牧人和牲畜同时消耗。
    pub(super) fn open_pasture_feed(&mut self) {
        let mut areas = std::collections::HashMap::new();
        let mut ready = Vec::new();
        for i in self.loose_feed() {
            let item = &self.dropped_items[i];
            let Some(pi) = self.feed_zone(item) else { continue };
            let p = &self.pasture_zones[pi];
            let Some(map) = areas.entry(pi).or_insert_with(|| p.has_hungry_animals(&self.livestock, &self.resources)
                .then(|| FeedAreas::new(p, &self.terrain))) else { continue };
            if map.needs_bag(p, item.cell, &self.livestock, &self.resources) {
                let pile = FeedPile::open(item.cell, p.definition(&self.resources).unwrap(), item.kind);
                map.reserve(pile);
                ready.push((i, pi, pile));
            }
        }
        for (i, pi, pile) in ready {
            let item = self.remove_ground_item(i);
            let p = &mut self.pasture_zones[pi];
            p.scatter_feed(areas[&pi].as_ref().unwrap(), &mut self.livestock, &self.resources, pile);
            let owner = p.owner;
            self.ledger.mark_dirty();
            self.workshop_item_used(owner, item.kind);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //箱内整袋按品质和其他居民的预约扣除，地面饲料则核对实物编号与领料人。
    fn reserved_feed(&self, i: usize, source: Source, feed: ResourceId) -> bool {
        let c = &self.citizens[i];
        match source {
            Source::Ground(id) => self.dropped_items.by_id(id).is_some_and(|d| d.kind == feed
                && d.reserved_by == Some(c.id) && self.drop_owner(d) == Some(c.owner) && self.intact_unit(d)),
            Source::Container(id, grade) => self.reserved_unit_in_box(c, id, feed, grade),
        }
    }
}

impl PastureZone {
    //两种投喂方式共用实物份数，招呼同区将饿的牲畜，不提前给负热量的牲畜补餐。
    fn scatter_feed(&mut self, areas: &FeedAreas, herd: &mut [super::LivestockAnimal],
                    resources: &sh_assets::defs::ResourceCatalog, pile: FeedPile) {
        self.feed_piles.push(pile);
        let area = areas.area(pile.cell);
        for a in herd.iter_mut().filter(|a| a.pasture_id == self.id && !a.stray && !a.following()) {
            let at = Vec3::from_array(a.pos).floor().as_ivec3();
            if a.calories < resources.animal_work.feed_gather_below && self.contains(at) && areas.area(at) == area
                && let Some(stats) = &a.stage(resources).animal {
                a.calories = a.calories.min(stats.hungry);
                a.idle_timer = 0.0;
            }
        }
    }
}

//领取前可以改换货源，领取后保留原袋，只重新寻找同栏可达的投喂点。
pub(crate) fn reroute_feed(world: &mut GameWorld, i: usize, budget: &mut usize) {
    if *budget == 0 { return; }
    let c = &world.citizens[i];
    match c.task {
        CitizenTask::AnimalWork(AnimalWork { action: Action::Fetch { .. }, .. }) => {
            interrupt_citizen_task(world, i, false);
            super::dispatch::feed(world, i, budget);
        }
        CitizenTask::TendPasture { pasture_id, .. } => {
            let path = world.pasture_zones.iter().find(|p| p.id == pasture_id && p.owner == c.owner
                && p.definition(&world.resources).is_some_and(|d| c.carrying.is_some_and(|k| d.feeds.contains_key(&k))))
                .and_then(|p| feed_route(world, p, c.cell_pos(), budget));
            if let Some(path) = path {
                let c = &mut world.citizens[i];
                c.path = path.into();
                c.task = CitizenTask::TendPasture { pasture_id, remaining: c.fiddle_seconds(&world.resources) };
                c.set_anim(AnimState::CarryIdle, true);
            } else {
                interrupt_citizen_task(world, i, false);
            }
        }
        _ => {}
    }
}

//牧场内部被地形隔开时，把饲料送到最饿且可达的牲畜身边。
fn feed_route(world: &GameWorld, p: &PastureZone, start: IVec3, budget: &mut usize) -> Option<Vec<IVec3>> {
    let areas = FeedAreas::new(p, &world.terrain);
    let target = world.livestock.iter().filter(|a| p.waiting_for_feed(a, &world.resources))
        .filter(|a| {
            let cell = Vec3::from_array(a.pos).floor().as_ivec3();
            world.topology.are_connected(start, cell) && areas.area(cell) != 0 && !areas.supplied(cell)
        })
        .min_by(|a, b| a.calories.total_cmp(&b.calories).then(a.id.cmp(&b.id)))?;
    let cell = Vec3::from_array(target.pos).floor().as_ivec3();
    //牲畜会在牧人取货时移动。只要能在同一片围栏内取食，整片区域都可以交接。
    let area = areas.area(cell);
    if p.contains(start) && areas.area(start) == area { return Some(Vec::new()); }
    let goals: Vec<_> = (p.min_xz[1]..=p.max_xz[1]).flat_map(|z| (p.min_xz[0]..=p.max_xz[0])
        .map(move |x| IVec3::new(x, cell.y, z))).filter(|&g| areas.area(g) == area)
        .map(|g| p.feed_surface(&world.terrain, g)).collect();
    *budget -= 1;
    //货源可能在屋内或楼层间，返程沿连通分块寻路。
    world.site_path(p.owner, start, &goals)
}

//先面向货源播放拾取动作，确认牧场需求、预约货源和返程路线都有效后再领料。
pub(super) fn collect_feed(world: &mut GameWorld, i: usize, source: Source, feed: ResourceId, p: &PastureZone, budget: &mut usize) {
    let (who, owner, start) = {
        let c = &world.citizens[i];
        (c.id, c.owner, c.cell_pos())
    };
    let picking = world.citizens[i].anim_state == AnimState::CarryPickup;
    if picking && (world.citizens[i].anim_time < world.resources.animal_work.pickup_seconds || *budget == 0) {
        return;
    }
    if !p.definition(&world.resources).is_some_and(|d| d.feeds.contains_key(&feed))
        || !p.has_hungry_animals(&world.livestock, &world.resources)
    {
        interrupt_citizen_task(world, i, false);
        return;
    }
    let Some(pos) = source.contact(world, owner, start) else {
        interrupt_citizen_task(world, i, false);
        return;
    };
    if !world.reserved_feed(i, source, feed) {
        interrupt_citizen_task(world, i, false);
        return;
    }
    if !picking {
        crate::work_supplies::face(&mut world.citizens[i], pos);
        world.citizens[i].set_anim(AnimState::CarryPickup, true);
        return;
    }
    let Some(path) = feed_route(world, p, start, budget) else {
        world.cooldowns.mark_failed(super::dispatch::feed_route_key(p.id), world.tick_count);
        interrupt_citizen_task(world, i, false);
        return;
    };
    if let Some(item) = take_unit(world, source, feed, who) {
        crate::hauling::hold(&mut world.citizens[i], item);
        let c = &mut world.citizens[i];
        c.path = path.into();
        c.set_anim(AnimState::CarryIdle, true);
        c.task = CitizenTask::TendPasture {
            pasture_id: p.id,
            remaining: c.fiddle_seconds(&world.resources),
        };
        world.events.push(SimEvent::ItemPickedUp { pos: c.pos });
    } else {
        interrupt_citizen_task(world, i, false);
    }
}

//散料只能放在指定牧场内，接近饥饿的动物也会立即围拢进食。
pub(crate) fn tend(world: &mut GameWorld, i: usize, dt: f32, budget: &mut usize) {
    let c = &mut world.citizens[i];
    let CitizenTask::TendPasture { pasture_id, remaining } = c.task else { return };
    let cell = c.cell_pos();
    let Some(p) = world.pasture_zones.iter_mut().find(|p| p.id == pasture_id && p.owner == c.owner
        && p.contains(cell))
        else { interrupt_citizen_task(world, i, false); return };
    let Some(def) = p.definition(&world.resources) else { interrupt_citizen_task(world, i, false); return };
    let Some(kind) = c.carrying.filter(|&kind| def.feeds.contains_key(&kind) && !c.carrying_food.expired(world.tick_count))
        else { interrupt_citizen_task(world, i, false); return };
    c.set_anim(AnimState::Fiddle, remaining == c.fiddle_seconds(&world.resources));
    if remaining > dt {
        c.task = CitizenTask::TendPasture { pasture_id, remaining: remaining - dt };
        return;
    }
    //临时封路可能使牧羊人仍能绕行栏外，但饥饿的牲畜到不了原落点。
    let areas = FeedAreas::new(p, &world.terrain);
    let area = areas.area(cell);
    if !areas.needs_bag(p, cell, &world.livestock, &world.resources) {
        reroute_feed(world, i, budget);
        return;
    }
    p.scatter_feed(&areas, &mut world.livestock, &world.resources, FeedPile::open(cell, def, kind));
    c.take_hand_cargo();
    world.ledger.mark_dirty();
    c.task = CitizenTask::Idle;
    c.set_anim(AnimState::Idle, true);
    world.events.push(SimEvent::ItemDelivered { pos: c.pos, kind, animated: false });
    let owner = c.owner;
    //一次送一袋，其他隔开的区域还在等料时立即通知下一位牧羊人。
    if world.livestock.iter().any(|a| {
        if !p.waiting_for_feed(a, &world.resources) { return false; }
        let at = Vec3::from_array(a.pos).floor().as_ivec3();
        areas.area(at) != area && !areas.supplied(at)
    }) {
        world.request_job(owner, crate::JobId::Shepherd);
    }
    world.workshop_item_used(owner, kind);
    world.award_job_action(i, "feed_pasture");
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}
