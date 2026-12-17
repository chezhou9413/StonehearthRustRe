mod assign;
mod shelter;

use glam::IVec3;
use crate::{AnimState, CitizenTask, GameWorld};
use crate::pathfinder::find_path_to_any;
use crate::scheduler::{adjacent_or_self_cells, interrupt_citizen_task};

pub(crate) use assign::request as request_rescue;
pub(super) use assign::send_rescuer;

//自动救援与手动指定伤员共用预约和路径校验。
pub(crate) fn try_dispatch_rescue(world: &mut GameWorld, i: usize) -> bool {
    assign::dispatch(world, i)
}

//优先专床和公床，紧急时借用空床。已经在营地休养的人只在有床时搬动。
fn destination(world: &GameWorld, i: usize, j: usize, start: IVec3) -> Option<(Option<u32>, IVec3, Vec<IVec3>)> {
    if let Some((id, cell, path)) = super::available_bed(world, start, j, false) {
        return Some((Some(id), cell, path));
    }
    if world.citizens[j].recuperating_on_ground
        && !shelter::removing_floor(world, world.citizens[j].cell_pos()) { return None; }
    shelter::find(world, start, i, j).map(|(cell, path)| (None, cell, path))
}

//确认救援者仍持有此人的预约，防止取消后接走已经康复的居民。
fn patient(world: &GameWorld, i: usize, id: u32) -> Option<usize> {
    let c = &world.citizens[i];
    world.citizens.iter().position(|p| p.id == id && p.owner == c.owner && p.is_incapacitated()
        && p.rescue_reserved_by == Some(c.id))
}

//检查预订床位是否仍可交接。搬运途中可能有人修改房屋或发起拆除。
fn reserved_bed(world: &GameWorld, i: usize, id: u32, cell: IVec3) -> Option<usize> {
    let c = &world.citizens[i];
    world.furniture.iter().position(|f| f.id == id && f.built && f.cell == cell && f.owner == c.owner
        && f.is_bed && !f.for_travelers && !f.should_restock && f.occupant_citizen == Some(c.id)
        && !world.dismantling_fixture(f) && !world.fixture_relocating(id))
}

//放弃旧床时只撤销自己的预约，不影响已经交接给病人的床。
fn release_bed(world: &mut GameWorld, i: usize, id: Option<u32>) {
    if let Some(id) = id && let Some(f) = world.furniture.iter_mut()
        .find(|f| f.id == id && f.occupant_citizen == Some(world.citizens[i].id)) {
        f.occupant_citizen = None;
    }
}

//取到伤员后从实际站位出发。换路时重新选床，必要时改送营地。
fn carry(world: &mut GameWorld, i: usize, j: usize, old: Option<u32>) -> bool {
    let start = world.citizens[i].cell_pos();
    release_bed(world, i, old);
    let Some((bed_id, dest_cell, path)) = destination(world, i, j, start) else { return false };
    let bed = bed_id.map(|id| world.furniture.iter().position(|f| f.id == id).unwrap());
    let (cid, target_citizen_id) = (world.citizens[i].id, world.citizens[j].id);
    if let Some(idx) = bed { world.furniture[idx].occupant_citizen = Some(cid); }
    let pos = world.citizens[i].pos;
    let p = &mut world.citizens[j];
    //保留此前已获救的标记，营地转床和途中改道不会重复结算首次安置。
    p.pos = pos;
    p.set_anim(AnimState::Carried, false);
    world.citizens[i].path = path.into();
    world.citizens[i].task = CitizenTask::Rescue {
        target_citizen_id, stage: 1, bed_id, dest_cell,
        remaining: world.resources.sleep_rules().rescue.putdown_seconds,
    };
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    true
}

//封路时仍然尝试到原伤员身边，已接到伤员则从当前站位改送其他落点。
pub(crate) fn reroute_rescue(world: &mut GameWorld, i: usize) {
    let CitizenTask::Rescue { target_citizen_id, stage, bed_id, remaining, .. } = world.citizens[i].task else { return };
    world.topology.ensure_fresh(&mut world.terrain);
    if let Some(j) = patient(world, i, target_citizen_id) {
        if stage == 1 {
            if carry(world, i, j, bed_id) { return; }
        } else {
            let goals = adjacent_or_self_cells(&world.terrain, world.citizens[j].cell_pos());
            let start = world.citizens[i].cell_pos();
            release_bed(world, i, bed_id);
            if let Some(path) = find_path_to_any(&world.terrain, start, &goals)
                && let Some((bed_id, dest_cell, _)) = destination(world, i, j, path.last().copied().unwrap_or(start))
            {
                if let Some(id) = bed_id {
                    world.furniture.iter_mut().find(|f| f.id == id).unwrap().occupant_citizen = Some(world.citizens[i].id);
                }
                world.citizens[i].path = path.into();
                world.citizens[i].task = CitizenTask::Rescue { target_citizen_id, stage, bed_id, dest_cell, remaining };
                world.rev_world_state = world.rev_world_state.wrapping_add(1);
                return;
            }
        }
    }
    interrupt_citizen_task(world, i, false);
}

//被打断时伤员留在最后到达的地方，不能跟随已经离开的救援者或回到倒地原点。
pub(crate) fn interrupt_rescue(world: &mut GameWorld, i: usize) {
    let CitizenTask::Rescue { target_citizen_id, stage, .. } = world.citizens[i].task else { return };
    if stage == 1 && let Some(j) = patient(world, i, target_citizen_id) {
        world.citizens[j].pos = world.citizens[i].pos;
        world.citizens[j].set_anim(AnimState::Incapacitated, false);
    }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//接人和放下各自等待动作完成，抵达后重新检查伤员和安置点。
pub(crate) fn step_citizen_rescue(world: &mut GameWorld, i: usize, dt: f32) {
    let CitizenTask::Rescue { target_citizen_id, stage, bed_id, dest_cell, remaining } = world.citizens[i].task
        else { return };
    let Some(j) = patient(world, i, target_citizen_id) else {
        interrupt_citizen_task(world, i, false);
        return;
    };
    let start = world.citizens[i].cell_pos();
    let bed = bed_id.and_then(|id| reserved_bed(world, i, id, dest_cell));
    let reached = if stage == 0 {
        (world.citizens[j].cell_pos() - start).abs().max_element() <= 1
    } else if let Some(fi) = bed {
        world.installation_stands(&world.furniture[fi]).contains(&start)
    } else {
        bed_id.is_none() && start == dest_cell && shelter::usable(world, start, i, j)
    };
    if !reached {
        reroute_rescue(world, i);
        return;
    }
    let target = if stage == 0 { world.citizens[j].pos } else { dest_cell.as_vec3() + glam::vec3(0.5, 0.0, 0.5) };
    let delta = target - world.citizens[i].pos;
    if delta.x.abs() + delta.z.abs() > 0.01 { world.citizens[i].yaw = delta.x.atan2(delta.z); }
    let anim = if stage == 0 { AnimState::CarryPickup } else { AnimState::CarryPutdown };
    if world.citizens[i].anim_state != anim { world.citizens[i].set_anim(anim, true); }
    if remaining > dt {
        if let CitizenTask::Rescue { remaining, .. } = &mut world.citizens[i].task { *remaining -= dt; }
        return;
    }
    if stage == 0 {
        if !carry(world, i, j, bed_id) { interrupt_citizen_task(world, i, false); }
        return;
    }
    let first_rescue = !world.citizens[j].recuperating_on_ground;
    if let Some(fi) = bed {
        let f = &mut world.furniture[fi];
        f.occupant_citizen = Some(target_citizen_id);
        world.citizens[j].pos = f.mounted_position(&world.resources);
        world.citizens[j].yaw = f.yaw;
        world.citizens[j].set_anim(AnimState::SleepFlat, false);
    } else {
        world.citizens[j].pos = dest_cell.as_vec3() + glam::vec3(0.5, 0.0, 0.5);
        world.citizens[j].set_anim(AnimState::Incapacitated, false);
    }
    let transfer = bed.is_none() && world.town(world.citizens[j].owner).auto_rescue;
    let p = &mut world.citizens[j];
    p.rescue_reserved_by = None;
    p.recuperating_on_ground = bed.is_none();
    p.rescue_requested = transfer;
    super::recovery::finish_alert(world, target_citizen_id);
    world.citizens[i].task = CitizenTask::Idle;
    world.citizens[i].set_anim(AnimState::Idle, true);
    world.citizens[i].idle_timer = 0.2;
    if first_rescue { super::recovery::begin_recuperation(world, j); }
    if bed.is_some() && world.citizens[j].guts < world.resources.max_guts() {
        world.commit_medic_request(j);
    }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}
