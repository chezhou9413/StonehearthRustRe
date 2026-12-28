use sh_assets::i18n as lang;
use glam::Vec3;

use crate::building::PlacedFurniture;
use crate::survival::{BubbleKind, add_vanilla_thought};
use crate::{AnimState, Citizen, CitizenTask, GameWorld};
use super::{recovery_bed, release_citizen_personal_locks};

const HOUR: u16 = crate::calendar::TICKS_PER_HOUR as u16;

//重伤通知随玩家命令更新，避免撤销后仍提示救援已经发出。
pub(super) fn rescue_message(requested: bool) -> String {
    if requested {
        lang::tr("sim.survival_tasks.request_help_sent_city")
    } else {
        lang::tr("sim.survival_tasks.click_locate_wounded_use_rescue")
    }.to_owned()
}

//交战和受伤共用倒地流程，同一次倒地只扣一次意志并通知本城。
pub(crate) fn collapse(world: &mut GameWorld, i: usize) {
    if world.citizens[i].is_incapacitated() { return; }
    //伤害结算仍在使用居民下标，先停止活动，等本轮统一收回傀儡。
    if world.citizens[i].golem.is_some() {
        world.stop_work(i);
        world.citizens[i].guts_ticks = 1;
        world.citizens[i].rescue_requested = false;
        return;
    }
    world.record_stat(i, "buffs_gained/incapacitated", 1);
    world.clear_critical_alert(i);
    world.stop_work(i);
    crate::work_supplies::drop_craft_pack(world, i);
    let rules = world.resources.sleep_rules().rescue;
    //天气影响倒地时的首次损失，生存专家只承受一半额外损失。
    let perks = world.job_benefits(&world.citizens[i]);
    let wound_loss = world.citizens[i].conditions(&world.resources).map(|(d, _, n)| d.guts_loss * f32::from(n)).sum::<f32>();
    let food = world.mod_state.resident_effects(&world.resources, &world.citizens[i]).collapse_loss;
    let extra = perks.battle.collapse_loss + wound_loss + food + world.citizens[i].weather_effects().map(|e| e.collapse_loss).sum::<f32>();
    let loss = if perks.survivalist {
        if extra > 0.0 { ((extra + 0.5) / 2.0).floor().max(1.0) } else { rules.survivalist_guts_loss }
    } else if extra != 0.0 {
        (rules.guts_loss_on_collapse + extra).max(1.0)
    } else { rules.guts_loss_on_collapse };
    let c = &mut world.citizens[i];
    //倒地直接移除怒气，已在倒计时的疲惫继续保留。
    c.buffs.active.retain(|b| b.kind != crate::buffs::BuffKind::Furious);
    c.guts_ticks = HOUR;
    c.guts = (c.guts - loss).max(1.0);
    c.rescue_requested = true;
    c.recuperating_on_ground = false;
    c.held_tool = None;
    c.set_anim(AnimState::KnockoutFall, true);
    let (id, owner, job, name) = (c.id, c.owner, c.job, c.name.clone());
    world.release_unstaffed_batches(owner, job);
    world.push_bulletin(crate::BulletinKind::Alert, lang::message("sim.survival_tasks.down", &[format_args!("{name}")]), rescue_message(true),
        Some(id), Vec::new());
    let alert = &mut world.bulletins[0];
    alert.recipient = Some(owner);
    alert.zoom_to_citizen = Some(id);
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//只移除关联这个伤员的求助，保留同一居民的转职和升级通知。
pub(super) fn finish_alert(world: &mut GameWorld, id: u32) {
    world.bulletins.retain(|b| !(b.is_alert() && b.zoom_to_citizen == Some(id) && b.ref_id == Some(id)));
}

//伤员恢复、离开床位或去世时立即通知护送者和草药师，归还未用的药品和空床。
pub(crate) fn stop_assistance(world: &mut GameWorld, i: usize) {
    let patient = world.citizens[i].id;
    for j in 0..world.citizens.len() {
        if j == i { continue; }
        match world.citizens[j].task {
            CitizenTask::Rescue { target_citizen_id, .. } if target_citizen_id == patient =>
                crate::scheduler::interrupt_citizen_task(world, j, false),
            CitizenTask::HealPatient { patient_id, .. } if patient_id == patient =>
                super::medicine::end_visit(world, j),
            _ => {}
        }
    }
}

//只从床的实际外缘起身，尽量避开其他休养中的居民。
fn bedside(world: &GameWorld, i: usize, bed: &PlacedFurniture) -> Option<Vec3> {
    let start = world.citizens[i].cell_pos();
    let cell = world.closest_exit(i, start, world.installation_stands(bed))?;
    Some(cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5))
}

//拆房移床时在可站立的位置继续休养，保留已恢复的意志，下一次救援可改送其他床位。
pub(crate) fn evacuate_patient(world: &mut GameWorld, i: usize, bed: &PlacedFurniture) {
    let stand = bedside(world, i, bed).or_else(|| {
        let p = bed.cell;
        world.terrain.is_walkable(p.x, p.y, p.z).then(|| p.as_vec3() + Vec3::new(0.5, 0.0, 0.5))
    });
    stop_assistance(world, i);
    release_citizen_personal_locks(world, world.citizens[i].id);
    let transfer = world.town(world.citizens[i].owner).auto_rescue;
    let c = &mut world.citizens[i];
    if let Some(pos) = stand { c.pos = pos; }
    c.rescue_requested = transfer;
    c.recuperating_on_ground = true;
    c.set_anim(AnimState::Incapacitated, false);
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//首次安置开始休养，随身装备由伤员保留，醒来即可继续使用。
pub(super) fn begin_recuperation(world: &mut GameWorld, i: usize) {
    world.citizens[i].guts_ticks = HOUR;
    restore_guts(world, i, world.resources.sleep_rules().rescue.guts_on_rescue);
}

//自然休养与治疗共用起身流程。床边被封住时继续卧床，等到有真实出口才释放床位。
pub(crate) fn restore_guts(world: &mut GameWorld, i: usize, amount: f32) {
    let c = &mut world.citizens[i];
    if !c.is_incapacitated() { return; }
    let max_guts = world.resources.max_guts();
    let was_recovered = c.guts >= max_guts;
    c.guts = (c.guts + amount).min(max_guts);
    if c.guts < max_guts { return; }
    let rules = world.resources.sleep_rules().rescue;
    let minimum = if let Some(bed) = recovery_bed(world, i) {
        let Some(exit) = bedside(world, i, bed) else {
            //满意志但下不了床时只保留床位，接诊名额和未用药品让给下一位病人。
            if !was_recovered {
                let (owner, id) = (world.citizens[i].owner, world.citizens[i].id);
                stop_assistance(world, i);
                world.town_mut(owner).medic_requests.retain(|pid| *pid != id);
                world.rev_world_state = world.rev_world_state.wrapping_add(1);
            }
            return;
        };
        world.citizens[i].pos = exit;
        rules.bed_wake_health
    } else if world.citizens[i].recuperating_on_ground {
        rules.ground_wake_health
    } else {
        rules.stabilized_health
    };
    stop_assistance(world, i);
    release_citizen_personal_locks(world, world.citizens[i].id);
    let c = &mut world.citizens[i];
    c.guts_ticks = 0;
    c.rescue_requested = false;
    c.rescue_reserved_by = None;
    c.recuperating_on_ground = false;
    c.hp = c.hp.max((c.max_hp * minimum).ceil()).min(c.max_hp);
    c.bubble = None;
    c.set_anim(AnimState::Idle, false);
    add_vanilla_thought(c, world.resources.thoughts(), "stonehearth:thoughts:violence:saved_from_mortal_wounds", 96.0);
    finish_alert(world, world.citizens[i].id);
    world.equipment_dirty = true;
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//自己的床和临时借用的床按各自规则恢复意志。
fn bed_rate(world: &GameWorld, patient: u32, bed: &PlacedFurniture) -> f32 {
    let rates = &world.resources.sleep_rules().rescue;
    if bed.owner_citizen == Some(patient) { rates.own_bed_guts_per_hour } else { rates.other_bed_guts_per_hour }
}

impl GameWorld {
    //尚未被接起的伤员按当前流失速度估算还能等待多久。
    pub fn rescue_hours_left(&self, c: &crate::Citizen) -> Option<f32> {
        if !c.is_incapacitated() || c.recuperating_on_ground || c.anim_state == AnimState::Carried { return None; }
        let i = self.citizens.index_of(c.id)?;
        if recovery_bed(self, i).is_some() { return None; }
        let hours = time_left(self, c);
        hours.is_finite().then_some(hours)
    }

    //只对已安置的伤员估算自然苏醒时间，护送中暂停恢复，药品加成不计入估算。
    pub fn natural_recovery_hours(&self, c: &crate::Citizen) -> Option<f32> {
        if !c.is_incapacitated() || c.anim_state == AnimState::Carried { return None; }
        let rate = if c.recuperating_on_ground {
            self.resources.sleep_rules().rescue.ground_guts_per_hour
        } else {
            let i = self.citizens.index_of(c.id)?;
            bed_rate(self, c.id, recovery_bed(self, i)?)
        };
        Some(hours_until(c, self.resources.max_guts() - c.guts, rate))
    }
}

//派工和实际结算共用意志流失率，计入捕兽者的生存专长。
fn loss_per_hour(world: &GameWorld, c: &crate::Citizen) -> f32 {
    let rate = world.resources.sleep_rules().rescue.guts_loss_per_hour;
    if world.job_benefits(c).survivalist { rate * world.resources.careers.survivalist_loss_multiplier } else { rate }
}

//首轮只算还没走完的时间，最后不足一轮的意志仍要等到下一次结算。
fn hours_until(c: &Citizen, amount: f32, rate: f32) -> f32 {
    if amount <= 0.0 { return 0.0; }
    if rate == 0.0 { return f32::INFINITY; }
    (amount / rate).ceil() - 1.0 + f32::from(c.guts_ticks) / f32::from(HOUR)
}

//只对仍在等候救援的居民比较剩余时间。
pub(super) fn time_left(world: &GameWorld, c: &crate::Citizen) -> f32 {
    hours_until(c, c.guts, loss_per_hour(world, c))
}

//倒地等候时扣除意志，护送时暂停，安置后按床位归属或营地地面恢复。
pub(crate) fn step_downed(world: &mut GameWorld, i: usize) -> bool {
    world.citizens[i].bubble = Some((BubbleKind::Alert, 1.0));
    let c = &world.citizens[i];
    if let Some(carrier) = c.rescue_reserved_by
        && let Some(r) = world.citizens.by_id(carrier)
        && let CitizenTask::Rescue { target_citizen_id, stage, .. } = r.task
        && target_citizen_id == c.id {
        if stage == 1 {
            world.citizens[i].set_anim(AnimState::Carried, false);
            return false;
        }
        if r.anim_state.is_pickup() { return false; }
    } else if c.rescue_reserved_by.is_some() {
        //护送者已离开或任务已失效，允许下一轮重新派人。
        world.citizens[i].rescue_reserved_by = None;
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }
    let c = &world.citizens[i];
    let due = c.guts_ticks == 1;
    world.citizens[i].guts_ticks = if due { HOUR } else { c.guts_ticks - 1 };
    let c = &world.citizens[i];
    let rules = world.resources.sleep_rules().rescue;
    if let Some(bed) = recovery_bed(world, i) {
        if world.dismantling_fixture(bed) && !world.installation_stands(bed).is_empty() {
            let bed = bed.clone();
            evacuate_patient(world, i, &bed);
            return false;
        }
        let amount = if due { bed_rate(world, c.id, bed) } else { 0.0 };
        let ready = c.guts >= world.resources.max_guts();
        world.citizens[i].yaw = bed.yaw;
        world.citizens[i].set_anim(AnimState::SleepFlat, false);
        //已恢复但床边被封的居民可以在出口畅通时立即起身。
        if due || ready { restore_guts(world, i, amount); }
    } else {
        let c = &mut world.citizens[i];
        if c.recuperating_on_ground {
            c.set_anim(AnimState::Sleep, false);
        } else if c.anim_state != AnimState::KnockoutFall || c.anim_time >= rules.fall_seconds {
            c.set_anim(AnimState::Incapacitated, false);
        }
        if c.recuperating_on_ground {
            if due || c.guts >= world.resources.max_guts() {
                restore_guts(world, i, if due { rules.ground_guts_per_hour } else { 0.0 });
            }
        } else if due {
            let loss = loss_per_hour(world, &world.citizens[i]);
            world.citizens[i].guts -= loss;
            return world.citizens[i].guts <= 0.0;
        }
    }
    false
}
