use sh_assets::i18n as lang;
use glam::{IVec3, Vec3};
use std::collections::HashSet;
use crate::nav::FailureCooldowns;
use crate::scheduler::{adjacent_or_self_cells, interrupt_citizen_task};
use crate::{AnimState, BuildWorkKind, CitizenTask, ConstructionPhase, ConstructionSite, DroppedItem, GameWorld, SimEvent};

impl GameWorld {
    //只清理本城落在施工格上的散货，已预约但尚未取走的实物仍占据工地。
    pub(crate) fn clearance_items<'a>(&'a self, site: &'a ConstructionSite) -> impl Iterator<Item = &'a DroppedItem> {
        self.dropped_items.iter().filter(move |d| d.stored_slot.is_none()
            && self.site_occupies(site, d.cell) && self.drop_owner(d) == Some(site.owner))
    }

    //开工和暂停清障期间共用同一份剩余件数。
    pub fn clearance_count(&self, site: &ConstructionSite) -> usize {
        if site.work_phase() == ConstructionPhase::Clearing {
            self.clearance_items(site).count()
        } else { 0 }
    }

    //状态栏按现场顺序定位散货、清障点和开挖格，引用真实的预约人。
    pub fn site_ground_targets<'a>(&'a self, site: &'a ConstructionSite)
        -> impl Iterator<Item = (IVec3, &'static str, Option<u32>)> + 'a {
        let cargo = self.clearance_items(site).map(|item| (item.cell, lang::tr("sim.build_scheduler.block_way_spread_goods"), item.reserved_by));
        let plants = site.clear_nodes.iter().filter_map(|&id| self.harvest_node(id)).map(|node| {
            let label = if node.clear_permanently && node.harvest_owner.is_some() { lang::tr("sim.build_scheduler.clear_barrier_points") } else { lang::tr("sim.build_scheduler.canceled_detachments") };
            (node.cell, label, node.reserved_by)
        });
        let cuts = site.excavation.iter().filter(|c| !c.done).map(|c| (c.cell, lang::tr("sim.build_scheduler.bases_dig"), c.reserved_by));
        cargo.chain(plants).chain(cuts)
    }
}

//寻找最近的可搬物品，同时记下仍压着货物的地基格，免去派工时再次遍历全城散货。
pub(super) fn pick(world: &mut GameWorld, site_index: usize, who: u32, start: IVec3, held: &mut HashSet<IVec3>)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let site = &world.buildings[site_index];
    let mut best = None;
    let mut nearest = i32::MAX;
    for item in world.clearance_items(site) {
        if !site.excavation.is_empty() { held.insert(item.cell - IVec3::Y); }
        if item.reserved_by.is_some()
            || world.cooldowns.is_cooling(FailureCooldowns::pack_id(2, item.id), world.tick_count) { continue; }
        let distance = (item.cell - start).length_squared();
        if distance >= nearest { continue; }
        let mut goals = adjacent_or_self_cells(&world.terrain, item.cell);
        goals.retain(|&p| world.topology.are_connected(start, p));
        if goals.is_empty() { continue; }
        //优先从墙线外取货，避免工人拿完物品仍占住下一处开挖点。
        if goals.iter().any(|&p| !world.site_occupies(site, p)) {
            goals.retain(|&p| !world.site_occupies(site, p));
        }
        nearest = distance;
        best = Some((item.id, item.pos, goals));
    }
    let (item_id, pos, goals) = best?;
    world.dropped_items.iter_mut().find(|d| d.id == item_id)?.reserved_by = Some(who);
    Some((BuildWorkKind::ClearSiteItem { site_id: site.id, item_id }, pos, goals))
}

//取件前复核归属、位置、工地和预约。拿到实物后交给现有的余料续建及搬运流程。
pub(super) fn advance(world: &mut GameWorld, worker: usize, site_id: u32, item_id: u32) {
    let c = &world.citizens[worker];
    let (who, owner, feet) = (c.id, c.work_player(), c.cell_pos());
    if c.carrying.is_some() {
        let c = &mut world.citizens[worker];
        c.task = CitizenTask::Idle;
        c.idle_timer = 0.0;
        c.set_anim(AnimState::CarryIdle, false);
        return;
    }
    let site = world.building(site_id).filter(|s| s.owner == owner && s.phase == ConstructionPhase::Clearing);
    let Some(index) = world.dropped_items.iter().position(|d| d.id == item_id && d.reserved_by == Some(who)
        && d.stored_slot.is_none() && world.drop_owner(d) == Some(owner)
        && site.is_some_and(|s| world.site_occupies(s, d.cell))
        && crate::hauling::within_haul_reach(feet, d.cell)) else {
        interrupt_citizen_task(world, worker, true);
        return;
    };
    let item = world.remove_ground_item(index);
    world.citizens[worker].pick_up_item(item.as_carried(), item.pos);
    world.events.push(SimEvent::ItemPickedUp { pos: item.pos });
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//取消清障只解除本人的预约，路径受阻时短暂让位给其他可搬的物品。
pub(super) fn release(world: &mut GameWorld, item_id: u32, who: u32, backoff: bool) {
    if let Some(item) = world.dropped_items.iter_mut().find(|d| d.id == item_id && d.reserved_by == Some(who)) {
        item.reserved_by = None;
        if backoff { world.cooldowns.mark_failed(FailureCooldowns::pack_id(2, item_id), world.tick_count); }
    }
}
