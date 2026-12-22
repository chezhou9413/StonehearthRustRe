use sh_assets::i18n as lang;
use super::*;

//判断想法是否为无倒计时的持续状态。
pub(super) fn is_permanent(hours: f32) -> bool {
    hours == f32::MAX
}

//返回用于同分排序的剩余时长权重，持续想法优先于短时想法。
pub(super) fn duration_sort_key(thought: &ThoughtEntry) -> u32 {
    if is_permanent(thought.remaining_hours) { u32::MAX } else { (thought.remaining_hours.max(0.0) * 60.0).ceil() as u32 }
}

//格式化列表行内显示的紧凑剩余时长。
pub(super) fn format_duration_short(hours: f32) -> String {
    if is_permanent(hours) { return lang::tr("ui.character_sheet.ongoing").to_owned(); }
    if hours <= 0.0 { return lang::tr("ui.character_sheet.ending_soon").to_owned(); }
    if hours < 1.0 { return lang::trf("ui.character_sheet.min", &[format_args!("{}", (hours * 60.0).ceil().max(1.0) as u32)]); }
    let total_h = hours.ceil() as u32;
    if total_h < 24 { return lang::trf("ui.character_sheet.time", &[format_args!("{total_h}")]); }
    let (days, rem) = (total_h / 24, total_h % 24);
    if rem == 0 || days >= 10 { lang::trf("ui.character_sheet.days_2", &[format_args!("{days}")]) } else { lang::trf("ui.character_sheet.days_time", &[format_args!("{days}"), format_args!("{rem}")]) }
}

//格式化提示框内显示的详细剩余时长。
pub(super) fn format_duration_detail(hours: f32) -> String {
    if is_permanent(hours) { return lang::tr("ui.character_sheet.continuous_entry_force_reservation_pending").to_owned(); }
    if hours <= 0.0 { return lang::tr("ui.character_sheet.ending_soon").to_owned(); }
    if hours < 1.0 { return lang::trf("ui.character_sheet.approximately_minutes", &[format_args!("{}", (hours * 60.0).ceil().max(1.0) as u32)]); }
    if hours < 24.0 { return lang::trf("ui.character_sheet.game_hours", &[format_args!("{hours:.1}")]); }
    let days = (hours / 24.0).floor() as u32;
    let rem = hours - days as f32 * 24.0;
    if rem < 0.5 { lang::trf("ui.character_sheet.days", &[format_args!("{days}")]) } else { lang::trf("ui.character_sheet.days_hours", &[format_args!("{days}"), format_args!("{rem:.1}")]) }
}

//从想法目录查找指定条目。
pub(super) fn thought_def<'a>(world: &'a GameWorld, key: &str) -> Option<&'a VanillaThoughtDef> {
    let cat = &world.resources.vanilla.as_ref()?.traits_thoughts;
    Some(cat.get_thought(cat.find_thought(key)?))
}

//只解析词典中的品质颜色和参数，居民名、菜名按原文插入。缺少事件对象时只展示想法标题和数值。
fn thought_description(mut template: &str, food: Option<&str>, target: Option<&str>) -> Option<egui::text::LayoutJob> {
    let mut job = egui::text::LayoutJob::default();
    let normal = Color32::from_gray(232);
    let mut append = |mut text: &str, color| -> Option<()> {
        let style = egui::TextFormat::simple(egui::FontId::proportional(12.5), color);
        while let Some((prefix, arg)) = text.split_once("[str(") {
            let (key, tail) = arg.split_once(")]")?;
            let value = match key {
                "foodname" => food?,
                "target_name" | "species" | "pet_name" => target?,
                _ => return None,
            };
            if !prefix.is_empty() { job.append(prefix, 0.0, style.clone()); }
            job.append(value, 0.0, style.clone());
            text = tail;
        }
        if !text.is_empty() { job.append(text, 0.0, style); }
        Some(())
    };
    while let Some((prefix, tag)) = template.split_once("<font color='") {
        let (hex, body) = tag.split_once("'>")?;
        let (colored, tail) = body.split_once("</font>")?;
        append(prefix, normal)?;
        append(colored, Color32::from_hex(hex).ok()?)?;
        template = tail;
    }
    append(template, normal)?;
    Some(job)
}

//绘制单条想法的分项提示，包含说明、堆叠明细、剩余时长与后续状态。
pub(super) fn thought_tooltip_ui(ui: &mut Ui, world: &GameWorld, thought: &ThoughtEntry, click_hint: Option<&str>) {
    ui.set_max_width(320.0);
    let color = if thought.mood_delta > 0 { POS_COLOR } else { NEG_COLOR };
    ui.label(RichText::new(lang::label(&thought.label)).strong().size(14.0).color(color));
    let def = thought_def(world, &thought.key);
    let servings = thought.meal.as_ref().map(|m| m.servings.as_slice()).unwrap_or_default();
    let food = servings.last().map(|last| world.resources.get(last.food).serving_name());
    if let Some(def) = def.filter(|d| !d.tooltip.is_empty())
        && let Some(tip) = thought_description(&def.tooltip, food, thought.conversation_target.as_deref())
        && tip.text != thought.label {
        ui.label(tip);
    }
    ui.separator();

    let delta_line = match (thought.stacks > 1, def) {
        (true, Some(d)) if d.stackable && d.max_stacks > 1 => lang::trf("ui.character_sheet.s_mood_single_layer_layer", &[format_args!("{:+}", thought.mood_delta),
                format_args!("{:+.0}", d.happiness_delta),
                format_args!("{}", thought.stacks),
                format_args!("{}", d.max_stacks)]),
        (true, _) => lang::trf("ui.character_sheet.s_mood_overlay_levels", &[format_args!("{:+}", thought.mood_delta), format_args!("{}", thought.stacks)]),
        (false, _) => lang::trf("ui.character_sheet.s_mood", &[format_args!("{:+}", thought.mood_delta)]),
    };
    ui.label(RichText::new(delta_line).size(12.5).color(color));

    //逐份列出即将失效的菜品，避免把最后一份的有效期当作所有叠层的有效期。
    if servings.len() > 1 {
        for serving in servings {
            let name = world.resources.get(serving.food).serving_name();
            ui.label(RichText::new(lang::trf("ui.character_sheet.remaining", &[format_args!("{name}"), format_args!("{}", format_duration_detail(serving.remaining_hours))]))
                .size(12.5).color(Color32::from_gray(220)));
        }
    } else {
        duration_label(ui, thought, def.and_then(|d| d.duration_hours));
    }

    if let Some(next_key) = &thought.next_thought {
        let next_line = match thought_def(world, next_key) {
            Some(d) => lang::trf("ui.character_sheet.due", &[format_args!("{}", d.display_name), format_args!("{:+.0}", d.happiness_delta)]),
            None => lang::tr("ui.character_sheet.turning_due_next_phase_thinking").to_owned(),
        };
        ui.label(RichText::new(next_line).size(12.0).color(Color32::from_rgb(218, 206, 174)));
    }
    if let Some(hint) = click_hint {
        ui.add_space(2.0);
        ui.weak(hint);
    }
}

//单一到期时间的想法同时显示总时长和剩余比例。
fn duration_label(ui: &mut Ui, thought: &ThoughtEntry, total: Option<f32>) {
    let duration_line = if is_permanent(thought.remaining_hours) {
        lang::tr("ui.character_sheet.duration_continued_entry_force_reservation").to_owned()
    } else if let Some(total) = total.filter(|&h| h > 0.0) {
        let pct = (thought.remaining_hours / total).clamp(0.0, 1.0) * 100.0;
        lang::trf("ui.character_sheet.remaining_time_remaining", &[format_args!("{}", format_duration_detail(thought.remaining_hours)),
                    format_args!("{}", format_duration_detail(total)),
                    format_args!("{:.0}", pct)])
    } else {
        lang::trf("ui.character_sheet.remaining_time", &[format_args!("{}", format_duration_detail(thought.remaining_hours))])
    };
    ui.label(RichText::new(duration_line).size(12.5).color(Color32::from_gray(220)));
}

//从居民状态和心情定义读取总分和分项提示。
pub(super) fn summary_tooltip_ui(ui: &mut Ui, world: &GameWorld, c: &Citizen, summary: &MoraleSummary<'_>, mood_banner: Option<(&str, &str)>) {
    ui.set_max_width(340.0);
    let band = c.mood_band(&world.resources);
    if let Some((name, desc)) = mood_banner {
        ui.label(RichText::new(name).strong().size(14.5).color(Color32::from_rgb(255, 192, 0)));
        if !desc.is_empty() { ui.label(RichText::new(desc).size(12.5).color(Color32::from_gray(232))); }
        ui.separator();
    }
    ui.label(RichText::new(lang::trf("ui.character_sheet.happiness_work_speed", &[format_args!("{:.1}", c.happiness),
            format_args!("{}", band.label()),
            format_args!("{:.0}", band.work_speed_mult(&world.resources) * 100.0),
            format_args!("{:.0}", band.move_speed_mult(&world.resources) * 100.0)])).size(12.5).color(Color32::WHITE));

    let pressure = happiness_pressure(c, world.resources.vanilla.as_deref());
    let diff = c.morale_target - c.happiness;
    let trend = if diff.abs() <= 0.1 { lang::trf("ui.character_sheet.target_mood_s_stable", &[format_args!("{:.1}", c.morale_target)]) }
        else if diff > 0.0 { lang::trf("ui.character_sheet.target_mood_going_up_about", &[format_args!("{:.1}", c.morale_target), format_args!("{:+.1}", pressure.abs())]) }
        else { lang::trf("ui.character_sheet.target_mood_falling_around_hours", &[format_args!("{:.1}", c.morale_target), format_args!("{:.1}", -pressure.abs())]) };
    ui.label(RichText::new(trend).size(12.5).color(Color32::from_rgb(230, 222, 196)));

    ui.separator();
    ui.label(RichText::new(lang::trf("ui.character_sheet.basic_mood", &[format_args!("{:.0}", summary.mode_base), format_args!("{}", world.game_mode.label())])).size(12.5).color(Color32::from_gray(225)));
    let traits = summary.baseline - summary.mode_base;
    if traits != 0.0 {
        ui.label(RichText::new(lang::trf("ui.character_sheet.quality_amendment", &[format_args!("{traits:+.0}")])).size(12.5));
    }
    ui.label(RichText::new(lang::trf("ui.character_sheet.positive_ideas_item", &[format_args!("{:+}", summary.pos_sum), format_args!("{}", summary.pos_count)])).size(12.5).color(POS_COLOR));
    ui.label(RichText::new(lang::trf("ui.character_sheet.negative_thinking_item", &[format_args!("{:+}", summary.neg_sum), format_args!("{}", summary.neg_count)])).size(12.5).color(NEG_COLOR));

    let raw_target = summary.baseline + (summary.pos_sum + summary.neg_sum) as f32;
    let clamp_note = if !(0.0..=100.0).contains(&raw_target) { lang::trf("ui.character_sheet.original_i_m_restricted", &[format_args!("{:.0}", raw_target)]) } else { String::new() };
    ui.label(RichText::new(lang::trf("ui.character_sheet.net_ideas_objective", &[format_args!("{:+}", summary.pos_sum + summary.neg_sum),
        format_args!("{:.1}", c.morale_target),
        format_args!("{clamp_note}")]))
        .size(12.5).color(Color32::WHITE));

    if !summary.sorted_all.is_empty() {
        ui.separator();
        ui.label(RichText::new(lang::tr("ui.character_sheet.current_top_impacts")).strong().size(12.5).color(Color32::from_rgb(245, 222, 152)));
        for thought in summary.sorted_all.iter().take(3) {
            let col = if thought.mood_delta > 0 { POS_COLOR } else { NEG_COLOR };
            let stacks = if thought.stacks > 1 { format!(" ×{}", thought.stacks) } else { String::new() };
            ui.label(RichText::new(format!("• {}{}  {:+}（{}）",
                lang::label(&thought.label), stacks, thought.mood_delta, format_duration_short(thought.remaining_hours))).size(12.0).color(col));
        }
    }
}
