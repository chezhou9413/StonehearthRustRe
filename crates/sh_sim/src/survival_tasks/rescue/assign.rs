use crate::pathfinder::find_path_to_any;
use crate::scheduler::{adjacent_or_self_cells, interrupt_citizen_task};
use crate::{CitizenTask, GameWorld};
use super::super::{aid, recovery, recovery_bed};

//日常派工只从空闲居民中选人，优先救助仍在流失意志的伤员。
pub(super) fn dispatch(world: &mut GameWorld, i: usize) -> bool {
    let r = &world.citizens[i];
    if aid::aid_rank(world, i, false) != Some(0) || !crate::ai::JobCapabilities::for_citizen(world, r).rescue {
        return false;
    }
    let mut candidates = Vec::new();
    for (j, p) in world.citizens.iter().enumerate() {
        if j == i || p.owner != r.owner || !p.is_incapacitated() || !p.rescue_requested
            || p.rescue_reserved_by.is_some() || recovery_bed(world, j).is_some() { continue; }
        let urgency = if p.recuperating_on_ground { p.guts } else { recovery::time_left(world, p) };
        candidates.push((j, p.recuperating_on_ground, urgency, p.pos.distance_squared(r.pos), p.id));
    }
    candidates.sort_unstable_by(|a, b| a.1.cmp(&b.1)
        .then_with(|| a.2.total_cmp(&b.2)).then_with(|| a.3.total_cmp(&b.3)).then(a.4.cmp(&b.4)));
    candidates.into_iter().any(|(j, ..)| send_rescuer(world, i, j))
}

//两段路线都能走通才暂停原工作，未派成时保留旧路径、原料和工位。
pub(in crate::survival_tasks) fn send_rescuer(world: &mut GameWorld, i: usize, j: usize) -> bool {
    //先从实际下床格试算路线，床身有碰撞，不能拿躺卧位置作为寻路起点。
    let Some(start) = world.departure_cell(i) else { return false; };
    let goals = adjacent_or_self_cells(&world.terrain, world.citizens[j].cell_pos());
    if !world.topology.any_connected(start, &goals) { return false; }
    let Some(path) = find_path_to_any(&world.terrain, start, &goals) else { return false };
    let approach = path.last().copied().unwrap_or(start);
    let Some((bed_id, dest_cell, _)) = super::destination(world, i, j, approach) else { return false };
    let target_citizen_id = world.citizens[j].id;
    let rescuer_id = world.citizens[i].id;
    let remaining = world.resources.sleep_rules().rescue.pickup_seconds;
    if !matches!(world.citizens[i].task, CitizenTask::Idle) {
        interrupt_citizen_task(world, i, false);
    }
    world.citizens[j].rescue_reserved_by = Some(rescuer_id);
    if let Some(id) = bed_id { super::super::reserve_bed(world, id, rescuer_id); }
    world.citizens[i].path = path.into();
    world.citizens[i].task = CitizenTask::Rescue {
        target_citizen_id, stage: 0, bed_id, dest_cell, remaining,
    };
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    true
}

//本人所在城镇可以撤销求救和转床。护送中撤销会原地放下伤员，释放床位。
pub(crate) fn request(world: &mut GameWorld, owner: u8, id: u32, requested: bool) {
    let Some(j) = world.citizens.iter().position(|c| c.id == id && c.owner == owner) else { return };
    let p = &world.citizens[j];
    if !p.is_incapacitated() || p.rescue_requested == requested || recovery_bed(world, j).is_some() { return; }
    let rescuer = p.rescue_reserved_by;
    world.citizens[j].rescue_requested = requested;
    if let Some(alert) = world.bulletins.iter_mut()
        .find(|b| b.is_alert() && b.zoom_to_citizen == Some(id) && b.ref_id == Some(id)) {
        alert.message = recovery::rescue_message(requested);
    }
    if !requested {
        if let Some(cid) = rescuer && let Some(i) = world.citizens.iter().position(|r| r.id == cid
            && matches!(r.task, CitizenTask::Rescue { target_citizen_id, .. } if target_citizen_id == id)) {
            interrupt_citizen_task(world, i, false);
        }
        return;
    }
    world.topology.ensure_fresh(&mut world.terrain);
    aid::send_help(world, j, None);
}
