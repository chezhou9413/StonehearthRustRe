mod assign;
pub(super) mod shelter;

use glam::IVec3;
use crate::{AnimState, CitizenTask, GameWorld};
use crate::scheduler::interrupt_citizen_task;

pub(crate) use assign::request as request_rescue;
pub(super) use assign::send_rescuer;

//同列上下可以从梯子接人，斜角需要至少一侧开口，不能隔着封闭墙角救人。
fn can_pick_up(world: &GameWorld, stand: IVec3, patient: IVec3) -> bool {
    let t = &world.terrain;
    let delta = (stand - patient).abs();
    if delta.max_element() > 1 || !t.is_walkable(stand.x, stand.y, stand.z) { return false; }
    let y = stand.y.max(patient.y);
    crate::nav::topology::can_step_between(t, stand, patient)
        && (delta.x == 0 || delta.z == 0 || !t.is_blocked(stand.x, y, patient.z)
            || !t.is_blocked(patient.x, y, stand.z))
}

//按实际楼层搜索所有接人站位，矿道和多层建筑不投影到地表。
pub(super) fn approach_cells(world: &GameWorld, patient: IVec3) -> Vec<(IVec3, u32)> {
    let mut goals = Vec::new();
    for dy in [0, 1, -1] {
        for dz in -1..=1 {
            for dx in -1..=1 {
                let stand = patient + IVec3::new(dx, dy, dz);
                if can_pick_up(world, stand, patient) {
                    goals.push((stand, world.topology.region_of(stand)));
                }
            }
        }
    }
    goals
}

//同一伤员的候选站位只计算一次，工人只寻向自己能到达的那一组。
fn approach_path(world: &GameWorld, owner: u8, start: IVec3, cells: &[(IVec3, u32)]) -> Option<Vec<IVec3>> {
    let region = world.topology.region_of(start);
    let goals: Vec<_> = cells.iter().filter_map(|&(p, r)| (region == 0 || region == r).then_some(p)).collect();
    world.site_path(owner, start, &goals)
}

//优先专床和公床，紧急时借用空床。已经在营地休养的人只在有床时搬动。
fn destination(world: &mut GameWorld, i: usize, j: usize, start: IVec3) -> Option<(Option<u32>, IVec3, Vec<IVec3>)> {
    //换人时沿用前一位救援者预订的床，叫醒同伴时也可用他即将释放的床。
    let rescuer = &world.citizens[i];
    let releasing = world.citizens[j].rescue_reserved_by.or_else(||
        matches!(rescuer.task, CitizenTask::SeekBed { .. } | CitizenTask::Sleep { .. }).then_some(rescuer.id));
    if let Some((id, cell, path)) = super::available_bed(world, start, j, false, releasing) {
        return Some((Some(id), cell, path));
    }
    if world.citizens[j].recuperating_on_ground
        && !shelter::removing_floor(world, world.citizens[j].cell_pos()) { return None; }
    shelter::find(world, start, i, j).map(|(cell, path)| (None, cell, path))
}

//确认救援者仍持有此人的预约，防止取消后接走已经康复的居民。
fn patient(world: &GameWorld, i: usize, id: u32) -> Option<usize> {
    let c = &world.citizens[i];
    world.citizen_index_if(id, |p| p.owner == c.owner && p.is_incapacitated()
        && p.rescue_reserved_by == Some(c.id))
}

//检查预订床位是否仍可交接。搬运途中可能有人修改房屋或发起拆除。
fn reserved_bed(world: &mut GameWorld, i: usize, id: u32, cell: IVec3) -> Option<usize> {
    world.sync_rest_fixtures();
    let c = &world.citizens[i];
    let &idx = world.spatial.rest_fixtures.get(&id)?;
    let f = &world.furniture[idx];
    (f.cell == cell && f.owner == c.owner
        && f.is_bed && !f.for_travelers && !f.should_restock && f.occupant_citizen == Some(c.id)
        && !world.dismantling_fixture(f)).then_some(idx)
}

//放弃旧床时只撤销自己的预约，不影响已经交接给病人的床。
fn release_bed(world: &mut GameWorld, i: usize, id: Option<u32>) {
    if id.is_some() { world.release_fixture(world.citizens[i].id, id); }
}

//取到伤员后从实际站位出发。换路时重新选床，必要时改送营地。
fn carry(world: &mut GameWorld, i: usize, j: usize, old: Option<u32>) -> bool {
    let start = world.citizens[i].cell_pos();
    release_bed(world, i, old);
    let Some((bed_id, dest_cell, path)) = destination(world, i, j, start) else { return false };
    let (cid, target_citizen_id) = (world.citizens[i].id, world.citizens[j].id);
    if let Some(id) = bed_id { super::reserve_bed(world, id, cid); }
    let (pos, yaw) = (world.citizens[i].pos, world.citizens[i].yaw);
    let p = &mut world.citizens[j];
    //保留此前已获救的标记，营地转床和途中改道不会重复结算首次安置。
    p.pos = pos;
    p.yaw = yaw;
    if p.anim_state != AnimState::Carried {
        p.set_anim(AnimState::Carried, true);
        p.anim_blend = 1.0;
    }
    if matches!(world.citizens[i].anim_state, AnimState::LowerPatient | AnimState::LowerPatientOnBed) {
        world.citizens[i].set_anim(AnimState::CarryIdle, true);
    }
    world.citizens[i].path = path.into();
    world.citizens[i].task = CitizenTask::Rescue {
        target_citizen_id, stage: 1, manual: matches!(world.citizens[i].task, CitizenTask::Rescue { manual: true, .. }), bed_id, dest_cell,
        remaining: world.resources.sleep_rules().rescue.lowering_seconds(bed_id.is_some()),
    };
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    true
}

//封路时仍然尝试到原伤员身边，已接到伤员则从当前站位改送其他落点。
pub(crate) fn reroute_rescue(world: &mut GameWorld, i: usize) {
    let CitizenTask::Rescue { target_citizen_id, stage, manual, bed_id, .. } = world.citizens[i].task else { return };
    world.topology.ensure_fresh(&mut world.terrain);
    if let Some(j) = patient(world, i, target_citizen_id) {
        if stage == 1 {
            if carry(world, i, j, bed_id) { return; }
        } else {
            let start = world.citizens[i].cell_pos();
            release_bed(world, i, bed_id);
            let cells = approach_cells(world, world.citizens[j].cell_pos());
            if let Some(path) = approach_path(world, world.citizens[i].owner, start, &cells)
                && let Some((bed_id, dest_cell, _)) = destination(world, i, j, path.last().copied().unwrap_or(start))
            {
                if let Some(id) = bed_id {
                    let cid = world.citizens[i].id;
                    super::reserve_bed(world, id, cid);
                }
                let remaining = world.resources.sleep_rules().rescue.pickup_seconds;
                if world.citizens[i].anim_state.is_pickup() { world.citizens[i].set_anim(AnimState::Idle, true); }
                world.citizens[i].path = path.into();
                world.citizens[i].task = CitizenTask::Rescue { target_citizen_id, stage, manual, bed_id, dest_cell, remaining };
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

//营地没有空床时优先放在救援者前方，保持正面通道和其他伤员的预约。
fn ground_drop(world: &GameWorld, i: usize, j: usize, start: IVec3) -> IVec3 {
    let quarter = (world.citizens[i].yaw / std::f32::consts::FRAC_PI_2).round() as i32;
    let front = start + [IVec3::Z, IVec3::X, IVec3::NEG_Z, IVec3::NEG_X][quarter.rem_euclid(4) as usize];
    if shelter::usable(world, front, i, j) { front } else { start }
}

//接人和放下各自等待动作完成，抵达后重新检查伤员和安置点。
pub(crate) fn step_citizen_rescue(world: &mut GameWorld, i: usize, dt: f32) {
    let CitizenTask::Rescue { target_citizen_id, stage, bed_id, mut dest_cell, remaining, .. } = world.citizens[i].task
        else { return };
    let Some(j) = patient(world, i, target_citizen_id) else {
        interrupt_citizen_task(world, i, false);
        return;
    };
    let start = world.citizens[i].cell_pos();
    let bed = bed_id.and_then(|id| reserved_bed(world, i, id, dest_cell));
    let reached = if stage == 0 {
        can_pick_up(world, start, world.citizens[j].cell_pos())
    } else if let Some(fi) = bed {
        world.installation_stands(&world.furniture[fi]).contains(&start)
    } else {
        bed_id.is_none() && (start == dest_cell || world.citizens[i].anim_state == AnimState::LowerPatient
            && (dest_cell - start).length_squared() == 1) && shelter::usable(world, dest_cell, i, j)
    };
    if !reached {
        reroute_rescue(world, i);
        return;
    }
    let anim = if stage == 0 {
        crate::work_supplies::carry_animation(world.citizens[j].cell_pos().y - start.y, true)
    } else if bed.is_some() {
        AnimState::LowerPatientOnBed
    } else {
        if world.citizens[i].anim_state != AnimState::LowerPatient {
            dest_cell = ground_drop(world, i, j, start);
            if let CitizenTask::Rescue { dest_cell: reserved, .. } = &mut world.citizens[i].task { *reserved = dest_cell; }
        }
        AnimState::LowerPatient
    };
    let target = if stage == 0 { world.citizens[j].pos } else { dest_cell.as_vec3() + glam::vec3(0.5, 0.0, 0.5) };
    let delta = target - world.citizens[i].pos;
    if delta.x.abs() + delta.z.abs() > 0.01 { world.citizens[i].yaw = delta.x.atan2(delta.z); }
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
        world.occupy_fixture(fi, target_citizen_id);
        let f = &world.furniture[fi];
        world.citizens[j].pos = f.mounted_position(&world.resources);
        world.citizens[j].yaw = f.yaw;
        world.citizens[j].set_anim(AnimState::SleepFlat, true);
    } else {
        world.citizens[j].pos = dest_cell.as_vec3() + glam::vec3(0.5, 0.0, 0.5);
        world.citizens[j].yaw = world.citizens[i].yaw - std::f32::consts::FRAC_PI_2;
        world.citizens[j].set_anim(AnimState::Sleep, true);
    }
    let transfer = bed.is_none() && world.town(world.citizens[j].owner).auto_rescue;
    let p = &mut world.citizens[j];
    p.anim_blend = 1.0;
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
