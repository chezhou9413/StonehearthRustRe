use crate::{CitizenTask, GameWorld};
use super::{medicine, recovery_bed, rescue};

//优先清醒的同伴。只有尚未获救的伤员能叫醒普通睡眠中的居民。
pub(super) fn aid_rank(world: &GameWorld, i: usize, emergency: bool) -> Option<u8> {
    let c = &world.citizens[i];
    if c.is_incapacitated()
        || c.conversation.is_some()
        || c.carrying.is_some()
        || c.carrying_reserve.is_some()
        || !c.backpack.is_empty()
        || c.placing_fixture()
        || world.current_order(c).0 != crate::PartyOrder::None
        || world.campaigns.titan.snared(c.id)
        || c.buffs.has(crate::buffs::BuffKind::Lightning)
        || world.on_expedition(c)
    {
        return None;
    }
    match c.task {
        CitizenTask::Idle | CitizenTask::AdmireFire { .. } if c.path.is_empty() => Some(0),
        CitizenTask::Idle | CitizenTask::AdmireFire { .. } if emergency => Some(1),
        CitizenTask::HaulPickup { .. }
        | CitizenTask::PatrolDuty { .. }
        | CitizenTask::MineWork { .. }
        | CitizenTask::BuildWork { .. } => Some(1),
        CitizenTask::WorkSupply(trip) => Some(if trip.is_building() { 1 } else { 2 }),
        CitizenTask::FarmWork { plot_idx, .. }
            if world.farm_plots.get(plot_idx).is_some_and(|p| crate::farming::work::urgent(world, p)) => Some(3),
        CitizenTask::Harvest { .. }
        | CitizenTask::ClericCare { casting: false, .. }
        | CitizenTask::FarmWork { .. }
        | CitizenTask::CraftWork { .. } => Some(2),
        CitizenTask::ConsumeNeed(_) if emergency => Some(3),
        CitizenTask::SeekBed { for_injury: false, .. } if emergency => Some(4),
        CitizenTask::Sleep { for_injury: false, .. } if emergency => Some(5),
        _ => None,
    }
}


//按危急程度检查无人护送的伤员。营地里已经休养的居民等空闲人手转床。
pub(crate) fn dispatch_urgent_care(world: &mut GameWorld) {
    let mut stranded = Vec::new();
    let resting = medicine::urgent_patients(world);
    for (j, p) in world.citizens.iter().enumerate() {
        if !p.is_incapacitated() || p.rescue_reserved_by.is_some() { continue; }
        if p.rescue_requested && !p.recuperating_on_ground && recovery_bed(world, j).is_none() {
            stranded.push((j, super::recovery::time_left(world, p), p.id));
        }
    }
    if stranded.is_empty() && resting.is_empty() { return; }
    world.topology.ensure_fresh(&mut world.terrain);
    stranded.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)));
    for (j, _, _) in stranded {
        send_help(world, j, None);
    }
    for (j, bed) in resting {
        send_help(world, j, Some(bed));
    }
}

//手动呼救与定期派工共用候选次序。卧床患者只找在岗医护人员，未安置的伤员先找救援者。
pub(super) fn send_help(world: &mut GameWorld, j: usize, bed: Option<u32>) {
    let patient = &world.citizens[j];
    let emergency = bed.is_none() && !patient.recuperating_on_ground;
    let mut candidates = Vec::new();
    for (i, c) in world.citizens.iter().enumerate() {
        if i == j || c.owner != patient.owner { continue; }
        let Some(rank) = aid_rank(world, i, emergency) else { continue };
        if bed.is_some() {
            if world.medic_slots(c) == 0 { continue; }
        } else if (rank > 0 && patient.recuperating_on_ground)
            || !crate::ai::JobCapabilities::for_citizen(world, c).rescue { continue; }
        let distance = c.pos.distance_squared(patient.pos);
        candidates.push((rank, distance, c.id, i));
    }
    candidates.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut medicines = medicine::Medicines::default();
    for (_, _, _, i) in candidates {
        let assigned = match bed {
            Some(id) => medicine::fetch_medicine(world, i, j, Some(id), &mut medicines),
            None => rescue::send_rescuer(world, i, j),
        };
        if assigned { break; }
    }
}
