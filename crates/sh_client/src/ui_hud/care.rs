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
        (def.icon.as_str(), format!("{} · 等级 {rank:.2} · {stacks} 层", def.label), 0.0)
    }));
    let icons = &h.icons;
    if world.campaigns.titan.snared(c.id) && let Some(data) = &resources.vanilla {
        let rules = &data.tentacles;
        states.push((rules.snare_icon.as_str(), format!("被触手缠住 · 每 {:.0} 分钟失去 {} 点生命，摧毁触手可解救",
            rules.tick_hours * 60.0, rules.damage), 0.0));
    }
    if let Some(injury) = c.injury(resources) {
        let (icon, label) = match injury {
            Injury::Injured => (icons.injured.as_str(), "受伤"),
            Injury::Severe => (icons.severe.as_str(), "重伤"),
        };
        states.push((icon, format!("{label} · 移动速度为平时的 {:.0}%", c.injury_speed(resources) * 100.0), 0.0));
    }
    if c.resting_in_bed() {
        states.push((&icons.resting, format!("卧床养伤 · 意志力 +{:.0}", h.resting_willpower), 0.0));
    } else if c.is_incapacitated() && c.guts < resources.max_guts()
        && c.anim_state != AnimState::Carried && (c.recuperating_on_ground || c.anim_state == AnimState::SleepFlat) {
        states.push((&icons.recovering, "休养中 · 正在恢复意志".to_owned(), 0.0));
    }
    if c.tonic_cd_hours > 0.0 {
        states.push((&icons.treated, "刚用过药 · 暂停床旁给药，医护人员仍可自疗".to_owned(), c.tonic_cd_hours * 60.0));
    }
    if c.job == JobId::Shepherd && let Some(rate) = world.job_social_multiplier(c).filter(|r| *r != 1.0) {
        let buff = sh_sim::buffs::BuffKind::ShepherdSolitary;
        let label = format!("{} · 社交消耗为平时的 {:.0}%", buff.label(), rate * 100.0);
        states.push((super::status_icons::icon(buff, resources), label, 0.0));
    }
    states
}

//按钮计数和绘制共用同一判断，已经卧床的伤员不再接受救援命令。
pub(crate) fn rescue_command(c: &Citizen, owner: u8) -> Option<&'static str> {
    if c.owner != owner || !c.is_incapacitated() || c.anim_state == AnimState::SleepFlat { return None; }
    Some(match (c.rescue_requested, c.recuperating_on_ground, c.anim_state == AnimState::Carried) {
        (true, _, true) => "取消护送，同伴会在当前位置放下伤员",
        (true, true, _) => "取消转床，继续在地面休养",
        (true, false, _) => "取消救援，伤员将继续流失意志",
        (false, true, _) => "呼叫同伴转送空床，暂无空床时继续休养",
        (false, false, _) => "紧急救援，呼叫同伴护送至床位或营地",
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
    if c.tonic_cd_hours > 0.0 { return format!("已用药，{:.1} 小时后可再次接受床旁给药", c.tonic_cd_hours); }
    if queued && capacity == 0 { return "已登记，暂时靠休养恢复。指派草药师或牧师后可接受治疗。".to_owned(); }
    if queued { return format!("在岗名额 {}，等待床旁护理", capacity); }
    if capacity == 0 { return "暂无医护人员，请指派草药师或牧师".to_owned(); }
    if req_len >= capacity { return format!("接诊名额已满（{}/{}），等待空位", req_len, capacity); }
    format!("在岗名额 {}，等待接诊", capacity)
}

//救援、转床和安置共用任务计时，转床只在确实从地面接人时提示。
fn rescue_details(world: &sh_sim::GameWorld, c: &sh_sim::Citizen, r: &sh_sim::Citizen) -> Care {
    let CitizenTask::Rescue { stage, bed_id, remaining, .. } = r.task else { unreachable!() };
    let dest = if bed_id.is_some() { "床位" } else { "营地空地" };
    let transfer = bed_id.is_some() && c.recuperating_on_ground;
    let (label, head) = match (stage == 0, r.path.is_empty()) {
        (true, false) => (if transfer { "同伴赶来转床" } else { "同伴赶来救援" },
            format!("{} 正赶来接 {}，还需走 {} 格", r.name, c.name, r.path.len())),
        (false, false) => (if bed_id.is_some() { "护送前往床位" } else { "护送返回营地" },
            format!("{} 正护送 {}，还需走 {} 格", r.name, c.name, r.path.len())),
        (_, true) => {
            let label = if stage == 0 { "正在扶起伤员" } else { "正在安置伤员" };
            let pct = r.care_progress(world).unwrap() * 100.0;
            (label, format!("{} {label} · {pct:.0}% · 还需 {remaining:.1} 秒", r.name))
        }
    };
    care(label, format!("{head}\n安置位置为{dest}，{} 的意志 {:.1}/{}", c.name, c.guts, world.resources.max_guts()))
}

//区分取药途中、交接动作、送药和实际包扎，避免自疗者刚领药就显示包扎完成。
fn treatment_details(world: &sh_sim::GameWorld, c: &sh_sim::Citizen, m: &sh_sim::Citizen) -> Care {
    let CitizenTask::HealPatient { pickup, remaining, magic, .. } = m.task else { unreachable!() };
    if magic {
        let label = if m.anim_state == AnimState::ClericCast { "床边施法" } else { "牧师正在赶来" };
        let amount = m.expected_treatment(world, c).unwrap_or_default();
        let stat = if c.is_incapacitated() { "意志" } else { "生命" };
        return care(label, format!("{} 正在照料 {} · 预计恢复 {amount:.0} 点{stat}并净化可治疗的伤病\n施法还需 {remaining:.1} 秒", m.name, c.name));
    }
    let own = m.id == c.id;
    let item = m.treatment_item().map_or("药品", |id| world.resources.get(id).display_name.as_str());
    let label = if pickup.is_some() || m.picking_supply() {
        if own { "取药自疗" } else { "正在取药" }
    } else if m.anim_state == AnimState::Fiddle {
        if own { "正在自行包扎" } else { "正在接受包扎" }
    } else if own { "准备自行包扎" } else { "正在送药" };
    let mut details = if own { format!("{} 正在自疗 · {item}", c.name) }
        else { format!("{} {} 照顾 {} · {item}", m.job.label(), m.name, c.name) };
    if let Some(amount) = m.expected_treatment(world, c) {
        let stat = if c.is_incapacitated() { "意志" } else { "生命" };
        details.push_str(&format!("\n预计恢复 {amount:.1} 点{stat}"));
    }
    if let Some(p) = m.care_progress(world) {
        details.push_str(&format!("\n{label} · {:.0}%", p * 100.0));
        if m.anim_state == AnimState::Fiddle {
            details.push_str(&format!(" · 预计还需 {remaining:.1} 秒"));
        }
    } else if !m.path.is_empty() {
        details.push_str(&format!("\n{label}，还需走 {} 格", m.path.len()));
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
        let label = if casting { "正在接受治疗" } else { "牧师正在赶来" };
        let mut details = format!("{} · {}\n{} 的生命 {:.0}/{:.0}",
            m.name, m.status_text(&world.resources), c.name, c.hp, c.max_hp);
        if count > 1 { details.push_str(&format!("\n共有 {count} 名牧师支援，显示下一次治疗")); }
        if let Some(heal) = m.cleric_treatment(world) {
            let amount = heal.amount.min((c.max_hp - c.hp).max(0.0));
            details.push_str(&format!("\n施法距离 {:.1} 格，预计恢复 {amount:.0} 点生命", heal.range));
            if casting {
                let spell = &world.resources.vanilla.as_ref().expect("牧师需要治疗规则").constants.cleric_spell;
                details.push_str(&format!("，还需 {:.1} 秒生效", (spell.active - m.anim_time).max(0.0)));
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
        if hours <= 0.0 { "意志已恢复，正在等待下床的空间。".to_owned() }
        else if hours < 0.1 { "按自然恢复速度，预计很快就能苏醒。".to_owned() }
        else { format!("按自然恢复速度，预计 {hours:.1} 个游戏小时后苏醒。") }
    });
    if c.recuperating_on_ground {
        let transfer = if c.rescue_requested { "同伴会在有空床且道路畅通时协助转移。" } else { "可呼叫同伴转送空床。" };
        return care("营地休养中", format!("{} 正在地面休养，意志 {guts:.2}/{max_guts}\n{forecast}\n{transfer}", c.name));
    }
    if c.is_incapacitated() {
        return if c.anim_state == AnimState::SleepFlat {
            if c.guts >= max_guts { care("等待下床", format!("{} 意志已恢复，请腾出床边的落脚点。", c.name)) }
            else { care("重伤卧床休养", format!("{} 正在卧床休养，意志 {guts:.2}/{max_guts}\n{forecast}\n{hint}", c.name)) }
        } else {
            let urgency = world.rescue_hours_left(c).map_or_else(String::new, |hours| {
                if hours < 0.1 { "意志即将耗尽，请尽快救援。\n".to_owned() }
                else { format!("按当前速度，意志将在约 {hours:.1} 个游戏小时后耗尽。\n") }
            });
            if c.rescue_requested {
                care("倒地等待救援", format!("{} 正在等待救援，意志 {guts:.2}/{max_guts}\n{urgency}请检查同伴能否到达，以及床边或营地是否有空地。", c.name))
            } else {
                care("尚未呼救", format!("{} 已倒地，意志 {guts:.2}/{max_guts}\n{urgency}点击救援按钮呼叫同伴。", c.name))
            }
        };
    }
    let in_bed = matches!(c.task, CitizenTask::Sleep { in_bed: true, approach: Some(_), .. });
    if c.task.resting_from_injury() || (in_bed && (c.hp < c.max_hp * rules.rest_when_injured || c.needs_condition_care(world))) {
        let label = if in_bed { "卧床休养中" } else { "前往卧床休养" };
        let stage = if !in_bed { "正前往床位休养" } else if c.needs_condition_care(world) { "正在等待对症治疗" }
            else if c.hp < c.max_hp * rules.stop_resting { "正卧床休养，待伤势达标后起身" } else { "已达到康复线，即将起身" };
        if c.hp >= c.max_hp * rules.stop_resting { return care(label, format!("{} {stage}", c.name)); }
        return care(label, format!("{} {stage}\n{hint}", c.name));
    }
    if !queued && world.can_self_treat(c) {
        return care("可自行取药", format!("{} 可自行取药包扎，无需排队或占用病床。", c.name));
    }
    if queued {
        let label = if c.tonic_cd_hours > 0.0 { "用药冷却中" } else if capacity == 0 { "已登记等待医护" } else { "已接诊等待治疗" };
        care(label, format!("{} 已进入接诊队列\n{}", c.name, hint))
    } else if c.hp >= c.max_hp * rules.rest_when_injured {
        let note = if c.tonic_cd_hours > 0.0 { hint } else { "无需救援或治疗".to_owned() };
        care("无需卧床", format!("{} 暂时无需卧床休养\n{}", c.name, note))
    } else {
        let label = if c.tonic_cd_hours > 0.0 { "用药冷却中" } else if capacity == 0 { "无在岗医护人员" } else if requests.len() >= capacity { "等待接诊名额" } else { "尚未接诊" };
        care(label, format!("{} 当前已受伤，可安排空床休养\n{}", c.name, hint))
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
        return Some((m.pos, Some(SelectedTarget::Citizen(m.id)), "点击查看正在帮忙的同伴"));
    }
    let injured = || patient(world, c).filter(|p| p.id != c.id)
        .map(|p| (p.pos, Some(SelectedTarget::Citizen(p.id)), "点击查看伤员"));
    if shift && let Some(p) = injured() { return Some(p); }
    let fixture = |id: u32, bed: bool| {
        world.furniture.iter().find(|f| f.id == id && f.owner == c.owner && f.built && !f.should_restock
            && if bed { f.is_bed } else { f.storage.is_some() })
            .map(|f| (f.pos, Some(SelectedTarget::Furniture(f.id)),
                if bed { "点击定位床位" } else { "点击查看存药的柜子" }))
    };
    match c.task {
        CitizenTask::HealPatient { pickup: Some(p), .. } => match p.target() {
            PickupTarget::Container(id) => fixture(id, false),
            PickupTarget::Ground(id) => world.dropped_items.iter().find(|d| d.id == id
                && d.reserved_by == Some(c.id) && Some(d.kind) == c.treatment_item() && !d.food.expired(world.tick_count))
                .map(|d| (d.pos, Some(SelectedTarget::DroppedItem(id)), "点击定位药品")),
            PickupTarget::Camp => None,
        },
        CitizenTask::Rescue { stage: 0, .. } | CitizenTask::ClericCare { .. } => injured(),
        CitizenTask::SeekBed { bed_id: id, .. } | CitizenTask::Sleep { bed_id: Some(id), .. }
        | CitizenTask::Rescue { bed_id: Some(id), .. } | CitizenTask::HealPatient { bed_id: Some(id), .. } => fixture(id, true),
        CitizenTask::Rescue { dest_cell, .. } => {
            Some((dest_cell.as_vec3() + glam::vec3(0.5, 0.0, 0.5), None, "点击定位安置点"))
        }
        _ if c.is_incapacitated() => world.furniture.iter().find(|f| f.occupant_citizen == Some(c.id)
            && f.is_bed && f.owner == c.owner && f.built)
            .map(|f| (f.pos, Some(SelectedTarget::Furniture(f.id)), "点击查看休养床位")),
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
