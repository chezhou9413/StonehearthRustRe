use crate::scheduler::interrupt_citizen_task;
use crate::{CitizenTask, GameWorld};
use super::super::{aid, recovery, recovery_bed};

//两段路线都能走通才暂停原工作，未派成时保留旧路径、原料和工位。
pub(in crate::survival_tasks) fn send_rescuer(world: &mut GameWorld, i: usize, j: usize, cells: &[(glam::IVec3, u32)], manual: bool) -> bool {
    //先从实际下床格试算路线，床身有碰撞，不能拿躺卧位置作为寻路起点。
    let Some(start) = world.departure_cell(i) else { return false; };
    let Some(path) = super::approach_path(world, world.citizens[i].owner, start, cells) else { return false };
    let approach = path.last().copied().unwrap_or(start);
    let Some((bed_id, dest_cell, _)) = super::destination(world, i, j, approach) else { return false };
    let target_citizen_id = world.citizens[j].id;
    let rescuer_id = world.citizens[i].id;
    let remaining = world.resources.sleep_rules().rescue.pickup_seconds;
    //手动换人要等新路线确认后才撤回原人选，已经背起的伤员不能换手。
    if let Some(previous) = world.citizens[j].rescue_reserved_by {
        let Some(k) = world.citizen_index_if(previous, |c| matches!(c.task,
            CitizenTask::Rescue { target_citizen_id: id, stage: 0, .. } if id == target_citizen_id))
            else { return false };
        interrupt_citizen_task(world, k, false);
    }
    world.stop_work(i);
    world.citizens[i].melee.cancel();
    world.citizens[j].rescue_reserved_by = Some(rescuer_id);
    if let Some(id) = bed_id { super::super::reserve_bed(world, id, rescuer_id); }
    world.citizens[i].path = path.into();
    world.citizens[i].task = CitizenTask::Rescue {
        target_citizen_id, manual, stage: 0, bed_id, dest_cell, remaining,
    };
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    true
}

impl GameWorld {
    //面板和房主用同一套规则筛选可中断当前工作的本城同伴。
    pub fn can_assign_rescuer(&self, owner: u8, i: usize) -> bool {
        self.citizens[i].owner == owner && aid::aid_rank(self, i, true, true).is_some()
    }
}

//手动指派会立即尝试接人，失败时保留原救援者或继续自动求救。
pub(crate) fn request(world: &mut GameWorld, owner: u8, id: u32, requested: bool, rescuer_id: Option<u32>) {
    let Some(j) = world.owned_citizen_index(owner, id) else { return };
    let p = &world.citizens[j];
    if p.golem.is_some() || !p.is_incapacitated() || recovery_bed(world, j).is_some() { return; }
    let rescuer = p.rescue_reserved_by;
    world.citizens[j].rescue_requested = requested;
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    if let Some(alert) = world.bulletins.iter_mut()
        .find(|b| b.is_alert() && b.zoom_to_citizen == Some(id) && b.ref_id == Some(id)) {
        alert.message = recovery::rescue_message(requested);
    }
    if !requested {
        if let Some(cid) = rescuer && let Some(i) = world.citizen_index_if(cid, |r| matches!(r.task, CitizenTask::Rescue { target_citizen_id, .. } if target_citizen_id == id)) {
            interrupt_citizen_task(world, i, false);
        }
        return;
    }
    world.topology.ensure_fresh(&mut world.terrain);
    if let Some(cid) = rescuer_id {
        if rescuer == Some(cid) || world.citizens[j].anim_state == crate::AnimState::Carried { return; }
        let cells = super::approach_cells(world, world.citizens[j].cell_pos());
        if let Some(i) = world.owned_citizen_index(owner, cid)
            && world.can_assign_rescuer(owner, i) && send_rescuer(world, i, j, &cells, true) { return; }
        world.push_bulletin_for(owner, crate::BulletinKind::Info,
            "i18n(sim.survival_tasks.assignment_failed)".into(),
            "i18n(sim.survival_tasks.check_rescuer_path)".into(), None, Vec::new());
    }
    if rescuer.is_none() { aid::send_help(world, j, None); }
}
