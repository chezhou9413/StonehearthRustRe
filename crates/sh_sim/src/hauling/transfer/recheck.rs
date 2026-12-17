use super::{AnimState, CitizenTask, GameWorld, HaulSource, carry_animation, continue_or_reroute_delivery,
    decode_container_idx, face, find_path_to_any, is_container_slot, pickup, release_dest_lock, release_source,
    transfer_time, valid_delivery_cell};

//同趟搬运共用一个堆场或箱柜。筛选变化时只保留仍能接收的货物和未取货站点。
pub(crate) fn recheck(world: &mut GameWorld, i: usize, slot: usize) {
    let c = &world.citizens[i];
    let (cid, owner) = (c.id, c.work_player());
    let accepts = |kind| valid_delivery_cell(world, slot, cid, owner, kind).is_some();
    let accepted = c.backpack.iter().filter(|item| accepts(item.resource_id())).count();
    let hand_ok = match c.task {
        CitizenTask::HaulDeliver { .. } | CitizenTask::PuttingDown { .. } => c.carrying.is_some_and(accepts),
        _ => c.carrying.is_none_or(accepts),
    };
    if let CitizenTask::HaulPickup { source, .. } | CitizenTask::PickingUp { source, .. } = c.task
        && c.carrying.is_none() && pickup(world, i, source, slot).is_none()
    {
        skip_pickup(world, i, source, slot);
        return;
    }
    if !hand_ok {
        //刚拿起的货改存背包，仍可顺路取走符合新筛选的物品。
        if let CitizenTask::PickingUp { source, .. } = c.task
            && let Some(item) = world.citizens[i].take_hand_cargo() {
            world.citizens[i].backpack.push(item);
            skip_pickup(world, i, source, slot);
        } else {
            continue_or_reroute_delivery(world, i, Some(slot));
        }
        return;
    }
    check_stops(world, i, slot, accepted);
}

//当前任务不变时按背包实物和剩余货位重新核对顺路预约。
fn check_stops(world: &mut GameWorld, i: usize, slot: usize, accepted: usize) {
    let cid = world.citizens[i].id;
    //箱柜容量收紧时优先保留已装包货物的交付预约，超出余量的站点立刻释放。
    let extra_cap = if is_container_slot(slot) {
        world.furniture.get(decode_container_idx(slot))
            .and_then(|f| f.storage.as_ref())
            .map_or(0, |st| st.capacity.saturating_sub(st.items.len() + st.installation_claims.len() + 1))
    } else {
        usize::MAX
    };
    let mut delivery_cap = accepted.min(extra_cap);
    let delivery_stops = world.citizens[i].haul_stops.iter().filter(|s| s.source.is_none()).count();
    let mut pickup_cap = extra_cap.saturating_sub(delivery_stops.min(delivery_cap));
    let mut stops = std::mem::take(&mut world.citizens[i].haul_stops);
    stops.retain(|stop| {
        if let Some(source) = stop.source {
            if pickup_cap > 0 && pickup(world, i, source, stop.slot_idx).is_some() {
                pickup_cap -= 1;
                return true;
            }
            release_source(world, source, cid);
        } else if delivery_cap > 0 && reserved_destination_for_pack(world, i, stop.slot_idx) {
            delivery_cap -= 1;
            return true;
        }
        release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, stop.slot_idx, cid);
        false
    });
    world.citizens[i].haul_stops = stops;
}

//背包中的整件货物在同仓的任一合法货位交接。
fn reserved_destination_for_pack(world: &GameWorld, i: usize, slot: usize) -> bool {
    let c = &world.citizens[i];
    c.backpack.iter().any(|item| valid_delivery_cell(world, slot, c.id, c.work_player(), item.resource_id()).is_some())
}

//当前货源失效时解除这一件的预约，保留还在背包中的货和其他合法站点。
pub(crate) fn skip_pickup(world: &mut GameWorld, i: usize, source: HaulSource, slot: usize) {
    let c = &world.citizens[i];
    let (cid, owner, feet) = (c.id, c.work_player(), c.cell_pos());
    release_source(world, source, cid);
    release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, slot, cid);

    //这里只选同趟已占位的货，找路留给下一次任务推进并共用寻路配额。
    let next = world.citizens[i].haul_stops.iter().enumerate().filter_map(|(index, stop)| {
        let source = stop.source?;
        let (_, cells) = pickup(world, i, source, stop.slot_idx)?;
        let distance = cells.iter().filter(|p| world.topology.are_connected(feet, **p))
            .map(|p| (*p - feet).length_squared()).min()?;
        Some((distance, index, source, stop.slot_idx))
    }).min_by_key(|&(distance, index, ..)| (distance, index));
    let Some((_, index, source, slot_idx)) = next else {
        continue_or_reroute_delivery(world, i, None);
        return;
    };
    let c = &mut world.citizens[i];
    c.haul_stops.remove(index);
    c.path.clear();
    c.held_tool = None;
    c.task = CitizenTask::HaulPickup { source, slot_idx };
    c.set_anim(AnimState::Idle, true);
    let accepted = world.citizens[i].backpack.iter()
        .filter(|it| valid_delivery_cell(world, slot_idx, cid, owner, it.resource_id()).is_some()).count();
    check_stops(world, i, slot_idx, accepted);
}

//原路中断或改取下一件时重新找路，只有站在可交接的位置才播放取件动作。
pub(crate) fn advance_pickup(world: &mut GameWorld, i: usize, source: HaulSource, slot_idx: usize, budget: &mut usize) {
    let stand = world.citizens[i].cell_pos();
    let Some((pos, goals)) = pickup(world, i, source, slot_idx) else {
        return skip_pickup(world, i, source, slot_idx);
    };
    if !goals.contains(&stand) {
        if *budget == 0 { return; }
        *budget -= 1;
        if let Some(path) = find_path_to_any(&world.terrain, stand, &goals)
            && (world.citizens[i].backpack.is_empty() || path.len() <= world.resources.hauling.next_pickup_steps)
        {
            world.citizens[i].path = path.into();
        } else {
            skip_pickup(world, i, source, slot_idx);
        }
        return;
    }
    let height = pos.y.floor() as i32 - stand.y;
    let remaining = transfer_time(world, i, height, true);
    let c = &mut world.citizens[i];
    c.held_tool = None;
    face(c, pos);
    c.set_anim(carry_animation(height, true), true);
    c.task = CitizenTask::PickingUp { source, slot_idx, remaining };
}
