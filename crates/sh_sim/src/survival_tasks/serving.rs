use sh_assets::i18n::ExpectText as _;
use glam::{IVec3, Vec3};

use crate::hauling::within_haul_reach;
use crate::scheduler::{drop_cells, interrupt_citizen_task, place_owned_resource};
use crate::storage::{CarriedItem, ItemQuality};
use crate::survival::BubbleKind;
use crate::work_supplies::{Source, TRANSFER_TIME, face};
use crate::{AnimState, CitizenTask, GameWorld, ResourceId};

use super::meal::{begin_dining, camp_item, take_physical_portion};

//取餐按篮出库。叠放的下一件保持原来的制作信息、收获量和保质期。
fn take_from_box(world: &mut GameWorld, i: usize, id: u32, grade: ItemQuality, kind: ResourceId,
                 cell: IVec3) -> Option<CarriedItem> {
    let c = &world.citizens[i];
    let lot = world.meal_slot(c.owner, id, kind, grade, Some(c.id))?;
    let (fi, slot) = (lot.furniture, lot.slot);
    let f = &world.furniture[fi];
    if !f.built || f.cell != cell || f.should_restock { return None; }
    let spec = world.resources.get(kind).meta.food.as_ref().filter(|s| s.satisfaction > 0.0)?;
    let now = world.tick_count;
    let storage = world.furniture[fi].storage.as_mut()?;
    if lot.opened_reserved { return Some(storage.take_unit_at(slot, &world.resources)); }
    let items = &mut storage.items;
    let slot_item = items.get(slot)?;
    if slot_item.stacks_left == 0 || slot_item.food.portions == 0 || slot_item.food.expired(now) {
        return None;
    }
    let item = CarriedItem { stacks_left: 1, ..*slot_item };
    if items[slot].stacks_left == 1 {
        items.swap_remove(slot);
    } else {
        items[slot].stacks_left -= 1;
        items[slot].food.portions = item.food.full_portions(spec);
    }
    Some(item)
}

//居民可以继续吃已开封的食物，取餐时按剩余份数核对。
fn take_ground_food(world: &mut GameWorld, id: u32, kind: ResourceId, cid: u32, owner: u8,
                    cell: IVec3) -> Option<(CarriedItem, Vec3)> {
    let now = world.tick_count;
    let at = world.dropped_items.iter().position(|d| {
        d.id == id && d.kind == kind && d.reserved_by == Some(cid) && d.cell == cell
            && world.drop_owner(d) == Some(owner) && d.build_voxels == 0
            && d.food.portions > 0 && !d.food.expired(now)
    })?;
    let d = world.remove_ground_item(at);
    let item = d.as_carried();
    Some((item, d.pos))
}

//分餐时留出货位和施工空间，避免把新餐篮叠在其他居民或物品上。
fn can_drop_at(world: &GameWorld, i: usize, cell: IVec3) -> bool {
    let feet = world.citizens[i].cell_pos();
    within_haul_reach(feet, cell)
        && world.terrain.is_walkable(cell.x, cell.y, cell.z)
        && world.terrain.get(cell.x, cell.y, cell.z).is_air()
        && !world.terrain.is_ladder(cell.x, cell.y, cell.z)
        && !world.is_plot_blocked_by_obstacle(cell)
        && !world.construction_at(cell)
        && !world.citizens.iter().enumerate().any(|(idx, c)| idx != i && c.cell_pos() == cell)
        && !world.dropped_items.iter().any(|d| d.cell == cell)
        && !world.stockpile_slots.iter().any(|s| s.cell == cell && !s.is_available())
}

//四向取最近朝向，按正前、脚下、两侧、身后顺序寻找不重复的可用放篮格。
fn drop_cell(world: &GameWorld, i: usize) -> Option<IVec3> {
    let c = &world.citizens[i];
    let feet = c.cell_pos();
    let (x, z) = c.yaw.sin_cos();
    let offset = if x.abs() > z.abs() { IVec3::X * x.signum() as i32 } else { IVec3::Z * z.signum() as i32 };
    let side = IVec3::new(-offset.z, 0, offset.x);
    [offset, IVec3::ZERO, side, -side, -offset]
        .into_iter()
        .map(|dir| feet + dir)
        .find(|&cell| can_drop_at(world, i, cell))
}

//落地时保留原件的制作信息和剩余份数，分餐动作结束前锁定该餐篮。
fn put_down(world: &mut GameWorld, i: usize, cell: IVec3) -> Option<u32> {
    let item = world.citizens[i].take_hand_cargo()?;
    let c = &world.citizens[i];
    let (owner, cid) = (c.owner, c.id);
    let idx = place_owned_resource(world, item.resource_id(), cell, None, Some(owner));
    let drop = &mut world.dropped_items[idx];
    drop.food = item.food;
    drop.quality = item.quality;
    drop.maker = item.maker;
    drop.component_id = item.component_id.or(drop.component_id);
    drop.build_voxels = item.build_voxels;
    drop.reserved_by = Some(cid);
    Some(drop.id)
}

//柜前拥挤时端着餐篮走到附近空位。取放动作中记录目标，交接时再次核对。
pub(super) fn serve_held_food(world: &mut GameWorld, i: usize, kind: ResourceId) -> Option<()> {
    let feet = world.citizens[i].cell_pos();
    let cell = if let Some(cell) = drop_cell(world, i) {
        let c = &mut world.citizens[i];
        face(c, cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5));
        c.set_anim(AnimState::CarryPutdown, true);
        cell
    } else {
        let cell = drop_cells(world, feet, 1, None).into_iter().next()?;
        if cell == feet || !world.topology.are_connected(feet, cell) { return None; }
        let path = crate::pathfinder::find_path_to_any(&world.terrain, feet, &[cell])?;
        let c = &mut world.citizens[i];
        c.path = path.into();
        c.set_anim(AnimState::CarryIdle, true);
        cell
    };
    let c = &mut world.citizens[i];
    c.task = CitizenTask::SeekFood { food_cell: cell, food_item_id: None, container: None, resource: Some(kind) };
    c.bubble = Some((BubbleKind::Hungry, 2.5));
    Some(())
}

//撤销地面预约并放下尚未吃完的整件食物。已分出的餐盘离手即销毁，不再生成整篮。
pub(crate) fn interrupt_meal(world: &mut GameWorld, i: usize) {
    let (cid, task, has_cargo) = {
        let c = &world.citizens[i];
        (c.id, c.task, c.carrying.is_some())
    };
    if let CitizenTask::SeekFood { food_item_id: Some(id), .. } = task
        && let Some(d) = world.dropped_items.iter_mut().find(|d| d.id == id && d.reserved_by == Some(cid)) {
        d.reserved_by = None;
    }
    if has_cargo {
        super::drop_held_item_now(world, i);
    }
}

//地面餐篮和餐台按食物定义播放分餐动作。直接拿取一份时不搬走整件容器。
fn serving_ready(world: &mut GameWorld, i: usize, kind: ResourceId, pos: Vec3) -> bool {
    let effect = world.resources.get(kind).meta.food.as_ref().and_then(|food| food.serving_effect.as_deref());
    let (anim, duration) = if effect == Some("carry_pickup") {
        (AnimState::CarryPickup, TRANSFER_TIME)
    } else {
        (AnimState::Fiddle, world.resources.meal_rules().serving_seconds)
    };
    let c = &mut world.citizens[i];
    if c.anim_state == anim { return c.anim_time >= duration; }
    face(c, pos);
    c.set_anim(anim, true);
    false
}

//篮子保留在地面，分餐期间持续复核实物与预约，动作完成才扣除一份。
fn serve(world: &mut GameWorld, i: usize, id: u32, cell: IVec3, kind: ResourceId) -> Option<()> {
    let c = &world.citizens[i];
    let (owner, cid) = (c.owner, c.id);
    if !within_haul_reach(c.cell_pos(), cell) { return None; }
    let d_pos = world.dropped_items.iter().find(|d| d.id == id && d.kind == kind && d.cell == cell
        && d.reserved_by == Some(cid) && d.food.portions > 0 && !d.food.expired(world.tick_count)
        && world.drop_owner(d) == Some(owner))?.pos;
    if !serving_ready(world, i, kind, d_pos) { return Some(()); }
    let (_, quality) = take_physical_portion(world, owner, Some(cid), Source::Ground(id), kind, cell)?;
    begin_dining(world, i, kind, quality);
    Some(())
}

//食物已交到手中，原货位可立即重新使用。整件可吃的食物直接带去用餐。
fn handle_pickup(world: &mut GameWorld, i: usize, kind: ResourceId, cell: IVec3) -> Option<()> {
    let (portions, expired, anim_time, anim_state, quality) = {
        let c = &world.citizens[i];
        (c.carrying_food.portions, c.carrying_food.expired(world.tick_count), c.anim_time, c.anim_state, c.carrying_quality)
    };
    if portions == 0 || expired { return None; }
    let spec = world.resources.get(kind).meta.food.as_ref().filter(|s| s.satisfaction > 0.0)?;
    let direct = spec.serving_effect.is_none();
    //转移到空地后可以立即放篮，无需等行走动画达到交接帧。
    if matches!(anim_state, AnimState::CarryPickup | AnimState::CarryPickupMid
        | AnimState::CarryPickupHigh | AnimState::CarryPutdown) && anim_time < TRANSFER_TIME {
        return Some(());
    }
    if direct {
        begin_dining(world, i, kind, quality);
    } else if anim_state == AnimState::CarryPutdown && can_drop_at(world, i, cell) {
        let id = put_down(world, i, cell)?;
        //先写入地面餐篮编号，即使后续分餐校验失败也能在中断时释放预约。
        world.citizens[i].task = CitizenTask::SeekFood {
            food_cell: cell,
            food_item_id: Some(id),
            container: None,
            resource: Some(kind),
        };
        return serve(world, i, id, cell, kind);
    } else {
        return serve_held_food(world, i, kind);
    }
    Some(())
}

//原地分餐、整件拾取和开柜领餐共用寻路任务，交接后以手中实物和地面编号推进动作。
fn collect(world: &mut GameWorld, i: usize) -> Option<()> {
    let c = &world.citizens[i];
    let CitizenTask::SeekFood { food_cell, food_item_id, container, resource } = c.task else { return None };
    let (cid, owner, feet) = (c.id, c.owner, c.cell_pos());
    if let Some(kind) = c.carrying { return handle_pickup(world, i, kind, food_cell); }
    let (item, pos) = match (food_item_id, container, resource) {
        (Some(id), None, Some(kind)) => {
            if !within_haul_reach(feet, food_cell) { return None; }
            let spec = world.resources.get(kind).meta.food.as_ref().filter(|s| s.satisfaction > 0.0)?;
            if spec.serving_effect.is_some() {
                return serve(world, i, id, food_cell, kind);
            }
            take_ground_food(world, id, kind, cid, owner, food_cell)?
        }
        (None, Some((id, grade)), Some(kind)) => {
            let pos = Source::Container(id, grade).contact(world, owner, feet)?;
            if world.furniture.iter().any(|f| f.id == id && f.servings().is_some()) {
                if !serving_ready(world, i, kind, pos) { return Some(()); }
                world.serve_one(owner, id, kind, grade)?;
                begin_dining(world, i, kind, grade);
                return Some(());
            }
            (take_from_box(world, i, id, grade, kind, food_cell)?, pos)
        }
        (None, None, None) if within_haul_reach(feet, food_cell) => {
            (camp_item(world, i)?, food_cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5))
        }
        _ => return None,
    };
    let c = &mut world.citizens[i];
    c.task = CitizenTask::SeekFood { food_cell, food_item_id: None, container: None, resource: Some(item.resource_id()) };
    c.pick_up_item(item, pos);
    world.ledger.mark_dirty();
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    Some(())
}

//变质、断路或货源移走时先释放原预约，再按当前饥饿、休息和警戒状态重新安排。
pub(crate) fn reroute_meal(world: &mut GameWorld, i: usize) {
    //整件食物在椅子上过期时不再给热量，先找到出口才能去取另一份。
    if world.citizens[i].task.mounted_at().is_some() && world.departure_cell(i).is_none() {
        super::finish_personal_activity(world, i);
        return;
    }
    interrupt_citizen_task(world, i, false);
    if world.campaigns.titan.snared(world.citizens[i].id) { return; }
    let data = world.resources.vanilla.clone().expect_text("sim.survival_tasks.hearthlings_need_loaded_food_rules");
    let hour = world.calendar.hour_f32();
    crate::ai::try_daily_needs(world, i, &data.constants.meals, &data.constants.sleep, hour);
}

//到达货位或完成动作时结算。若原预约已经失效，当场改选其他可达货源。
pub(crate) fn finish_seek_food(world: &mut GameWorld, i: usize) {
    if collect(world, i).is_none() { reroute_meal(world, i); }
}
