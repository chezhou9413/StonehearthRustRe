use super::{decode_container_idx, destination_stands, is_container_slot, reaches_destination,
    release_dest_lock, reserved_destination};
use crate::entity::{AnimState, Citizen, CitizenTask, HaulSource, HaulStop};
use crate::pathfinder::find_path_to_any;
use crate::scheduler::{adjacent_preferred_cells, place_owned_resource};
use crate::storage::CarriedItem;
use crate::work_supplies::{Source, TRANSFER_TIME, carry_animation, face, take_unit_of_quality};
use crate::{GameWorld, ResourceId, SimEvent};
use glam::{IVec3, Vec3};

mod recheck;
pub(crate) use recheck::{advance_pickup, recheck, skip_pickup};

//寻找下一件顺路货源的调度结果。
enum NextPickup {
    Started,
    WaitBudget,
    Done,
}

//搬运石虫每种高度的动作长度不同，交接结束再移动，避免在动画中途滑走。
pub(super) fn transfer_time(world: &GameWorld, i: usize, height: i32, pickup: bool) -> f32 {
    if world.citizens[i].golem.is_none() { return TRANSFER_TIME; }
    let level = match height { 1 => 1, 2 => 2, _ => 0 };
    world.resources.hauling.beetle_transfer[level + if pickup { 0 } else { 3 }]
}

//运送成品可以使用输出箱，普通搬运只允许从输出箱取货。
fn valid_delivery_cell(world: &GameWorld, slot: usize, cid: u32, owner: u8, kind: ResourceId) -> Option<IVec3> {
    let cell = reserved_destination(world, slot, cid, owner, kind)?;
    if is_container_slot(slot) && world.furniture[decode_container_idx(slot)].storage.as_ref()?.is_output_box {
        return None;
    }
    Some(cell)
}

//同时确认目标在当前位置已可直接交接或仍处于同一连通区。
fn deliverable_destination(
    world: &GameWorld, slot: usize, cid: u32, owner: u8, kind: ResourceId, stand: IVec3,
) -> Option<(IVec3, bool)> {
    let cell = valid_delivery_cell(world, slot, cid, owner, kind)?;
    if reaches_destination(world, slot, stand, cell) {
        return Some((cell, true));
    }
    let goals = destination_stands(world, slot, cell);
    (!goals.is_empty() && world.topology.any_connected(stand, &goals)).then_some((cell, false))
}

//判断居民当前是否已站在该目标的可交接范围内。
fn in_delivery_reach(world: &GameWorld, i: usize, slot: usize) -> bool {
    let c = &world.citizens[i];
    c.carrying.and_then(|kind| valid_delivery_cell(world, slot, c.id, c.work_player(), kind))
        .is_some_and(|cell| reaches_destination(world, slot, c.cell_pos(), cell))
}

//待拾物品必须仍归雇主城镇且允许搬到当前仓库，筛选条件可能在路上被改过。
fn pickup(world: &GameWorld, i: usize, source: HaulSource, slot: usize) -> Option<(Vec3, Vec<IVec3>)> {
    let c = &world.citizens[i];
    let owner = c.work_player();
    let input = if is_container_slot(slot) {
        let f = world.furniture.get(decode_container_idx(slot))?;
        let st = f.storage.as_ref()?;
        if f.owner != owner || st.is_output_box { return None; }
        if !matches!(source, HaulSource::Ground(_)) && f.id == source.id() { return None; }
        st.is_input_bin
    } else {
        let s = world.stockpile_slots.get(slot)?;
        if !world.stockpile_zones.iter().any(|z| z.id == s.zone_id && z.owner == owner) { return None; }
        false
    };
    let (kind, pos, goals) = match source {
        HaulSource::Ground(id) => {
            let d = world.dropped_items.iter().find(|d| d.id == id && d.reserved_by == Some(c.id))?;
            if d.stored_slot.is_some() && !input || world.drop_owner(d) != owner || d.food.expired(world.tick_count) { return None; }
            (d.kind, d.pos, adjacent_preferred_cells(&world.terrain, d.cell))
        }
        HaulSource::Deployed { id, kind } => {
            let f = world.furniture.iter().find(|f| f.id == id && f.owner == owner && f.built
                && f.should_restock && f.reserved_by == Some(c.id) && f.occupant_citizen.is_none())?;
            if world.traveler_has_bed(id) || world.summoner_locked(id) { return None; }
            (kind, f.pos, world.installation_stands(f))
        }
        HaulSource::Box { id, kind, quality, voxels } => {
            let f = world.furniture.iter().find(|f| f.id == id && f.owner == owner && f.built && !f.should_restock)?;
            if world.dismantling_fixture(f) || world.fixture_relocating(id) { return None; }
            let st = f.storage.as_ref()?;
            let input_only = super::restock_source(world.public_cabinet(f), st.is_output_box, st.is_input_bin,
                st.accepts(kind, &world.resources))?;
            if input_only && !input { return None; }
            let food = world.resources.get(kind).meta.food.as_ref();
            if !st.items.iter().any(|it| it.resource_id() == kind && it.stacks_left > 0 && it.quality == quality
                && it.build_voxels == voxels && !it.food.expired(world.tick_count)
                && (it.stacks_left > 1 || food.is_none_or(|spec| it.food.portions == it.food.full_portions(spec)))) {
                return None;
            }
            (kind, f.pos, world.installation_stands(f))
        }
    };
    reserved_destination(world, slot, c.id, owner, kind)?;
    Some((pos, goals))
}

//仅释放本人预约的实物。玩家的收起标记保留，下一名搬运者可继续执行。
fn release_source(world: &mut GameWorld, source: HaulSource, cid: u32) {
    if let HaulSource::Ground(id) = source
        && let Some(d) = world.dropped_items.iter_mut().find(|d| d.id == id && d.reserved_by == Some(cid)) {
        d.reserved_by = None;
    } else if let HaulSource::Deployed { id, .. } = source
        && let Some(f) = world.furniture.iter_mut().find(|f| f.id == id && f.reserved_by == Some(cid)) {
        f.reserved_by = None;
    }
}

//归还当次搬运剩余的货源和仓位，已经到手的货物不再占用原货源。
pub(crate) fn release_trip(world: &mut GameWorld, i: usize, slot: usize) {
    let cid = world.citizens[i].id;
    if let CitizenTask::HaulPickup { source, .. } | CitizenTask::PickingUp { source, .. } = world.citizens[i].task
        && world.citizens[i].carrying.is_none()
    {
        release_source(world, source, cid);
    }
    release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, slot, cid);
    for stop in std::mem::take(&mut world.citizens[i].haul_stops) {
        if let Some(source) = stop.source { release_source(world, source, cid); }
        release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, stop.slot_idx, cid);
    }
}

//仓库被拆或路径中断时保留货物，下一轮由派工系统在寻路预算内重选仓位。
pub(crate) fn reroute(world: &mut GameWorld, i: usize, slot: usize) {
    release_trip(world, i, slot);
    continue_or_reroute_delivery(world, i, None);
}

//释放失效或多余的交付预约，优先交付仍有合法预约的货物，其余货物交由改送流程处理。
fn continue_or_reroute_delivery(world: &mut GameWorld, i: usize, extra_slot: Option<usize>) -> Option<usize> {
    if let Some(hand) = world.citizens[i].take_hand_cargo() {
        world.citizens[i].backpack.insert(0, hand);
    }
    if let Some(slot_idx) = extra_slot {
        world.citizens[i].haul_stops.insert(0, HaulStop { source: None, slot_idx });
    }
    let (cid, owner, feet) = {
        let c = &world.citizens[i];
        (c.id, c.work_player(), c.cell_pos())
    };
    let stops = std::mem::take(&mut world.citizens[i].haul_stops);
    let mut delivery_slots = Vec::with_capacity(stops.len());
    for stop in stops {
        if let Some(source) = stop.source {
            release_source(world, source, cid);
            release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, stop.slot_idx, cid);
        } else {
            delivery_slots.push(stop.slot_idx);
        }
    }
    let mut valid_slots = Vec::with_capacity(delivery_slots.len());
    for slot_idx in delivery_slots {
        let usable = world.citizens[i].backpack.iter().any(|it| {
            deliverable_destination(world, slot_idx, cid, owner, it.resource_id(), feet).is_some()
        });
        if usable {
            valid_slots.push(slot_idx);
        } else {
            release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, slot_idx, cid);
        }
    }
    if let Some(&sample_slot) = valid_slots.first() {
        let accepted = world.citizens[i].backpack.iter()
            .filter(|it| valid_delivery_cell(world, sample_slot, cid, owner, it.resource_id()).is_some())
            .count();
        let max_deliverable = if is_container_slot(sample_slot) {
            let st = world.furniture[decode_container_idx(sample_slot)].storage.as_ref().unwrap();
            accepted.min(st.capacity.saturating_sub(st.items.len() + st.installation_claims.len()))
        } else {
            accepted
        };
        valid_slots.sort_by_key(|&s| {
            if is_container_slot(s) { 0 } else { (world.stockpile_slots[s].cell - feet).length_squared() }
        });
        for excess in valid_slots.drain(max_deliverable.min(valid_slots.len())..) {
            release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, excess, cid);
        }
    }
    if !valid_slots.is_empty() {
        let next_slot = valid_slots.remove(0);
        if let Some(item_idx) = world.citizens[i].backpack.iter()
            .position(|it| valid_delivery_cell(world, next_slot, cid, owner, it.resource_id()).is_some())
        {
            let item = world.citizens[i].backpack.remove(item_idx);
            let c = &mut world.citizens[i];
            hold(c, item);
            c.haul_stops = valid_slots.into_iter().map(|slot_idx| HaulStop { source: None, slot_idx }).collect();
            c.path.clear();
            c.held_tool = None;
            c.task = CitizenTask::HaulDeliver { slot_idx: next_slot };
            c.set_anim(AnimState::CarryIdle, true);
            return Some(next_slot);
        }
        release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, next_slot, cid);
        for slot_idx in valid_slots {
            release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, slot_idx, cid);
        }
    }
    let c = &mut world.citizens[i];
    c.path.clear();
    c.held_tool = None;
    if !c.backpack.is_empty() {
        let item = c.backpack.remove(0);
        hold(c, item);
        c.task = CitizenTask::Idle;
        c.idle_timer = 0.0;
        c.set_anim(AnimState::CarryIdle, true);
    } else {
        c.task = CitizenTask::Idle;
        c.idle_timer = 0.08;
        c.set_anim(AnimState::Idle, true);
    }
    None
}

//货物从背包转到手里时一并带上作者、品质、剩余食物和建材格数。
pub(crate) fn hold(c: &mut Citizen, item: CarriedItem) {
    c.carrying = Some(item.resource_id());
    c.carrying_quality = item.quality;
    c.carrying_maker = item.maker;
    c.carrying_component = item.component_id;
    c.carrying_food = item.food;
    c.carrying_voxels = item.build_voxels;
}

//抓取时复核实际位置，不把附近的物品隔空装进背包。
fn grab(world: &mut GameWorld, i: usize, source: HaulSource, slot: usize) -> Option<CarriedItem> {
    let c = &world.citizens[i];
    let (cid, feet) = (c.id, c.cell_pos());
    let (_, goals) = pickup(world, i, source, slot)?;
    if !goals.contains(&feet) || c.carrying.is_some() { return None; }
    match source {
        HaulSource::Deployed { id, kind } => world.pick_up_deployed(id, cid, kind),
        HaulSource::Box { id, kind, voxels, quality } =>
            take_unit_of_quality(world, Source::Container(id, quality), kind, cid, Some(quality), voxels),
        HaulSource::Ground(id) => {
            let idx = world.dropped_items.iter().position(|it| it.id == id)?;
            let item = world.dropped_items.swap_remove(idx);
            world.spatial.layout.items += 1;
            if let Some(s) = item.stored_slot { world.stockpile_slots[s].occupied_by = None; }
            world.ledger.mark_dirty();
            Some(item.as_carried())
        }
    }
}

//按搬运定义限制到下一件货的路程，所有候选共享一次寻路并立即清理失效站点。
fn collect_next(world: &mut GameWorld, i: usize, slot_idx: usize, budget: &mut usize) -> NextPickup {
    let (feet, cid) = (world.citizens[i].cell_pos(), world.citizens[i].id);
    let stops = std::mem::take(&mut world.citizens[i].haul_stops);
    let mut valid_stops = Vec::with_capacity(stops.len());
    let mut goals = Vec::new();
    let mut targets = Vec::new();
    for stop in stops {
        let Some(source) = stop.source else {
            valid_stops.push(stop);
            continue;
        };
        if let Some((_, cells)) = pickup(world, i, source, stop.slot_idx) {
            let stop_idx = valid_stops.len();
            let mut reachable = false;
            for p in cells.into_iter().filter(|p| world.topology.are_connected(feet, *p)) {
                goals.push(p);
                targets.push(stop_idx);
                reachable = true;
            }
            if reachable {
                valid_stops.push(stop);
            } else {
                release_source(world, source, cid);
                release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, stop.slot_idx, cid);
            }
        } else {
            release_source(world, source, cid);
            release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, stop.slot_idx, cid);
        }
    }
    world.citizens[i].haul_stops = valid_stops;
    if goals.is_empty() {
        return NextPickup::Done;
    }
    if *budget == 0 {
        return NextPickup::WaitBudget;
    }
    *budget -= 1;
    if let Some(path) = find_path_to_any(&world.terrain, feet, &goals)
        && path.len() <= world.resources.hauling.next_pickup_steps
    {
        let goal = path.last().copied().unwrap_or(feet);
        let idx = targets[goals.iter().position(|&p| p == goal).unwrap()];
        let c = &mut world.citizens[i];
        let source = c.haul_stops[idx].source.take().unwrap();
        //把已到手货物的原预约位随货物转入站点列表，新任务改持下一件货自己的预约位。
        let next_slot = std::mem::replace(&mut c.haul_stops[idx].slot_idx, slot_idx);
        if let Some(hand) = c.take_hand_cargo() {
            c.backpack.push(hand);
        }
        c.path = path.into();
        c.task = CitizenTask::HaulPickup { source, slot_idx: next_slot };
        c.set_anim(AnimState::Idle, true);
        return NextPickup::Started;
    }
    //未取到的额外物资不影响已到手的货物入库。
    let mut kept = Vec::new();
    for stop in std::mem::take(&mut world.citizens[i].haul_stops) {
        if let Some(source) = stop.source {
            release_source(world, source, cid);
            release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, stop.slot_idx, cid);
        } else { kept.push(stop); }
    }
    world.citizens[i].haul_stops = kept;
    NextPickup::Done
}

//石虫在动作开始时接手，普通居民在第十二帧接手。动画结束后再选择下一站。
pub(crate) fn finish_pickup(world: &mut GameWorld, i: usize, source: HaulSource, slot_idx: usize,
                            remaining: f32, budget: &mut usize) -> bool {
    if (world.citizens[i].golem.is_some() || remaining <= TRANSFER_TIME - 12.0 / 30.0) && world.citizens[i].carrying.is_none() {
        let Some(item) = grab(world, i, source, slot_idx) else {
            skip_pickup(world, i, source, slot_idx);
            return matches!(world.citizens[i].task, CitizenTask::HaulDeliver { slot_idx: next }
                if !in_delivery_reach(world, i, next));
        };
        //收起家具时改送可能已把背包货物提到手上。保留它的送货预约，新取的物品稍后另行入库。
        if world.citizens[i].carrying.is_some() {
            world.citizens[i].backpack.push(item);
        } else {
            hold(&mut world.citizens[i], item);
        }
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }
    //收起原件可能移动目的箱柜的下标，取走后以重映射过的任务为准。
    let CitizenTask::PickingUp { slot_idx, .. } = world.citizens[i].task else {
        let c = &mut world.citizens[i];
        if c.carrying.is_some() {
            c.set_anim(AnimState::CarryIdle, false);
            if matches!(c.task, CitizenTask::Idle) {
                c.idle_timer = 0.0;
            }
        }
        return false;
    };
    if remaining > 0.0 {
        world.citizens[i].task = CitizenTask::PickingUp { source, slot_idx, remaining };
        return false;
    }
    if world.citizens[i].haul_stops.iter().any(|s| s.source.is_some()) {
        match collect_next(world, i, slot_idx, budget) {
            NextPickup::Started => return false,
            NextPickup::WaitBudget => {
                world.citizens[i].task = CitizenTask::PickingUp { source, slot_idx, remaining: 0.0 };
                return false;
            }
            NextPickup::Done => {}
        }
    }
    continue_or_reroute_delivery(world, i, Some(slot_idx))
        .is_some_and(|next| !in_delivery_reach(world, i, next))
}

//走到目标箱柜或已预约的堆场格旁。当前目标失效时只释放该预约，继续处理其余合法货物。
pub(crate) fn advance_delivery(world: &mut GameWorld, i: usize, slot_idx: usize) -> bool {
    let c = &world.citizens[i];
    let stand = c.cell_pos();
    let owner = c.work_player();
    let Some((cell, in_reach)) = c.carrying.and_then(|kind| deliverable_destination(world, slot_idx, c.id, owner, kind, stand)) else {
        return continue_or_reroute_delivery(world, i, Some(slot_idx))
            .is_some_and(|next| !in_delivery_reach(world, i, next));
    };
    if !in_reach { return true; }
    let remaining = transfer_time(world, i, cell.y - stand.y, false);
    let c = &mut world.citizens[i];
    c.held_tool = None;
    face(c, cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5));
    c.set_anim(carry_animation(cell.y - stand.y, false), true);
    c.task = CitizenTask::PuttingDown { slot_idx, remaining };
    false
}

//动作结束时只交付手上的这一件，确认入库后才消耗预约。
fn put_down(world: &mut GameWorld, i: usize, slot: usize) -> Option<()> {
    let c = &world.citizens[i];
    let item = c.hand_cargo()?;
    let kind = item.resource_id();
    let owner = c.work_player();
    let cell = valid_delivery_cell(world, slot, c.id, owner, kind)?;
    if !reaches_destination(world, slot, c.cell_pos(), cell) { return None; }
    let pos = if is_container_slot(slot) {
        let f = &mut world.furniture[decode_container_idx(slot)];
        let (box_owner, pos) = (f.owner, f.pos);
        let st = f.storage.as_mut()?;
        if !st.push_unit(item) { return None; }
        st.reserved_slots -= 1;
        world.workshop_stock_added(box_owner, item.resource_id());
        pos
    } else {
        //运输途中可能有散货掉到预定货格，落地前只查一次，避免覆盖已有实物。
        if world.dropped_items.iter().any(|d| d.cell == cell) { return None; }
        let idx = place_owned_resource(world, kind, cell, Some(slot), Some(owner));
        let d = &mut world.dropped_items[idx];
        d.food = item.food;
        d.quality = item.quality;
        d.maker = item.maker;
        d.component_id = item.component_id.or(d.component_id);
        d.build_voxels = item.build_voxels;
        d.pos
    };
    let _ = world.citizens[i].take_hand_cargo();
    if world.resources.get(kind).meta.equipment.is_some() {
        world.equipment_dirty = true;
    }
    world.ledger.mark_dirty();
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    world.events.push(SimEvent::ItemDelivered { pos, kind, animated: true });
    Some(())
}

//卸一件取一件。堆场按距离挑选本趟剩下的合法货位，其余无预约背包货物转入改送。
pub(crate) fn finish_delivery(world: &mut GameWorld, i: usize, slot_idx: usize, remaining: f32) -> Option<usize> {
    if remaining > 0.0 {
        world.citizens[i].task = CitizenTask::PuttingDown { slot_idx, remaining };
        return None;
    }
    if put_down(world, i, slot_idx).is_none() {
        let cid = world.citizens[i].id;
        release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, slot_idx, cid);
    }
    continue_or_reroute_delivery(world, i, None)
        .filter(|&next| !in_delivery_reach(world, i, next))
}
