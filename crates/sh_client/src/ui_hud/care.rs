use sh_assets::i18n::{self as lang, ExpectText as _};
use crate::ui::SelectedTarget;
use sh_sim::{AnimState, Citizen, CitizenTask, GameWorld, JobId};
use sh_sim::work_supplies::PickupTarget;
use sh_sim::world_gameplay::health::Injury;

//头像和人物资料共用实时推导的状态，职业被动不另存为有时限的增益。
pub(crate) fn derived_states<'a>(world: &'a GameWorld, c: &'a Citizen)
    -> Vec<(&'a str, String, f32)> {
    let mut states = Vec::new();
    let resources = &world.resources;
    let h = &resources.sleep_rules().health;
    states.extend(c.conditions(resources).map(|(def, rank, stacks)| {
        (def.icon.as_str(), lang::trf("ui.hud.level_levels", &[format_args!("{}", def.label), format_args!("{rank:.2}"), format_args!("{stacks}")]), 0.0)
    }));
    let icons = &h.icons;
    if world.campaigns.titan.snared(c.id) && let Some(data) = &resources.vanilla {
        let rules = &data.tentacles;
        states.push((rules.snare_icon.as_str(), lang::trf("ui.hud.i_m_stuck_my_tentacles", &[format_args!("{:.0}", rules.tick_hours * 60.0), format_args!("{}", rules.damage)]), 0.0));
    }
    if let Some(injury) = c.injury(resources) {
        let (icon, label) = match injury {
            Injury::Injured => (icons.injured.as_str(), lang::tr("ui.hud.wounded")),
            Injury::Severe => (icons.severe.as_str(), lang::tr("ui.hud.serious_injury")),
        };
        states.push((icon, lang::trf("ui.hud.s_moving_normal_speed", &[format_args!("{label}"), format_args!("{:.0}", c.injury_speed(resources) * 100.0)]), 0.0));
    }
    if c.resting_in_bed() {
        states.push((&icons.resting, lang::trf("ui.hud.bedtime_injury_willpower", &[format_args!("{:.0}", h.resting_willpower)]), 0.0));
    } else if c.is_incapacitated() && c.guts < resources.max_guts()
        && c.anim_state != AnimState::Carried && (c.recuperating_on_ground || c.anim_state == AnimState::SleepFlat) {
        states.push((&icons.recovering, lang::tr("ui.hud.rest_recuperation_recovering_will").to_owned(), 0.0));
    }
    if c.tonic_cd_hours > 0.0 {
        states.push((&icons.treated, lang::tr("ui.hud.i_ve_just_taken_my").to_owned(), c.tonic_cd_hours * 60.0));
    }
    if c.job == JobId::Shepherd && let Some(rate) = world.job_social_multiplier(c).filter(|r| *r != 1.0) {
        let buff = sh_sim::buffs::BuffKind::ShepherdSolitary;
        let label = lang::trf("ui.hud.social_consumption_normal", &[format_args!("{}", buff.label()), format_args!("{:.0}", rate * 100.0)]);
        states.push((super::status_icons::icon(buff, resources), label, 0.0));
    }
    //职业被动与结算共用替换等级，换职后不再显示原职业的训练。
    if c.golem.is_none() && let Some(job) = world.job_definition(c.owner, c.job) {
        for perk in &job.perks {
            if !perk.show_status || perk.level > c.job_level || perk.replaced_at.is_some_and(|lv| c.job_level >= lv) {
                continue;
            }
            if let Some(icon) = perk.icon_path.as_deref() {
                let name = if perk.name.is_empty() { &perk.id } else { &perk.name };
                let label = if perk.description.is_empty() { name.clone() } else { format!("{name} · {}", perk.description) };
                states.push((icon, label, 0.0));
            }
        }
    }
    states
}

//按钮计数和绘制共用同一判断，已经卧床的伤员不再接受救援命令。
pub(crate) fn rescue_command(c: &Citizen, owner: u8) -> Option<&'static str> {
    if c.owner != owner || !c.is_incapacitated() || c.anim_state == AnimState::SleepFlat { return None; }
    Some(match (c.rescue_requested, c.recuperating_on_ground, c.anim_state == AnimState::Carried) {
        (true, _, true) => lang::tr("ui.hud.cancel_escort_team_will_drop"),
        (true, true, _) => lang::tr("ui.hud.cancel_transfer_continue_rest_ground"),
        (true, false, _) => lang::tr("ui.hud.cancel_rescue_wounded_will_continue"),
        (false, true, _) => lang::tr("ui.hud.call_mates_transfer_empty_bed"),
        (false, false, _) => lang::tr("ui.hud.emergency_rescue_call_escort_bed"),
    })
}

//居民健康与护理状态展示文本
pub(crate) struct Care {
    pub(crate) label: String,
    pub(crate) details: String,
}

//构造护理状态结果
fn care(label: &str, details: String) -> Care {
    Care { label: label.to_owned(), details }
}

//生成用药冷却与接诊队列提示
fn care_hint(c: &sh_sim::Citizen, queued: bool, req_len: usize, capacity: usize) -> String {
    if c.tonic_cd_hours > 0.0 { return lang::trf("ui.hud.drugs_used_ll_able_take", &[format_args!("{:.1}", c.tonic_cd_hours)]); }
    if queued && capacity == 0 { return lang::tr("ui.hud.receive_medical_treatment_after_have").to_owned(); }
    if queued { return lang::trf("ui.hud.number_places_available_waiting_bedside", &[format_args!("{}", capacity)]); }
    if capacity == 0 { return lang::tr("ui.hud.medical_staff_please_appoint_herbal").to_owned(); }
    if req_len >= capacity { return lang::trf("ui.hud.number_admissions_full_waiting_empty", &[format_args!("{}", req_len), format_args!("{}", capacity)]); }
    lang::trf("ui.hud.number_places_available_waiting_medical", &[format_args!("{}", capacity)])
}

//救援、转床和安置共用任务计时，转床只在确实从地面接人时提示。
fn rescue_details(world: &sh_sim::GameWorld, c: &sh_sim::Citizen, r: &sh_sim::Citizen) -> Care {
    let CitizenTask::Rescue { stage, bed_id, remaining, .. } = r.task else { unreachable!() };
    let dest = if bed_id.is_some() { lang::tr("ui.hud.beds") } else { lang::tr("ui.hud.camp_space") };
    let transfer = bed_id.is_some() && c.recuperating_on_ground;
    let (label, head) = match (stage == 0, r.path.is_empty()) {
        (true, false) => (if transfer { lang::tr("ui.hud.we_re_moving") } else { lang::tr("ui.hud.we_ve_got_company_coming") },
            lang::trf("ui.hud.i_m_my_way_get", &[format_args!("{}", r.name), format_args!("{}", c.name), format_args!("{}", r.path.len())])),
        (false, false) => (if bed_id.is_some() { lang::tr("ui.hud.escort_bed") } else { lang::tr("ui.hud.escort_back_camp") },
            lang::trf("ui.hud.we_re_escorting_we_still", &[format_args!("{}", r.name), format_args!("{}", c.name), format_args!("{}", r.path.len())])),
        (_, true) => {
            let label = if stage == 0 { lang::tr("ui.hud.we_re_picking_up_wounded") } else { lang::tr("ui.hud.we_re_putting_wounded_place") };
            let pct = r.care_progress(world).unwrap() * 100.0;
            (label, lang::trf("ui.hud.more_s", &[format_args!("{}", r.name),
                format_args!("{label}"),
                format_args!("{pct:.0}"),
                format_args!("{remaining:.1}")]))
        }
    };
    care(label, lang::trf("ui.hud.place_will_will", &[format_args!("{head}"),
                            format_args!("{dest}"),
                            format_args!("{}", c.name),
                            format_args!("{:.1}", c.guts),
                            format_args!("{}", world.resources.max_guts())]))
}

//区分取药途中、交接动作、送药和实际包扎，避免自疗者刚领药就显示包扎完成。
fn treatment_details(world: &sh_sim::GameWorld, c: &sh_sim::Citizen, m: &sh_sim::Citizen) -> Care {
    let CitizenTask::HealPatient { pickup, remaining, magic, .. } = m.task else { unreachable!() };
    if magic {
        let label = if m.anim_state == AnimState::ClericCast { lang::tr("ui.hud.bed") } else { lang::tr("ui.hud.priest_his_way") };
        let amount = m.expected_treatment(world, c).unwrap_or_default();
        let stat = if c.is_incapacitated() { lang::tr("ui.hud.spirit") } else { lang::tr("ui.hud.life_2") };
        return care(label, lang::trf("ui.hud.he_s_care_expected_recovery", &[format_args!("{}", m.name),
            format_args!("{}", c.name),
            format_args!("{amount:.0}"),
            format_args!("{stat}"),
            format_args!("{remaining:.1}")]));
    }
    let own = m.id == c.id;
    let item = m.treatment_item().map_or(lang::tr("ui.hud.drugs"), |id| world.resources.get(id).display_name.as_str());
    let label = if pickup.is_some() || m.picking_supply() {
        if own { lang::tr("ui.hud.take_medicine_take_own_treatment") } else { lang::tr("ui.hud.i_m_taking_medicine") }
    } else if m.anim_state == AnimState::Fiddle {
        if own { lang::tr("ui.hud.i_m_patching_myself_up") } else { lang::tr("ui.hud.we_re_receiving_bandage") }
    } else if own { lang::tr("ui.hud.get_ready_wrap_yourself_up") } else { lang::tr("ui.hud.i_m_delivering_medicine") };
    let mut details = if own { lang::trf("ui.hud.s_self_therapy", &[format_args!("{}", c.name), format_args!("{item}")]) }
        else { lang::trf("ui.hud.care", &[format_args!("{}", m.job.label()),
                        format_args!("{}", m.name),
                        format_args!("{}", c.name),
                        format_args!("{item}")]) };
    if let Some(amount) = m.expected_treatment(world, c) {
        let stat = if c.is_incapacitated() { lang::tr("ui.hud.spirit") } else { lang::tr("ui.hud.life_2") };
        details.push_str(&lang::trf("ui.hud.expected_recovery_points", &[format_args!("{amount:.1}"), format_args!("{stat}")]));
    }
    if let Some(p) = m.care_progress(world) {
        details.push_str(&format!("\n{label} · {:.0}%", p * 100.0));
        if m.anim_state == AnimState::Fiddle {
            details.push_str(&lang::trf("ui.hud.s_expected_necessary_s", &[format_args!("{remaining:.1}")]));
        }
    } else if !m.path.is_empty() {
        details.push_str(&lang::trf("ui.hud.we_still_have_go_blocks", &[format_args!("{label}"), format_args!("{}", m.path.len())]));
    }
    care(label, details)
}

//多名牧师可以同时施法，进度、详情和定位跟随最早生效的一人。
fn incoming_spell(world: &GameWorld, patient: u32) -> Option<(&Citizen, usize)> {
    let mut count = 0;
    let mut best = None;
    let mut progress = -1.0;
    for c in &world.citizens {
        if c.pending_cleric_patient(&world.resources) != Some(patient) { continue; }
        count += 1;
        let current = c.care_progress(world).unwrap_or(-1.0);
        if best.is_none() || current > progress {
            progress = current;
            best = Some(c);
        }
    }
    best.map(|c| (c, count))
}

//汇总居民当前的救援、治疗、休养与健康状态。
pub(crate) fn describe(world: &sh_sim::GameWorld, c: &sh_sim::Citizen) -> Care {
    let max_guts = world.resources.max_guts();
    let guts = c.guts.clamp(0.0, max_guts);
    if let Some(r) = world.citizens.iter().find(|r| matches!(r.task,
        CitizenTask::Rescue { target_citizen_id, .. } if target_citizen_id == c.id)) {
        return rescue_details(world, c, r);
    }
    if let Some(m) = world.citizens.iter().find(|m| matches!(m.task,
        CitizenTask::HealPatient { patient_id, .. } if patient_id == c.id)) {
        return treatment_details(world, c, m);
    }
    if let Some((m, count)) = incoming_spell(world, c.id) {
        let casting = matches!(m.task, CitizenTask::ClericCare { casting: true, .. });
        let label = if casting { lang::tr("ui.hud.he_s_treatment") } else { lang::tr("ui.hud.priest_his_way") };
        let mut details = lang::trf("ui.hud.life", &[format_args!("{}", m.name),
            format_args!("{}", m.status_text(&world.resources)),
            format_args!("{}", c.name),
            format_args!("{:.0}", c.hp),
            format_args!("{:.0}", c.max_hp)]);
        if count > 1 { details.push_str(&lang::trf("ui.hud.common_pastoral_support_show_next", &[format_args!("{count}")])); }
        if let Some(heal) = m.cleric_treatment(world) {
            let amount = heal.amount.min((c.max_hp - c.hp).max(0.0));
            details.push_str(&lang::trf("ui.hud.distance_looks_like_s_coming", &[format_args!("{:.1}", heal.range), format_args!("{amount:.0}")]));
            if casting {
                let spell = &world.resources.vanilla.as_ref().expect_text("ui.hud.priest_needs_treatment_rules").constants.cleric_spell;
                details.push_str(&lang::trf("ui.hud.more_seconds_effective", &[format_args!("{:.1}", (spell.active - m.anim_time).max(0.0))]));
            }
        }
        return care(label, details);
    }
    let requests = &world.town(c.owner).medic_requests;
    let capacity = world.medic_capacity(c.owner);
    let rules = world.resources.sleep_rules();
    let queued = requests.contains(&c.id);
    let hint = care_hint(c, queued, requests.len(), capacity);
    let forecast = world.natural_recovery_hours(c).map_or_else(String::new, |hours| {
        if hours <= 0.0 { lang::tr("ui.hud.will_restored_waiting_space_get").to_owned() }
        else if hours < 0.1 { lang::tr("ui.hud.rate_natural_recovery_s_expected").to_owned() }
        else { lang::trf("ui.hud.natural_recovery_rate_projected_game", &[format_args!("{hours:.1}")]) }
    });
    if c.recuperating_on_ground {
        let transfer = if c.rescue_requested { lang::tr("ui.hud.we_ll_assist_transfer_when") } else { lang::tr("ui.hud.call_partner_transfer_empty_bed") };
        return care(lang::tr("ui.hud.camp_rest_recuperation"), lang::trf("ui.hud.s_resting_ground_will", &[format_args!("{}", c.name),
            format_args!("{guts:.2}"),
            format_args!("{max_guts}"),
            format_args!("{forecast}"),
            format_args!("{transfer}")]));
    }
    if c.is_incapacitated() {
        return if c.anim_state == AnimState::SleepFlat {
            if c.guts >= max_guts { care(lang::tr("ui.hud.wait_out_bed"), lang::trf("ui.hud.will_restored_make_room_bedside", &[format_args!("{}", c.name)])) }
            else { care(lang::tr("ui.hud.he_s_seriously_hurt_bed"), lang::trf("ui.hud.he_s_resting_bed_will", &[format_args!("{}", c.name),
                format_args!("{guts:.2}"),
                format_args!("{max_guts}"),
                format_args!("{forecast}"),
                format_args!("{hint}")])) }
        } else {
            let urgency = world.rescue_hours_left(c).map_or_else(String::new, |hours| {
                if hours < 0.1 { lang::tr("ui.hud.we_re_running_out_will").to_owned() }
                else { lang::trf("ui.hud.current_rate_will_will_bound", &[format_args!("{hours:.1}")]) }
            });
            if c.rescue_requested {
                care(lang::tr("ui.hud.falling_help"), lang::trf("ui.hud.waiting_help_will_check_partner", &[format_args!("{}", c.name),
                    format_args!("{guts:.2}"),
                    format_args!("{max_guts}"),
                    format_args!("{urgency}")]))
            } else {
                care(lang::tr("ui.hud.call_help_yet"), lang::trf("ui.hud.downfall_will_click_rescue_button", &[format_args!("{}", c.name),
                    format_args!("{guts:.2}"),
                    format_args!("{max_guts}"),
                    format_args!("{urgency}")]))
            }
        };
    }
    let in_bed = matches!(c.task, CitizenTask::Sleep { in_bed: true, approach: Some(_), .. });
    if c.task.resting_from_injury() || (in_bed && (c.hp < c.max_hp * rules.rest_when_injured || c.needs_condition_care(world))) {
        let label = if in_bed { lang::tr("ui.hud.i_m_bed") } else { lang::tr("ui.hud.go_bed_rest") };
        let stage = if !in_bed { lang::tr("ui.hud.we_re_heading_bed_rest") } else if c.needs_condition_care(world) { lang::tr("ui.hud.waiting_treatment") }
            else if c.hp < c.max_hp * rules.stop_resting { lang::tr("ui.hud.he_s_bed_rest_waiting") } else { lang::tr("ui.hud.we_re_recovery_line_we") };
        if c.hp >= c.max_hp * rules.stop_resting { return care(label, format!("{} {stage}", c.name)); }
        return care(label, format!("{} {stage}\n{hint}", c.name));
    }
    if !queued && world.can_self_treat(c) {
        return care(lang::tr("ui.hud.s_self_recoverable"), lang::trf("ui.hud.pick_up_own_medicine_don", &[format_args!("{}", c.name)]));
    }
    if queued {
        let label = if c.tonic_cd_hours > 0.0 { lang::tr("ui.hud.s_cooling_medicine") } else if capacity == 0 { lang::tr("ui.hud.registered_awaiting_medical_attention") } else { lang::tr("ui.hud.called_treatment") };
        care(label, lang::trf("ui.hud.queue_consultations_entered", &[format_args!("{}", c.name), format_args!("{}", hint)]))
    } else if c.hp >= c.max_hp * rules.rest_when_injured {
        let note = if c.tonic_cd_hours > 0.0 { hint } else { lang::tr("ui.hud.need_help_treatment").to_owned() };
        care(lang::tr("ui.hud.bedtime"), lang::trf("ui.hud.s_need_bedtime_rest", &[format_args!("{}", c.name), format_args!("{}", note)]))
    } else {
        let label = if c.tonic_cd_hours > 0.0 { lang::tr("ui.hud.s_cooling_medicine") } else if capacity == 0 { lang::tr("ui.hud.medical_staff_duty") } else if requests.len() >= capacity { lang::tr("ui.hud.number_waiting_places") } else { lang::tr("ui.hud.received") };
        care(label, lang::trf("ui.hud.we_ve_injured_we_arrange", &[format_args!("{}", c.name), format_args!("{}", hint)]))
    }
}

//伤员和救助者共用同一个实际动作，避免两边出现不同的进度。
pub(super) fn helper<'a>(world: &'a GameWorld, c: &'a Citizen) -> Option<&'a Citizen> {
    if matches!(c.task, CitizenTask::HealPatient { .. } | CitizenTask::Rescue { .. }
        | CitizenTask::ClericCare { .. }) { return Some(c); }
    world.citizens.iter().find(|other| other.owner == c.owner && match other.task {
        CitizenTask::HealPatient { patient_id, .. } => patient_id == c.id,
        CitizenTask::Rescue { target_citizen_id, .. } => target_citizen_id == c.id,
        _ => false,
    }).or_else(|| incoming_spell(world, c.id).map(|(m, _)| m))
}

//侧重查看被护送或正在接受护理的居民。
pub(super) fn patient<'a>(world: &'a GameWorld, c: &Citizen) -> Option<&'a Citizen> {
    let id = match c.task {
        CitizenTask::HealPatient { patient_id, .. } | CitizenTask::ClericCare { patient_id, .. } => patient_id,
        CitizenTask::Rescue { target_citizen_id, .. } => target_citizen_id,
        _ => return None,
    };
    world.citizens.iter().find(|p| p.id == id && (p.owner == c.owner || matches!(c.task, CitizenTask::ClericCare { .. })))
}

//点伤员查看救助者，点救助者查看当前取药点或安置位置。按住 Shift 可以直接回到伤员。
pub(super) fn destination(world: &GameWorld, c: &Citizen, helper: Option<&Citizen>, shift: bool)
    -> Option<(glam::Vec3, Option<SelectedTarget>, &'static str)> {
    if let Some(m) = helper.filter(|m| m.id != c.id) {
        return Some((m.pos, Some(SelectedTarget::Citizen(m.id)), lang::tr("ui.hud.click_see_who_s_helping")));
    }
    let injured = || patient(world, c).filter(|p| p.id != c.id)
        .map(|p| (p.pos, Some(SelectedTarget::Citizen(p.id)), lang::tr("ui.hud.click_see_wounded")));
    if shift && let Some(p) = injured() { return Some(p); }
    let fixture = |id: u32, bed: bool| {
        world.furniture.iter().find(|f| f.id == id && f.owner == c.owner && f.built && !f.should_restock
            && if bed { f.is_bed } else { !f.is_bed && f.storage.is_some() })
            .map(|f| (f.pos, Some(SelectedTarget::Furniture(f.id)),
                if bed { lang::tr("ui.hud.click_position_bed") } else { lang::tr("ui.hud.click_view_storage_cabinet") }))
    };
    match c.task {
        CitizenTask::HealPatient { pickup: Some(p), .. } => match p.target() {
            PickupTarget::Container(id) => fixture(id, false),
            PickupTarget::Ground(id) => world.dropped_items.iter().find(|d| d.id == id
                && d.reserved_by == Some(c.id) && Some(d.kind) == c.treatment_item() && !d.food.expired(world.tick_count))
                .map(|d| (d.pos, Some(SelectedTarget::DroppedItem(id)), lang::tr("ui.hud.click_locator"))),
            PickupTarget::Camp => None,
        },
        CitizenTask::Rescue { stage: 0, .. } | CitizenTask::ClericCare { .. } => injured(),
        CitizenTask::SeekBed { bed_id: id, .. } | CitizenTask::Sleep { bed_id: Some(id), .. }
        | CitizenTask::Rescue { bed_id: Some(id), .. } | CitizenTask::HealPatient { bed_id: Some(id), .. } => fixture(id, true),
        CitizenTask::Rescue { dest_cell, .. } => {
            Some((dest_cell.as_vec3() + glam::vec3(0.5, 0.0, 0.5), None, lang::tr("ui.hud.click_locate_location")))
        }
        _ if c.is_incapacitated() => world.furniture.iter().find(|f| f.occupant_citizen == Some(c.id)
            && f.is_bed && f.owner == c.owner && f.built)
            .map(|f| (f.pos, Some(SelectedTarget::Furniture(f.id)), lang::tr("ui.hud.click_see_rest_beds"))),
        _ => None,
    }
}

//只在悬停等待中的病人时盘点药品，短时复用同一城镇与病人的检查结果。
pub(super) fn show_issue(ui: &mut egui::Ui, world: &GameWorld, c: &Citizen) {
    if !c.is_incapacitated() && !matches!(c.task, CitizenTask::Sleep { in_bed: true, .. })
        && !world.can_self_treat(c) { return; }
    let key = egui::Id::new(("care_supply", world.world_seed, c.owner, c.id));
    let now = ui.input(|i| i.time);
    let cached = ui.data(|d| d.get_temp::<(f64, u64, Option<&'static str>)>(key));
    let tip = if let Some((time, tick, issue)) = cached
        && tick <= world.tick_count && (0.0..0.5).contains(&(now - time)) {
        issue
    } else {
        let issue = world.treatment_issue(c);
        ui.data_mut(|d| d.insert_temp(key, (now, world.tick_count, issue)));
        issue
    };
    if let Some(tip) = tip { ui.colored_label(egui::Color32::from_rgb(255, 206, 112), tip); }
}
