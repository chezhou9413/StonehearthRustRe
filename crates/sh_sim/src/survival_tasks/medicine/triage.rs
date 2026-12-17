use std::collections::HashMap;

use super::{AnimState, Citizen, CitizenTask, GameWorld, needs_treatment, supplies};
use crate::pathfinder::find_path_to_any;
use crate::scheduler::interrupt_citizen_task;
use crate::survival_tasks::resting_on_bed;

//床位只在本轮接诊时有效，实际取药和送达还要复核预约。
struct Patient {
    index: usize,
    bed: u32,
    downed: bool,
    score: f32,
    ticket: usize,
}

//意志与上限按同一比例比较。职业分数取当前王国的前置路线和等级上限。
fn score(world: &GameWorld, patient: &Citizen) -> f32 {
    let rules = world.resources.sleep_rules().rescue.triage;
    let level = world.normalized_job_level(patient);
    if patient.is_incapacitated() && patient.guts >= world.resources.max_guts() * rules.revival_guts_ratio {
        rules.near_revival_base + rules.near_revival_level_weight * level
    } else {
        rules.standard_base + rules.standard_level_weight * level
    }
}

//同一轮只扫描一次在岗人员和床位，登记后尚在走路的居民继续保留名额。
pub(super) fn waiting(world: &GameWorld, owner: u8, urgent_only: bool) -> Vec<(usize, u32)> {
    let requests = &world.town(owner).medic_requests;
    if requests.is_empty() { return Vec::new(); }
    let mut unassigned = HashMap::with_capacity(requests.len());
    for (ticket, &id) in requests.iter().enumerate() {
        unassigned.insert(id, (ticket, None));
    }
    for (i, c) in world.citizens.iter().enumerate() {
        if c.owner != owner { continue; }
        if let CitizenTask::HealPatient { patient_id, .. } = c.task {
            unassigned.remove(&patient_id);
        }
        if let Some((_, index)) = unassigned.get_mut(&c.id)
            && (!urgent_only || c.is_incapacitated()) && c.rescue_reserved_by.is_none() && needs_treatment(world, c) {
            *index = Some(i);
        }
    }
    if unassigned.values().all(|(_, i)| i.is_none()) { return Vec::new(); }
    let mut waiting = Vec::new();
    for bed in &world.furniture {
        let Some(id) = bed.occupant_citizen else { continue };
        let Some(&(ticket, Some(index))) = unassigned.get(&id) else { continue; };
        let patient = &world.citizens[index];
        if !resting_on_bed(world, patient, bed) || bed.should_restock
            || world.fixture_relocating(bed.id) || world.dismantling_fixture(bed) { continue; }
        unassigned.remove(&id);
        waiting.push(Patient {
            index, bed: bed.id, downed: patient.is_incapacitated(), score: score(world, patient), ticket,
        });
    }
    waiting.sort_unstable_by(|a, b| b.downed.cmp(&a.downed)
        .then_with(|| b.score.total_cmp(&a.score)).then(a.ticket.cmp(&b.ticket)));
    waiting.into_iter().map(|p| (p.index, p.bed)).collect()
}

//原病人离床或已经康复时，整份未用过的药可以直接转给下一个符合条件的卧床病人。
fn redirect_dose(world: &mut GameWorld, i: usize) -> bool {
    let c = &world.citizens[i];
    let CitizenTask::HealPatient { pickup: None, .. } = c.task else { return false };
    let Some(kind) = c.carrying else { return false };
    if c.carrying_food.expired(world.tick_count) || world.medic_slots(c) == 0
        || world.town(c.owner).town_alert || world.current_order(c).0 != crate::PartyOrder::None
        || world.campaigns.titan.snared(c.id) || c.buffs.has(crate::buffs::BuffKind::Lightning) {
        return false;
    }
    let start = c.cell_pos();
    for (j, bed_id) in waiting(world, c.owner, false) {
        if i == j || !supplies::effective(world, c, kind, world.citizens[j].is_incapacitated()) { continue; }
        let Some(bed) = super::recovery_bed(world, j).filter(|b| b.id == bed_id) else { continue; };
        let goals = world.installation_stands(bed);
        if !world.topology.any_connected(start, &goals) { continue; }
        let Some(path) = find_path_to_any(&world.terrain, start, &goals) else { continue; };
        let patient_id = world.citizens[j].id;
        let remaining = c.treatment_duration(world, kind);
        let c = &mut world.citizens[i];
        c.path = path.into();
        //换病人重新计算包扎时长，保留已经领取的药品、品质、制作者和保质期。
        c.task = CitizenTask::HealPatient {
            patient_id, bed_id: Some(bed_id), pickup: None, remaining,
        };
        if !c.picking_supply() { c.set_anim(AnimState::CarryIdle, true); }
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
        return true;
    }
    false
}

//未取药时归还预约，已取药但无法转送时按原有实物交接流程放下。
pub(in crate::survival_tasks) fn end_visit(world: &mut GameWorld, i: usize) {
    if !redirect_dose(world, i) { interrupt_citizen_task(world, i, false); }
}
