use glam::IVec3;
mod engineer;
pub(crate) use engineer::{step_engineer_repair_siege, try_dispatch_engineer_repair};
mod meal;
pub(crate) use meal::{food_rating, take_physical_portion, try_begin_eat};
mod spoilage;
pub(crate) use spoilage::spoil_food;
mod serving;
pub(crate) use serving::{finish_seek_food, interrupt_meal, reroute_meal};
mod medicine;
mod aid;
pub(crate) use aid::dispatch_urgent_care;
mod rescue;
pub(crate) use rescue::{try_dispatch_rescue, request_rescue, step_citizen_rescue, reroute_rescue, interrupt_rescue};
mod recovery;
pub(crate) use recovery::{collapse, step_downed, restore_guts, evacuate_patient, stop_assistance};
pub(crate) use medicine::{step_medication, try_dispatch_medic, reroute_medic};

use crate::building::PlacedFurniture;
use crate::ecology::BulletinKind;
use crate::entity::{AnimState, CitizenTask};
use crate::pathfinder::find_path_to_any;
use crate::scheduler::interrupt_citizen_task;
use crate::survival::BubbleKind;
use crate::world::GameWorld;

//就寝或救援前放下工作中的物品。
pub(crate) fn drop_held_item_now(world: &mut GameWorld, i: usize) {
    if matches!(world.citizens[i].task, CitizenTask::FarmWork { .. } | CitizenTask::DropHarvest { .. }) {
        crate::farming::harvest::put_down(world, i);
    }
    let cell = world.citizens[i].cell_pos();
    if let Some(item) = world.citizens[i].take_hand_cargo() {
        crate::scheduler::drop_carried_for(world, cell, item, Some(world.citizens[i].hand_owner()));
    }
    if let Some(key) = world.citizens[i].carrying_reserve.take() {
        let owner = world.citizens[i].work_player();
        *world.reserve_entry(owner, &key) += 1;
    }
}

//结算后只等出口，不再进食或反复恢复体力。可离开时才把床椅交给下一位。
pub(crate) fn finish_personal_activity(world: &mut GameWorld, i: usize) {
    let task = world.citizens[i].task;
    let cid = world.citizens[i].id;
    if let CitizenTask::Sleep { bed_id, approach, .. } = task {
        crate::world_gameplay::sleep::finish(world, i);
        if bed_id.is_some() && approach.is_none() {
            release_citizen_personal_locks(world, cid);
        }
    }
    if let Some((furniture_id, approach)) = task.mounted_at() {
        if !world.leave_furniture(i) {
            if !matches!(task, CitizenTask::AwaitExit { .. }) {
                let c = &mut world.citizens[i];
                c.task = CitizenTask::AwaitExit { furniture_id, approach };
                let posture = if matches!(task, CitizenTask::Eat { .. }) { AnimState::SitChair } else { AnimState::SleepFlat };
                c.set_anim(posture, true);
                world.rev_world_state = world.rev_world_state.wrapping_add(1);
            }
            return;
        }
        if let Some(f) = world.furniture.iter_mut().find(|f| f.id == furniture_id && f.occupant_citizen == Some(cid)) {
            f.occupant_citizen = None;
        }
    }
    //借调期间先按本城归属放下剩余的整件食物，再恢复雇主的搬运任务。
    if world.citizens[i].working_for.is_some() && world.citizens[i].carrying.is_some() {
        drop_held_item_now(world, i);
    }
    let c = &mut world.citizens[i];
    c.task = CitizenTask::Idle;
    c.idle_timer = 0.0;
    c.set_anim(if c.carrying.is_some() { AnimState::CarryIdle } else { AnimState::Idle }, false);
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//家具收起、搬迁或整栋拆除时，一次改派使用相关家具和箱柜的居民。
pub(crate) fn redirect_furniture_users(world: &mut GameWorld, affected: impl Fn(u32) -> bool) {
    use crate::work_supplies::Source;
    crate::work_supplies::reconcile_pickups(world, &affected);
    for i in 0..world.citizens.len() {
        if world.citizens[i].is_incapacitated() { continue; }
        match world.citizens[i].task {
            CitizenTask::SeekBed { bed_id, .. } if affected(bed_id) => reroute_bed(world, i),
            CitizenTask::Rescue { bed_id: Some(id), .. } if affected(id) => reroute_rescue(world, i),
            CitizenTask::Sleep { bed_id: Some(id), .. }
            | CitizenTask::AwaitExit { furniture_id: id, .. } if affected(id) => finish_personal_activity(world, i),
            CitizenTask::HealPatient { bed_id: Some(id), .. } if affected(id) => {
                medicine::end_visit(world, i);
            }
            CitizenTask::HealPatient { pickup: Some(p), .. }
                if matches!(p.source, Source::Container(id, _) if affected(id)) => reroute_medic(world, i),
            CitizenTask::Eat { chair_id: Some(id), .. } if affected(id) => crate::world_gameplay::dining::reseat(world, i),
            CitizenTask::SeekFood { container: Some((id, _)), .. } if affected(id) => reroute_meal(world, i),
            CitizenTask::CollectTool(p) if matches!(p.source, Source::Container(id, _) if affected(id)) => {
                world.reroute_promotion(i);
            }
            CitizenTask::ModWork { activity, .. } if activity.station.is_some_and(&affected)
                || activity.box_pickup().is_some_and(|(id, _, _)| affected(id)) => {
                interrupt_citizen_task(world, i, false);
            }
            CitizenTask::CollectGear(p) if p.box_pickup().is_some_and(|(id, _, _)| affected(id)) => {
                interrupt_citizen_task(world, i, false);
            }
            CitizenTask::AnimalWork(work) if work.box_pickup().is_some_and(|(id, _, _)| affected(id)) => {
                interrupt_citizen_task(world, i, false);
            }
            _ => {}
        }
    }
}

//睡觉和救援优先本人专床，主动就医按原版休养动作寻找最近的可用床，并返回到床边的精确路径。
fn available_bed(world: &GameWorld, start: IVec3, user: usize, for_injury: bool) -> Option<(u32, IVec3, Vec<IVec3>)> {
    let c = &world.citizens[user];
    //预先收集待搬迁的床位编号，避免逐床扫描所有家具。
    let relocating: std::collections::HashSet<_> = world.furniture.iter().filter_map(|bp| match bp.delivery {
        crate::installation::Delivery::Relocating(id) if !bp.built => Some(id),
        _ => None,
    }).collect();
    let mut candidates = Vec::new();
    for f in &world.furniture {
        if !f.built || f.should_restock || f.owner != c.owner || f.occupant_citizen.is_some() || !f.is_bed
            || f.reserved_by.is_some() || f.for_travelers || world.traveler_has_bed(f.id) || world.dismantling_fixture(f)
            || relocating.contains(&f.id)
        {
            continue;
        }
        let priority = match f.owner_citizen {
            _ if for_injury => 0,
            Some(id) if id == c.id => 0,
            None => 1,
            Some(_) if c.is_incapacitated() => 2,
            _ => continue,
        };
        candidates.push((priority, f.pos.distance_squared(c.pos), f.id, f));
    }
    //按床位优先级、距离与床位编号排序，确保平局结果稳定。
    candidates.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    for (_, _, _, f) in candidates {
        let stands = world.installation_stands(f);
        if !world.topology.any_connected(start, &stands) {
            continue;
        }
        if let Some(path) = find_path_to_any(&world.terrain, start, &stands) {
            return Some((f.id, f.cell, path));
        }
    }
    None
}

//重新选床时沿用接诊记录，不让在途伤员因一次封路丢掉排队顺序。
pub(crate) fn reroute_bed(world: &mut GameWorld, i: usize) {
    let c = &world.citizens[i];
    let CitizenTask::SeekBed { bed_id, for_injury, .. } = c.task else { return };
    if for_injury && (c.hp >= c.max_hp * world.resources.sleep_rules().stop_resting
        || !world.town(c.owner).medic_requests.contains(&c.id)) {
        interrupt_citizen_task(world, i, false);
        return;
    }
    let (cid, start) = (c.id, c.cell_pos());
    if let Some(old) = world.furniture.iter_mut().find(|f| f.id == bed_id && f.occupant_citizen == Some(cid)) {
        old.occupant_citizen = None;
    }
    world.topology.ensure_fresh(&mut world.terrain);
    if let Some((bed_id, bed_cell, path)) = available_bed(world, start, i, for_injury) {
        world.furniture.iter_mut().find(|f| f.id == bed_id).unwrap().occupant_citizen = Some(cid);
        let c = &mut world.citizens[i];
        c.path = path.into();
        c.task = CitizenTask::SeekBed { bed_id, bed_cell, for_injury };
    } else {
        interrupt_citizen_task(world, i, false);
        if !for_injury && world.citizens[i].effective_sleepiness(&world.resources) >= world.resources.sleep_rules().thresholds.min_sleepiness_to_sleep_on_ground {
            crate::world_gameplay::sleep::begin(world, i, None, false);
        }
    }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//先确认床位路径，再释放工作预约与手中货物，避免找不到床时反复放弃工作。
pub(crate) fn try_begin_sleep(world: &mut GameWorld, i: usize, for_injury: bool) -> bool {
    if for_injury {
        if medicine::try_self_heal(world, i) {
            return true;
        }
        if !world.can_request_medic(i) { return false; }
    }
    let sleep = &world.resources.sleep_rules().thresholds;
    let cid = world.citizens[i].id;
    let start = world.citizens[i].cell_pos();
    if let Some((bed_id, bed_cell, path)) = available_bed(world, start, i, for_injury) {
        interrupt_citizen_task(world, i, false);
        drop_held_item_now(world, i);
        world.furniture.iter_mut().find(|f| f.id == bed_id).unwrap().occupant_citizen = Some(cid);
        if for_injury { world.commit_medic_request(i); }
        world.citizens[i].path = path.into();
        world.citizens[i].task = CitizenTask::SeekBed { bed_id, bed_cell, for_injury };
    } else if !for_injury && world.citizens[i].effective_sleepiness(&world.resources) >= sleep.min_sleepiness_to_sleep_on_ground {
        interrupt_citizen_task(world, i, false);
        drop_held_item_now(world, i);
        crate::world_gameplay::sleep::begin(world, i, None, false);
    } else {
        return false;
    }
    if !for_injury { world.citizens[i].bubble = Some((BubbleKind::Sleepy, 3.0)); }
    true
}

//释放居民预约的床位、座位和救援对象。
pub(crate) fn release_citizen_personal_locks(world: &mut GameWorld, cid: u32) {
    for town in &mut world.towns {
        town.medic_requests.retain(|id| *id != cid);
    }
    for f in &mut world.furniture {
        if f.occupant_citizen == Some(cid) {
            f.occupant_citizen = None;
        }
    }
    for c in &mut world.citizens {
        if c.rescue_reserved_by == Some(cid) {
            c.rescue_reserved_by = None;
        }
    }
}

//实际躺上病床后才可接受治疗，前往病床的预约不计入休养。
pub(crate) fn recovery_bed(world: &GameWorld, i: usize) -> Option<&PlacedFurniture> {
    let patient = &world.citizens[i];
    world.furniture.iter().find(|f| resting_on_bed(world, patient, f))
}

//接诊名单与救援交接核对同一张床的占用和病人的实际位置。
fn resting_on_bed(world: &GameWorld, patient: &crate::Citizen, f: &PlacedFurniture) -> bool {
    f.occupant_citizen == Some(patient.id)
        && f.built && f.owner == patient.owner && !f.for_travelers && f.is_bed
        && patient.pos.distance_squared(f.mounted_position(&world.resources)) < 0.01
}

//居民去世时归还货物与职业工具，安放墓碑并通知本城。
pub(crate) fn handle_citizen_permanent_death(world: &mut GameWorld, dead_idx: usize) {
    recovery::stop_assistance(world, dead_idx);
    if world.citizens[dead_idx].job == crate::JobId::Shepherd {
        world.release_trailing_animals(dead_idx);
    }
    world.wildlife.searches.remove(&world.citizens[dead_idx].id);
    world.stop_work(dead_idx);
    crate::work_supplies::drop_craft_pack(world, dead_idx);
    world.clear_party_duties(dead_idx);
    world.return_job_tool(dead_idx);
    world.return_personal_gear(dead_idx);
    let dead = world.citizens.remove(dead_idx);
    world.release_unstaffed_batches(dead.owner, dead.job);
    recovery::finish_alert(world, dead.id);
    release_citizen_personal_locks(world, dead.id);
    //归还居民生前使用的专床。
    for f in &mut world.furniture {
        if f.owner_citizen == Some(dead.id) {
            f.owner_citizen = None;
        }
    }
    let cell = dead.cell_pos();
    let tomb_id = world.alloc_entity_id();
    world.spatial.layout.furniture += 1;
    let mut tomb = PlacedFurniture::new(
        tomb_id,
        "stonehearth:decoration:tombstone".to_string(),
        cell,
        dead.yaw,
        true,
        false,
        None,
    );
    tomb.owner = dead.owner;
    world.furniture.push(tomb);
    for i in 0..world.citizens.len() {
        if world.citizens[i].owner == dead.owner {
            world.encounter_subject(i, crate::survival::TalkSubject::Death);
            world.journal_note(i, crate::town::journal::JournalEvent::Death, &dead.name);
            let c = &mut world.citizens[i];
            crate::survival::add_vanilla_thought(c, world.resources.vanilla.as_ref().map(|v| &v.traits_thoughts),
                "stonehearth:thoughts:violence:townmember_died", "悼念离世的同伴", -10, 168.0);
        }
    }
    world.push_bulletin(
        BulletinKind::Alert,
        format!("同伴阵亡：{} 永远离开了城镇", dead.name),
        format!("未能在流血耗尽前获得救治，人们在倒下之处立起了 {} 的墓碑。", dead.name),
        None,
        Vec::new(),
    );
    world.bulletins[0].recipient = Some(dead.owner);
    world.bulletins[0].focus_pos = Some(dead.pos.to_array());
    world.refresh_player_summaries();
}
