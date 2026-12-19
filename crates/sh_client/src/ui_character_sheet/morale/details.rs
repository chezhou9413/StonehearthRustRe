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
    if is_permanent(hours) { return "持续".to_owned(); }
    if hours <= 0.0 { return "即将结束".to_owned(); }
    if hours < 1.0 { return format!("{}分", (hours * 60.0).ceil().max(1.0) as u32); }
    let total_h = hours.ceil() as u32;
    if total_h < 24 { return format!("{total_h}时"); }
    let (days, rem) = (total_h / 24, total_h % 24);
    if rem == 0 || days >= 10 { format!("{days}天") } else { format!("{days}天{rem}时") }
}

//格式化提示框内显示的详细剩余时长。
pub(super) fn format_duration_detail(hours: f32) -> String {
    if is_permanent(hours) { return "持续生效（条件解除前保留）".to_owned(); }
    if hours <= 0.0 { return "即将结束".to_owned(); }
    if hours < 1.0 { return format!("约 {} 分钟", (hours * 60.0).ceil().max(1.0) as u32); }
    if hours < 24.0 { return format!("{hours:.1} 游戏小时"); }
    let days = (hours / 24.0).floor() as u32;
    let rem = hours - days as f32 * 24.0;
    if rem < 0.5 { format!("{days} 天") } else { format!("{days} 天 {rem:.1} 小时") }
}

//按原版目录查询想法定义。
pub(super) fn thought_def<'a>(world: &'a GameWorld, key: &str) -> Option<&'a VanillaThoughtDef> {
    let cat = &world.resources.vanilla.as_ref()?.traits_thoughts;
    Some(cat.get_thought(cat.find_thought(key)?))
}

//只解析词典中的品质颜色和参数，居民名、菜名按原文插入。缺少事件对象时只展示想法标题和数值。
fn thought_description(mut template: &str, food: Option<&str>, target: Option<&str>) -> Option<egui::text::LayoutJob> {
    let mut job = egui::text::LayoutJob::default();
    let normal = Color32::from_gray(232);
    let mut append = |mut text: &str, color| -> Option<()> {
        let style = egui::TextFormat::simple(FontId::proportional(12.5), color);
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
    ui.label(RichText::new(&thought.label).strong().size(14.0).color(color));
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
        (true, Some(d)) if d.stackable && d.max_stacks > 1 => format!(
            "心情影响 {:+}（单层 {:+.0} × {} 层，上限 {} 层）",
            thought.mood_delta, d.happiness_delta, thought.stacks, d.max_stacks),
        (true, _) => format!("心情影响 {:+}（叠加 {} 层）", thought.mood_delta, thought.stacks),
        (false, _) => format!("心情影响 {:+}", thought.mood_delta),
    };
    ui.label(RichText::new(delta_line).size(12.5).color(color));

    //逐份列出即将失效的菜品，避免把最后一份的有效期当作所有叠层的有效期。
    if servings.len() > 1 {
        for serving in servings {
            let name = world.resources.get(serving.food).serving_name();
            ui.label(RichText::new(format!("{name} · 剩余 {}", format_duration_detail(serving.remaining_hours)))
                .size(12.5).color(Color32::from_gray(220)));
        }
    } else {
        duration_label(ui, thought, def.and_then(|d| d.duration_hours));
    }

    if let Some(next_key) = &thought.next_thought {
        let next_line = match thought_def(world, next_key) {
            Some(d) => format!("到期转为 {}（{:+.0}）", d.display_name, d.happiness_delta),
            None => "到期转为 下一阶段想法".to_owned(),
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
        "持续时间 持续生效（条件解除前保留）".to_owned()
    } else if let Some(total) = total.filter(|&h| h > 0.0) {
        let pct = (thought.remaining_hours / total).clamp(0.0, 1.0) * 100.0;
        format!("剩余时间 {} / {}（剩余 {:.0}%）",
            format_duration_detail(thought.remaining_hours), format_duration_detail(total), pct)
    } else {
        format!("剩余时间 {}", format_duration_detail(thought.remaining_hours))
    };
    ui.label(RichText::new(duration_line).size(12.5).color(Color32::from_gray(220)));
}

//绘制心情总览与分项构成提示，全部数值直接取自模拟与原版配置。
pub(super) fn summary_tooltip_ui(ui: &mut Ui, world: &GameWorld, c: &Citizen, summary: &MoraleSummary<'_>, mood_banner: Option<(&str, &str)>) {
    ui.set_max_width(340.0);
    let band = c.mood_band(&world.resources);
    if let Some((name, desc)) = mood_banner {
        ui.label(RichText::new(name).strong().size(14.5).color(Color32::from_rgb(255, 192, 0)));
        if !desc.is_empty() { ui.label(RichText::new(desc).size(12.5).color(Color32::from_gray(232))); }
        ui.separator();
    }
    ui.label(RichText::new(format!(
        "当前心情 {:.1}（{}） · 工效 {:.0}% · 移速 {:.0}%",
        c.happiness, band.label(), band.work_speed_mult(&world.resources) * 100.0, band.move_speed_mult(&world.resources) * 100.0,
    )).size(12.5).color(Color32::WHITE));

    let pressure = happiness_pressure(c, world.resources.vanilla.as_deref());
    let diff = c.morale_target - c.happiness;
    let trend = if diff.abs() <= 0.1 { format!("目标心情 {:.1}（已趋于稳定）", c.morale_target) }
        else if diff > 0.0 { format!("目标心情 {:.1}（上升中，约 {:+.1}/小时）", c.morale_target, pressure.abs()) }
        else { format!("目标心情 {:.1}（下降中，约 {:.1}/小时）", c.morale_target, -pressure.abs()) };
    ui.label(RichText::new(trend).size(12.5).color(Color32::from_rgb(230, 222, 196)));

    ui.separator();
    ui.label(RichText::new(format!("基础心情 {:.0}（{}）", summary.mode_base, world.game_mode.label())).size(12.5).color(Color32::from_gray(225)));
    let traits = summary.baseline - summary.mode_base;
    if traits != 0.0 {
        ui.label(RichText::new(format!("特质修正 {traits:+.0}")).size(12.5));
    }
    ui.label(RichText::new(format!("正面想法 {:+}（{} 项）", summary.pos_sum, summary.pos_count)).size(12.5).color(POS_COLOR));
    ui.label(RichText::new(format!("负面想法 {:+}（{} 项）", summary.neg_sum, summary.neg_count)).size(12.5).color(NEG_COLOR));

    let raw_target = summary.baseline + (summary.pos_sum + summary.neg_sum) as f32;
    let clamp_note = if !(0.0..=100.0).contains(&raw_target) { format!("（原始 {:.0}，受限在 0–100）", raw_target) } else { String::new() };
    ui.label(RichText::new(format!("想法净值 {:+} → 目标 {:.1}{clamp_note}", summary.pos_sum + summary.neg_sum, c.morale_target))
        .size(12.5).color(Color32::WHITE));

    if !summary.sorted_all.is_empty() {
        ui.separator();
        ui.label(RichText::new("当前最主要影响 ").strong().size(12.5).color(Color32::from_rgb(245, 222, 152)));
        for thought in summary.sorted_all.iter().take(3) {
            let col = if thought.mood_delta > 0 { POS_COLOR } else { NEG_COLOR };
            let stacks = if thought.stacks > 1 { format!(" ×{}", thought.stacks) } else { String::new() };
            ui.label(RichText::new(format!("• {}{}  {:+}（{}）",
                thought.label, stacks, thought.mood_delta, format_duration_short(thought.remaining_hours))).size(12.0).color(col));
        }
    }
}
