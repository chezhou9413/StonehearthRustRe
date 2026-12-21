use sh_assets::i18n as lang;
use glam::IVec3;
mod engineer;
pub(crate) use engineer::{EngineerJobs, step_engineer_repair_siege};
mod meal;
pub(crate) use meal::{food_rating, take_physical_portion, try_begin_eat};
mod spoilage;
pub(crate) use spoilage::spoil_food;
mod serving;
pub(crate) use serving::{finish_seek_food, interrupt_meal, reroute_meal};
mod medicine;
mod aid;
pub(crate) use aid::dispatch_care;
mod rescue;
pub(crate) use rescue::{try_dispatch_rescue, request_rescue, step_citizen_rescue, reroute_rescue, interrupt_rescue};
mod recovery;
pub(crate) use recovery::{collapse, step_downed, restore_guts, evacuate_patient, stop_assistance};
pub(crate) use medicine::{step_medication, try_dispatch_medic, reroute_medic};

use crate::building::PlacedFurniture;
use crate::ecology::BulletinKind;
use crate::entity::{AnimState, CitizenTask};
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
        world.release_fixture(cid, Some(furniture_id));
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

//先按需求排序直达首选目标。首选路线受阻时，所有备选共用一次寻路，同一站位保留优先级最高的目标。
fn needs_path<T: Copy>(world: &GameWorld, start: IVec3, candidates: impl Iterator<Item = (T, Vec<IVec3>)>)
    -> Option<(T, Vec<IVec3>)> {
    let region = world.topology.region_of(start);
    if region == 0 { return None; }
    let mut accessible = candidates.filter_map(|(target, mut stands)| {
        stands.retain(|&p| world.topology.region_of(p) == region);
        (!stands.is_empty()).then_some((target, stands))
    });
    let (first, mut goals) = accessible.next()?;
    if let Some(path) = world.site_path(start, &goals) { return Some((first, path)); }
    goals.clear();
    let mut targets = crate::pathfinder::FastMap::default();
    for (target, stands) in accessible {
        for p in stands {
            if let std::collections::hash_map::Entry::Vacant(entry) = targets.entry(p) {
                entry.insert(target);
                goals.push(p);
            }
        }
    }
    if goals.is_empty() { return None; }
    let path = world.site_path(start, &goals)?;
    let end = path.last().copied().unwrap_or(start);
    Some((targets[&end], path))
}

//护理床留给伤病居民，同类床位按实际距离选取。
fn available_bed(world: &mut GameWorld, start: IVec3, user: usize, for_injury: bool,
    releasing: Option<u32>) -> Option<(u32, IVec3, Vec<IVec3>)> {
    world.sync_rest_fixtures();
    let c = &world.citizens[user];
    let mut candidates = Vec::new();
    for &idx in &world.spatial.beds {
        let f = &world.furniture[idx];
        if f.should_restock || f.owner != c.owner
            || (f.occupant_citizen.is_some() && f.occupant_citizen != releasing)
            || f.reserved_by.is_some() || f.for_travelers || world.traveler_has_bed(f.id) || world.dismantling_fixture(f)
        {
            continue;
        }
        let caring = for_injury || c.is_incapacitated();
        let priority = match f.owner_citizen {
            _ if f.priority_care && caring => 0,
            _ if f.priority_care => continue,
            _ if for_injury && world.resources.sleep_rules().health.special.is_none() => 1,
            Some(id) if id == c.id => 1,
            None => 2,
            Some(_) if caring => 3,
            _ => continue,
        };
        candidates.push((priority, f.pos.distance_squared(c.pos), f.id, f));
    }
    //按床位优先级、距离与床位编号排序，确保平局结果稳定。
    candidates.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
    let beds = candidates.into_iter().map(|(_, _, _, f)| ((f.id, f.cell), world.installation_stands(f)));
    let ((id, cell), path) = needs_path(world, start, beds)?;
    Some((id, cell, path))
}

//选床和中断旧任务可能改变布局，登记时从最新的床椅表定位。
fn reserve_bed(world: &mut GameWorld, id: u32, resident: u32) {
    world.sync_rest_fixtures();
    world.occupy_fixture(world.spatial.rest_fixtures[&id], resident);
}

//重新选床时沿用接诊记录，不让在途伤员因一次封路丢掉排队顺序。
pub(crate) fn reroute_bed(world: &mut GameWorld, i: usize) {
    let c = &world.citizens[i];
    let CitizenTask::SeekBed { bed_id, for_injury, .. } = c.task else { return };
    if for_injury && ((c.hp >= c.max_hp * world.resources.sleep_rules().stop_resting && !c.needs_condition_care(world))
        || !world.town(c.owner).medic_requests.contains(&c.id)) {
        interrupt_citizen_task(world, i, false);
        return;
    }
    let (cid, start) = (c.id, c.cell_pos());
    world.release_fixture(cid, Some(bed_id));
    world.topology.ensure_fresh(&mut world.terrain);
    if let Some((bed_id, bed_cell, path)) = available_bed(world, start, i, for_injury, None) {
        reserve_bed(world, bed_id, cid);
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
    let ground_threshold = world.resources.sleep_rules().thresholds.min_sleepiness_to_sleep_on_ground;
    let cid = world.citizens[i].id;
    let start = world.citizens[i].cell_pos();
    if let Some((bed_id, bed_cell, path)) = available_bed(world, start, i, for_injury, None) {
        interrupt_citizen_task(world, i, false);
        drop_held_item_now(world, i);
        reserve_bed(world, bed_id, cid);
        if for_injury { world.commit_medic_request(i); }
        world.citizens[i].path = path.into();
        world.citizens[i].task = CitizenTask::SeekBed { bed_id, bed_cell, for_injury };
    } else if !for_injury && world.citizens[i].effective_sleepiness(&world.resources) >= ground_threshold {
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
    world.release_fixture(cid, None);
    for c in &mut world.citizens {
        if c.rescue_reserved_by == Some(cid) {
            c.rescue_reserved_by = None;
        }
    }
}

//实际躺上病床后才可接受治疗，前往病床的预约不计入休养。
pub(crate) fn recovery_bed(world: &GameWorld, i: usize) -> Option<&PlacedFurniture> {
    let patient = &world.citizens[i];
    let &idx = world.spatial.occupied_fixtures.get(&patient.id)?;
    let bed = &world.furniture[idx];
    resting_on_bed(world, patient, bed).then_some(bed)
}

//接诊名单与救援交接核对同一张床的占用和病人的实际位置。
fn resting_on_bed(world: &GameWorld, patient: &crate::Citizen, f: &PlacedFurniture) -> bool {
    f.occupant_citizen == Some(patient.id)
        && f.built && f.owner == patient.owner && !f.for_travelers && f.is_bed
        && patient.pos.distance_squared(f.mounted_position(&world.resources)) < 0.01
}

//只有普通重伤需要在所有治疗结算后复核意志。
#[derive(Clone, Copy)]
pub(crate) enum DeathCause { Injury, Starvation, Forced, Void }

//候选按居民顺序记录，倒序移除后只更新一次居民索引和城镇统计。
pub(crate) fn settle_deaths(world: &mut GameWorld, indices: &[usize], cause: DeathCause) {
    let before = world.citizens.len();
    for &i in indices.iter().rev() {
        if matches!(cause, DeathCause::Injury)
            && (!world.citizens[i].is_incapacitated() || world.citizens[i].guts > 0.0) { continue; }
        permanent_death(world, i, cause);
    }
    if world.citizens.len() != before {
        world.spatial.battle_citizens.rebuild(&world.citizens, |c| c.id);
        world.ledger.mark_dirty();
        world.refresh_player_summaries();
    }
}

//居民去世时归还货物与职业工具，安放墓碑并通知本城。
fn permanent_death(world: &mut GameWorld, dead_idx: usize, cause: DeathCause) {
    world.clear_critical_alert(dead_idx);
    recovery::stop_assistance(world, dead_idx);
    if world.citizens[dead_idx].job == crate::JobId::Shepherd {
        world.release_trailing_animals(dead_idx);
    }
    world.wildlife.searches.remove(&world.citizens[dead_idx].id);
    world.spatial.blocked_meals.remove(&world.citizens[dead_idx].id);
    world.spatial.meal_search_started.remove(&world.citizens[dead_idx].id);
    //虚空下方没有安放墓碑和遗物的地面，交由本城营地接收。
    if matches!(cause, DeathCause::Void) {
        world.citizens[dead_idx].pos = world.player_camp(world.citizens[dead_idx].owner);
    }
    world.stop_work(dead_idx);
    crate::work_supplies::drop_craft_pack(world, dead_idx);
    world.clear_party_duties(dead_idx);
    world.return_job_tool(dead_idx);
    world.return_personal_gear(dead_idx);
    let dead = world.citizens.remove(dead_idx);
    world.town_mut(dead.owner).orders.gear_priorities.remove(&dead.id);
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
                "stonehearth:thoughts:violence:townmember_died", lang::tr("sim.survival_tasks.i_m_paying_tribute_my"), -10, 168.0);
        }
    }
    let reason = match cause {
        DeathCause::Injury => lang::tr("sim.survival_tasks.he_died_serious_injuries_treated"),
        DeathCause::Starvation => lang::tr("sim.survival_tasks.i_t_find_enough_food"),
        DeathCause::Forced => lang::tr("sim.survival_tasks.he_died"),
        DeathCause::Void => lang::tr("sim.survival_tasks.falling_void"),
    };
    world.push_bulletin(
        BulletinKind::Alert,
        lang::message("sim.survival_tasks.he_s_gone_town_forever", &[format_args!("{}", dead.name)]),
        lang::message("sim.survival_tasks.gravestone_erected_here", &[format_args!("{}", dead.name), format_args!("{reason}")]),
        None,
        Vec::new(),
    );
    world.bulletins[0].recipient = Some(dead.owner);
    world.bulletins[0].focus_pos = Some(dead.pos.to_array());
}
