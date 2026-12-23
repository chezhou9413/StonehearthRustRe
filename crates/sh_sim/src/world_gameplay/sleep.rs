use glam::Vec3;
use sh_assets::vanilla::sleep::SleepRules;

use crate::building::PlacedFurniture;
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::embark::CitizenGender;
use crate::scheduler::interrupt_citizen_task;
use crate::survival_tasks::finish_personal_activity;
use crate::{AnimState, Citizen, CitizenTask, GameWorld};

//休养可临时借用专床，正常就寝仍需核对床主，并排除拆除、搬迁与旅客占用。
fn reserved_for(world: &GameWorld, bed: &PlacedFurniture, c: &Citizen, for_injury: bool) -> bool {
    bed.built && bed.is_bed && !bed.should_restock && !bed.for_travelers && bed.owner == c.owner
        && bed.reserved_by.is_none()
        && bed.occupant_citizen == Some(c.id)
        && !world.traveler_has_bed(bed.id)
        && !world.dismantling_fixture(bed)
        && (for_injury || (!bed.priority_care && bed.owner_citizen.is_none_or(|id| id == c.id)))
}

//记录下床落脚点，养伤直接上床，只有睡觉才采样房间和室友。
fn mount(world: &mut GameWorld, i: usize, pos: Vec3, yaw: f32) {
    let c = &mut world.citizens[i];
    let stand = c.cell_pos();
    if let CitizenTask::Sleep { approach, .. } = &mut c.task { *approach = Some(stand); }
    if c.task.resting_from_injury() {
        c.pos = pos;
        c.yaw = yaw;
    } else {
        super::space::start_sleep(world, i, pos, yaw);
    }
    world.citizens[i].set_anim(AnimState::GoToSleep, true);
    //前往床位时已占接诊名额，实际躺下后才通知医护人员出发。
    let c = &world.citizens[i];
    if world.town(c.owner).medic_requests.contains(&c.id) {
        world.request_medics(c.owner);
    } else if c.hp < c.max_hp * world.resources.sleep_rules().rest_when_injured || c.needs_condition_care(world) {
        world.commit_medic_request(i);
    }
}

//按出发时的计划区分就寝和就医。伤员抵达时再次核对接诊名额。
pub(crate) fn begin(world: &mut GameWorld, i: usize, bed_id: Option<u32>, for_injury: bool) {
    if bed_id.is_some() { world.sync_rest_fixtures(); }
    let c = &world.citizens[i];
    let rules = world.resources.sleep_rules();
    let bed = bed_id.and_then(|id| world.spatial.rest_fixtures.get(&id))
        .map(|&fi| &world.furniture[fi]).filter(|bed| reserved_for(world, bed, c, for_injury)
            && world.installation_stands(bed).contains(&c.cell_pos()));
    let in_bed = bed_id.is_some();
    if in_bed && bed.is_none() {
        crate::survival_tasks::reroute_bed(world, i);
        return;
    }
    if for_injury && (!in_bed || (c.hp >= c.max_hp * rules.stop_resting && !c.needs_condition_care(world))
        || !world.town(c.owner).medic_requests.contains(&c.id)) {
        interrupt_citizen_task(world, i, false);
        return;
    }
    let duration = if for_injury {
        rules.injury[usize::from(c.gender == CitizenGender::Female)]
    } else {
        rules.duration_hours(c.diligence(world), in_bed) * SIM_SECONDS_PER_HOUR
    };
    let mount_point = bed.filter(|_| for_injury).map(|f| (f.mounted_position(&world.resources), f.yaw));
    let c = &mut world.citizens[i];
    c.task = CitizenTask::Sleep {
        in_bed, bed_id, approach: None, remaining: duration, total_duration: duration, for_injury,
    };
    if let Some((pos, yaw)) = mount_point {
        mount(world, i, pos, yaw);
    } else {
        c.set_anim(AnimState::Yawn, true);
    }
}

//上床后核对床位与躺卧姿态，地铺要先从站姿躺下。未睡满就离开时按实际经过时间结算。
pub(super) fn step(world: &mut GameWorld, i: usize, dt: f32, rules: &SleepRules) {
    world.sync_rest_fixtures();
    let c = &world.citizens[i];
    let CitizenTask::Sleep { in_bed, bed_id, approach, for_injury, .. } = c.task else { return };
    let bed = if in_bed {
        bed_id.and_then(|id| world.spatial.rest_fixtures.get(&id)).map(|&fi| &world.furniture[fi])
    } else {
        None
    };
    if in_bed {
        let Some(f) = bed.filter(|f| reserved_for(world, f, c, for_injury)) else {
            finish_personal_activity(world, i);
            return;
        };
        let pose_ok = if approach.is_some() {
            c.anim_state != AnimState::Yawn
                && c.pos.distance_squared(f.mounted_position(&world.resources)) <= 0.01
                && (f.yaw - c.yaw).cos() >= 0.99
        } else {
            c.anim_state == AnimState::Yawn && world.installation_stands(f).contains(&c.cell_pos())
        };
        if !pose_ok {
            finish_personal_activity(world, i);
            return;
        }
    } else if !world.terrain.is_dry_stand(c.cell_pos()) {
        //涨水或地面被挖掉时立即起身，按已睡时长结算。
        finish_personal_activity(world, i);
        return;
    }
    let gender = usize::from(c.gender == CitizenGender::Female);
    match c.anim_state {
        AnimState::Yawn => {
            if c.anim_time < rules.yawn[gender] { return; }
            if let Some(f) = bed {
                let (pos, yaw) = (f.mounted_position(&world.resources), f.yaw);
                mount(world, i, pos, yaw);
            } else {
                world.citizens[i].set_anim(AnimState::LieDown, true);
            }
            return;
        }
        AnimState::GoToSleep if c.anim_time < rules.bed[gender] && for_injury => return,
        AnimState::GoToSleep if c.anim_time < rules.bed[gender] => {}
        AnimState::LieDown if c.anim_time < rules.ground[gender] => return,
        AnimState::GoToSleep | AnimState::LieDown => world.citizens[i].set_anim(AnimState::Sleep, true),
        AnimState::Sleep => {}
        _ => {
            finish_personal_activity(world, i);
            return;
        }
    }
    //卧床的意志力加成由自然恢复统一结算。
    let needs_care = world.citizens[i].needs_condition_care(world);
    let c = &mut world.citizens[i];
    if in_bed && needs_care && c.buffs.medical_rest_until == 0 {
        let hours = rules.health.special.as_ref().unwrap().rest_hours;
        c.buffs.medical_rest_until = world.tick_count + crate::medicine::ticks(hours);
    }
    if let CitizenTask::Sleep { remaining, total_duration, .. } = &mut c.task {
        *remaining -= dt;
        if *remaining > 0.0 { return; }
        //伤员达到康复比例后播完当前一轮休养动作再下床。
        if for_injury && (c.hp < c.max_hp * rules.stop_resting || needs_care) {
            *remaining += *total_duration;
            return;
        }
    }
    //睡满后仍在接受治疗时留在原床，保留床边预约和已领出的药品。
    if !for_injury && in_bed && (needs_care || (c.hp < c.max_hp * rules.stop_resting
        && (c.hp < c.max_hp * rules.rest_when_injured || world.towns[c.owner as usize].medic_requests.contains(&c.id)))) {
        super::space::finish_sleep(world, i, bed_id, 1.0);
        let duration = rules.injury[gender];
        let c = &mut world.citizens[i];
        c.task = CitizenTask::Sleep {
            in_bed, bed_id, approach, remaining: duration, total_duration: duration, for_injury: true,
        };
        c.set_anim(AnimState::Sleep, true);
        world.commit_medic_request(i);
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
        return;
    }
    finish_personal_activity(world, i);
}

//正常醒来和被叫醒都只结算实际睡过的时间，哈欠阶段中断不会记入日记。
pub(crate) fn finish(world: &mut GameWorld, i: usize) {
    let c = &world.citizens[i];
    let CitizenTask::Sleep { bed_id, remaining, total_duration, for_injury, .. } = c.task else { return };
    //即使床边暂时没有出口，已完成的休养也不占接诊名额。
    let (owner, id) = (c.owner, c.id);
    if world.town(owner).medic_requests.contains(&id) {
        world.towns[owner as usize].medic_requests.retain(|&patient| patient != id);
        crate::survival_tasks::stop_assistance(world, i);
    }
    if !for_injury && total_duration > 0.0 && remaining < total_duration {
        let ratio = (1.0 - remaining / total_duration).clamp(0.0, 1.0);
        super::space::finish_sleep(world, i, bed_id, ratio);
    }
}
