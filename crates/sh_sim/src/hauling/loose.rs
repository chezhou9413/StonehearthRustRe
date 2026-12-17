use glam::{IVec3, Vec3};
use crate::scheduler::{adjacent_or_self_cells, place_owned_resource};
use crate::work_supplies::{carry_animation, face, placement};
use crate::{AnimState, CitizenTask, GameWorld, SimEvent};
use super::{retry_at, transfer, within_haul_reach};

//失去落点后先保留手中的货物，下次派工会再次检查可用的仓位。
fn reschedule(world: &mut GameWorld, i: usize, delay: f32) {
    let c = &mut world.citizens[i];
    c.task = CitizenTask::Idle;
    c.idle_timer = delay;
    c.set_anim(if c.carrying.is_some() { AnimState::CarryIdle } else { AnimState::Idle }, true);
}

//优先选择手边的空地。需要走远时沿用工坊送货的占地与跨层寻路规则。
fn choose_target(world: &mut GameWorld, i: usize, budget: &mut usize) {
    let start = world.citizens[i].cell_pos();
    let here = adjacent_or_self_cells(&world.terrain, start).into_iter()
        .find(|&cell| placement::ground_free(world, i, cell));
    let target = if let Some(cell) = here {
        cell
    } else {
        if *budget == 0 { return; }
        *budget -= 1;
        let Some((cell, path)) = placement::ground_route(world, i) else {
            reschedule(world, i, crate::calendar::SIM_SECONDS_PER_HOUR / 60.0);
            return;
        };
        world.citizens[i].path = path.into();
        cell
    };
    if let CitizenTask::DropHarvest { target: cell } | CitizenTask::HaulLoose { target: cell } = &mut world.citizens[i].task {
        *cell = Some(target);
    }
}

//与入库使用相同的放下动作，落地前再次检查工地、其他居民、空位和货物归属。
pub(crate) fn advance_loose(world: &mut GameWorld, i: usize, target: Option<IVec3>, budget: &mut usize) {
    let c = &world.citizens[i];
    if c.carrying.is_none() { return reschedule(world, i, 0.0); }
    let Some(cell) = target else { return choose_target(world, i, budget); };
    let stand = c.cell_pos();
    let height = cell.y - stand.y;
    let anim = carry_animation(height, false);
    if c.anim_state == anim && c.anim_time < transfer::transfer_time(world, i, height, false) { return; }
    if !within_haul_reach(stand, cell) || !placement::ground_free(world, i, cell) {
        return reschedule(world, i, 0.0);
    }
    if c.anim_state != anim {
        let c = &mut world.citizens[i];
        face(c, cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5));
        c.set_anim(anim, true);
        return;
    }
    let owner = c.hand_owner();
    //收获物落地后立即可搬运，只有此前找不到仓位的货物才需要等待重试。
    let retry = if matches!(c.task, CitizenTask::DropHarvest { .. }) { 0.0 } else { retry_at(world) };
    let item = world.citizens[i].take_hand_cargo().unwrap();
    let kind = item.resource_id();
    let idx = place_owned_resource(world, kind, cell, None, Some(owner));
    let d = &mut world.dropped_items[idx];
    d.quality = item.quality;
    d.maker = item.maker;
    d.component_id = item.component_id.or(d.component_id);
    d.food = item.food;
    d.build_voxels = item.build_voxels;
    d.haul_retry_at = retry;
    world.events.push(SimEvent::ItemDelivered { pos: d.pos, kind, animated: true });
    if world.resources.get(kind).meta.equipment.is_some() { world.equipment_dirty = true; }
    world.ledger.mark_dirty();
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    let c = &mut world.citizens[i];
    if !c.backpack.is_empty() {
        let next = c.backpack.remove(0);
        transfer::hold(c, next);
    }
    reschedule(world, i, 0.0);
}
