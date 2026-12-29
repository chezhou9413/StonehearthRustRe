use crate::{CitizenTask, GameWorld};
use super::{medicine, recovery_bed, rescue};

//急救可以中断普通搬运、就餐和睡眠，正在作战的居民最后调动。
pub(super) fn aid_rank(world: &GameWorld, i: usize, emergency: bool, manual: bool) -> Option<u8> {
    let c = &world.citizens[i];
    if c.is_incapacitated()
        || c.hp <= 0.0 || c.golem.is_some() || world.is_child(c)
        || !manual && matches!(world.current_order(c).0, crate::PartyOrder::Move(_))
        || !emergency && (c.conversation.is_some() || c.carrying.is_some()
            || c.carrying_reserve.is_some() || !c.backpack.is_empty() || c.placing_fixture()
            || world.current_order(c).0 != crate::PartyOrder::None)
        || world.campaigns.titan.snared(c.id)
        || c.buffs.has(crate::buffs::BuffKind::Lightning)
        || world.on_expedition(c)
    {
        return None;
    }
    match c.task {
        CitizenTask::MoveTo if manual => Some(0),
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
        CitizenTask::HaulDeliver { .. } | CitizenTask::HaulLoose { .. } | CitizenTask::PickingUp { .. }
        | CitizenTask::PuttingDown { .. } | CitizenTask::ClearItem { .. } | CitizenTask::DropHarvest { .. }
        | CitizenTask::CollectGear(_) | CitizenTask::CraftHandling(_) | CitizenTask::CraftDelivery(_)
        | CitizenTask::Planter(_) | CitizenTask::Activity(_) | CitizenTask::Alter(_) | CitizenTask::AnimalWork(_)
        | CitizenTask::Fertilize(_) | CitizenTask::ModWork { .. } | CitizenTask::LightFire(_)
        | CitizenTask::TrapPatrol { .. } | CitizenTask::RepairSiege { .. } | CitizenTask::TendPasture { .. }
        | CitizenTask::Dance { .. } | CitizenTask::PetChat { .. }
        | CitizenTask::Pray { .. } | CitizenTask::Celebrate { .. } | CitizenTask::VictoryParty { .. }
            if emergency => Some(2),
        CitizenTask::ConsumeNeed(_) | CitizenTask::SeekFood { .. } | CitizenTask::Eat { .. } if emergency => Some(3),
        CitizenTask::Fight { .. } if emergency => Some(12),
        CitizenTask::SeekBed { for_injury: false, .. } if emergency => Some(4),
        CitizenTask::Sleep { for_injury: false, .. } if emergency => Some(5),
        _ => None,
    }
}

//先抢救倒地且无人护送的居民，再为已卧床的候诊伤员分派本城医护人员。
pub(crate) fn dispatch_care(world: &mut GameWorld, medical: bool) {
    let mut stranded = Vec::new();
    let mut transfers = Vec::new();
    let resting = if medical { medicine::bedside_patients(world) } else { Vec::new() };
    for (j, p) in world.citizens.iter().enumerate() {
        if p.golem.is_some() || !p.is_incapacitated() || p.rescue_reserved_by.is_some() || !p.rescue_requested
            || world.town(p.owner).town_alert { continue; }
        if p.recuperating_on_ground {
            if medical { transfers.push((j, p.guts, p.id)); }
        } else if recovery_bed(world, j).is_none() {
            stranded.push((j, super::recovery::time_left(world, p), p.id));
        }
    }
    if stranded.is_empty() && resting.is_empty() && transfers.is_empty() { return; }
    world.topology.ensure_fresh(&mut world.terrain);
    stranded.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)));
    for (j, _, _) in stranded {
        send_help(world, j, None);
    }
    for (j, bed) in resting {
        send_help(world, j, Some(bed));
    }
    //地面转床按伤员集中分配，避免每个闲工都扫描全城并尝试同一张床。
    if transfers.is_empty() { return; }
    world.sync_rest_fixtures();
    transfers.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)));
    for (j, _, _) in transfers {
        let patient = &world.citizens[j];
        let has_bed = world.spatial.beds.iter().any(|&idx| {
            let f = &world.furniture[idx];
            f.owner == patient.owner && f.occupant_citizen.is_none() && f.reserved_by.is_none()
                && !f.for_travelers && !f.should_restock && !world.traveler_has_bed(f.id) && !world.dismantling_fixture(f)
        });
        if has_bed || rescue::shelter::removing_floor(world, patient.cell_pos()) { send_help(world, j, None); }
    }
}

//手动呼救与定期派工共用候选次序。卧床患者只找在岗医护人员，未安置的伤员先找救援者。
pub(super) fn send_help(world: &mut GameWorld, j: usize, bed: Option<u32>) {
    let patient = &world.citizens[j];
    //警报时打开求救面板不会自动派人，玩家仍可点名救援。
    if bed.is_none() && world.town(patient.owner).town_alert { return; }
    let emergency = bed.is_none() && !patient.recuperating_on_ground;
    let cells = if bed.is_none() { rescue::approach_cells(world, patient.cell_pos()) } else { Vec::new() };
    if bed.is_none() && cells.is_empty() { return; }
    let mut candidates = Vec::new();
    for (i, c) in world.citizens.iter().enumerate() {
        if i == j || c.owner != patient.owner { continue; }
        let Some(rank) = aid_rank(world, i, emergency, false) else { continue };
        if bed.is_some() {
            if world.medic_slots(c) == 0 { continue; }
        } else if !emergency && (rank > 0 || !crate::ai::JobCapabilities::for_citizen(world, c).rescue) {
            continue;
        }
        if bed.is_none() {
            let Some(start) = world.departure_cell(i) else { continue };
            let region = world.topology.region_of(start);
            if region != 0 && !cells.iter().any(|&(_, r)| r == region) { continue; }
        }
        //急救兼顾路程和停工代价，附近的工人可先于远处闲人出发。
        let distance = c.pos.distance(patient.pos);
        let priority = if emergency {
            let ordered = world.current_order(c).0 != crate::PartyOrder::None;
            let cost = if ordered { rank.max(12) } else { rank };
            (0, distance + 3.0 * f32::from(cost))
        } else { (rank, distance) };
        candidates.push((priority.0, priority.1, c.id, i));
    }
    candidates.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut medicines = medicine::Medicines::default();
    for (_, _, _, i) in candidates {
        let assigned = match bed {
            Some(id) => medicine::fetch_medicine(world, i, j, Some(id), &mut medicines),
            None => rescue::send_rescuer(world, i, j, &cells, false),
        };
        if assigned { break; }
    }
}
