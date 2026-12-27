use sh_assets::i18n as lang;
use super::*;

//绘制顶部筛选按钮与实时心情构成摘要。
fn draw_filter_and_breakdown(ui: &mut Ui, world: &GameWorld, c: &Citizen, summary: &MoraleSummary<'_>, filter: &mut ThoughtFilter, rect: Rect) {
    let options = [
        (ThoughtFilter::All, summary.pos_count + summary.neg_count, GOLD_ACCENT),
        (ThoughtFilter::Positive, summary.pos_count, POS_COLOR),
        (ThoughtFilter::Negative, summary.neg_count, NEG_COLOR),
    ];
    let (btn_w, gap) = (84.0, 5.0);
    for (idx, (kind, count, accent)) in options.into_iter().enumerate() {
        let btn = Rect::from_min_size(pos2(rect.left() + idx as f32 * (btn_w + gap), rect.top()), vec2(btn_w, rect.height()));
        let active = *filter == kind;
        let resp = ui.interact(btn, ui.id().with(("morale_filter_btn", c.id, idx)), Sense::click());
        if resp.hovered() { ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand); }
        if resp.clicked() { *filter = kind; }
        let fill = if active { Color32::from_rgba_unmultiplied(48, 38, 25, 240) }
            else if resp.hovered() { Color32::from_rgba_unmultiplied(78, 63, 44, 210) }
            else { Color32::from_rgba_unmultiplied(64, 52, 36, 175) };
        let border = if active { accent } else { Color32::from_rgba_unmultiplied(42, 33, 22, 200) };
        ui.painter().rect_filled(btn, 3.0, fill);
        ui.painter().rect_stroke(btn, 3.0, Stroke::new(if active { 1.5_f32 } else { 1.0 }, border), StrokeKind::Inside);
        let font = control_font(12.5);
        let caption = fit_text(ui.painter(), &format!("{} ({count})", kind.label()), &font, btn.width() - 8.0);
        paint_outlined_text(ui.painter(), btn.center(), Align2::CENTER_CENTER, &caption, font,
            if active { accent } else { Color32::from_rgb(236, 228, 210) }, 1.0);
    }

    let info_rect = Rect::from_min_max(pos2(rect.left() + 3.0 * btn_w + 2.0 * gap + 10.0, rect.top()), rect.max);
    let info_resp = ui.interact(info_rect, ui.id().with(("morale_breakdown", c.id)), Sense::hover());
    let fill = if info_resp.hovered() { Color32::from_rgba_unmultiplied(64, 51, 35, 225) } else { Color32::from_rgba_unmultiplied(48, 38, 26, 200) };
    ui.painter().rect_filled(info_rect, 3.0, fill);
    ui.painter().rect_stroke(info_rect, 3.0, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(32, 24, 16, 210)), StrokeKind::Inside);

    let line = lang::trf("ui.character_sheet.basis_positive_negative_objective", &[format_args!("{:.0}", summary.baseline),
                        format_args!("{:+}", summary.pos_sum),
                        format_args!("{:+}", summary.neg_sum),
                        format_args!("{:.0}", c.morale_target)]);
    let font = control_font(12.5);
    let fitted = fit_text(ui.painter(), &line, &font, info_rect.width() - 16.0);
    let p = ui.painter().with_clip_rect(info_rect.shrink2(vec2(6.0, 0.0)).intersect(ui.clip_rect()));
    paint_outlined_text(&p, info_rect.center(), Align2::CENTER_CENTER, &fitted, font, Color32::from_rgb(245, 236, 212), 1.0);
    info_resp.on_hover_ui(|ui| summary_tooltip_ui(ui, world, c, summary, None));
}

//绘制单侧主要影响卡，点击可快捷切换对应正负筛选。
#[allow(clippy::too_many_arguments)]
fn draw_top_chip(ui: &mut Ui, world: &GameWorld, c: &Citizen, rect: Rect, tag: &str, empty_label: &str,
    accent: Color32, delta_color: Color32, target_filter: ThoughtFilter, thought: Option<&ThoughtEntry>, filter: &mut ThoughtFilter) {
    let sense = if thought.is_some() { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(rect, ui.id().with(("morale_top_chip", c.id, target_filter)), sense);
    if thought.is_some() && resp.hovered() { ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand); }
    if thought.is_some() && resp.clicked() {
        *filter = if *filter == target_filter { ThoughtFilter::All } else { target_filter };
    }

    let fill = if thought.is_some() && resp.hovered() { Color32::from_rgba_unmultiplied(74, 60, 42, 228) }
        else { Color32::from_rgba_unmultiplied(54, 44, 30, 198) };
    ui.painter().rect_filled(rect, 3.0, fill);
    ui.painter().rect_stroke(rect, 3.0, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(36, 28, 18, 210)), StrokeKind::Inside);
    ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(3.5, rect.height())), 0.0, accent);

    let cy = rect.center().y;
    let tag_font = control_font(11.5);
    let tag_w = ui.painter().layout_no_wrap(tag.to_owned(), tag_font.clone(), accent).size().x;
    paint_outlined_text(ui.painter(), pos2(rect.left() + 9.0, cy), Align2::LEFT_CENTER, tag, tag_font, accent, 1.0);

    let Some(thought) = thought else {
        let font = control_font(12.0);
        let text_left = rect.left() + 16.0 + tag_w;
        let fitted = fit_text(ui.painter(), empty_label, &font, (rect.right() - 8.0 - text_left).max(0.0));
        ui.painter().text(pos2(text_left, cy), Align2::LEFT_CENTER, fitted, font, Color32::from_rgb(196, 186, 166));
        return;
    };

    let delta_font = control_font(13.0);
    let delta_str = format!("{:+}", thought.mood_delta);
    let delta_w = (ui.painter().layout_no_wrap(delta_str.clone(), delta_font.clone(), delta_color).size().x + 4.0).max(30.0);
    paint_outlined_text(ui.painter(), pos2(rect.right() - 8.0, cy), Align2::RIGHT_CENTER, &delta_str, delta_font, delta_color, 1.0);

    let mut label_right = rect.right() - 8.0 - delta_w - 6.0;
    if thought.stacks > 1 {
        let stack_font = control_font(11.5);
        let stack_str = format!("×{}", thought.stacks);
        let stack_w = ui.painter().layout_no_wrap(stack_str.clone(), stack_font.clone(), POS_COLOR).size().x + 10.0;
        let pill = Rect::from_min_max(pos2(label_right - stack_w, cy - 8.5), pos2(label_right, cy + 8.5));
        ui.painter().rect_filled(pill, 2.5, Color32::from_rgba_unmultiplied(88, 68, 24, 210));
        paint_outlined_text(ui.painter(), pill.center(), Align2::CENTER_CENTER, &stack_str, stack_font, Color32::from_rgb(255, 232, 152), 0.8);
        label_right = pill.left() - 6.0;
    }

    let label_left = rect.left() + 15.0 + tag_w;
    let label_rect = Rect::from_min_max(pos2(label_left, rect.top()), pos2(label_right.max(label_left), rect.bottom()));
    let label_font = control_font(12.5);
    let fitted = fit_text(ui.painter(), lang::label(&thought.label), &label_font, (label_rect.width() - 4.0).max(0.0));
    let p = ui.painter().with_clip_rect(label_rect.intersect(ui.clip_rect()));
    paint_outlined_text(&p, pos2(label_left, cy), Align2::LEFT_CENTER, &fitted, label_font, Color32::WHITE, 1.0);

    let hint = if *filter == target_filter { lang::tr("ui.character_sheet.click_return_all_ideas") } else { lang::tr("ui.character_sheet.clicking_see_only_such_thoughts") };
    resp.on_hover_ui(|ui| thought_tooltip_ui(ui, world, thought, Some(hint)));
}

//绘制单条想法行，时长、标题、堆叠数、影响值与底部剩余时长条分槽排布。
fn draw_thought_row(ui: &mut Ui, world: &GameWorld, c: &Citizen, filter: ThoughtFilter, idx: usize, thought: &ThoughtEntry, row: Rect) {
    let resp = ui.interact(row, ui.id().with(("thought_row", c.id, filter, idx, thought.key.as_str())), Sense::hover());
    let (accent, delta_color) = if thought.mood_delta > 0 { (GOLD_ACCENT, POS_COLOR) } else { (BLUE_ACCENT, NEG_COLOR) };
    let fill = if resp.hovered() { Color32::from_rgba_unmultiplied(78, 64, 45, 235) } else { Color32::from_rgba_unmultiplied(58, 47, 33, 215) };
    ui.painter().rect_filled(row, 3.0, fill);
    ui.painter().rect_stroke(row, 3.0, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(34, 26, 17, 220)), StrokeKind::Inside);
    ui.painter().rect_filled(Rect::from_min_size(row.min, vec2(4.0, row.height())), 0.0, accent);

    let cy = row.top() + 18.0;
    let dur_rect = Rect::from_min_max(pos2(row.left() + 10.0, cy - 10.0), pos2(row.left() + 78.0, cy + 10.0));
    ui.painter().rect_filled(dur_rect, 2.5, Color32::from_rgba_unmultiplied(36, 29, 20, 190));
    let dur_font = control_font(12.0);
    let dur_text = fit_text(ui.painter(), &format_duration_short(thought.remaining_hours), &dur_font, dur_rect.width() - 6.0);
    let dur_col = if is_permanent(thought.remaining_hours) { Color32::from_rgb(196, 186, 164) } else { Color32::from_rgb(234, 224, 200) };
    ui.painter().with_clip_rect(dur_rect.intersect(ui.clip_rect()))
        .text(dur_rect.center(), Align2::CENTER_CENTER, dur_text, dur_font, dur_col);

    let delta_font = control_font(15.0);
    let delta_text = format!("{:+}", thought.mood_delta);
    let delta_w = (ui.painter().layout_no_wrap(delta_text.clone(), delta_font.clone(), delta_color).size().x + 4.0).max(36.0);
    paint_outlined_text(ui.painter(), pos2(row.right() - 12.0, cy), Align2::RIGHT_CENTER, &delta_text, delta_font, delta_color, 1.0);

    let mut label_right = row.right() - 12.0 - delta_w - 10.0;
    if thought.stacks > 1 {
        let stack_font = control_font(12.5);
        let stack_text = format!("×{}", thought.stacks);
        let stack_w = (ui.painter().layout_no_wrap(stack_text.clone(), stack_font.clone(), POS_COLOR).size().x + 12.0).max(32.0);
        let stack_rect = Rect::from_min_max(pos2(label_right - stack_w, cy - 9.5), pos2(label_right, cy + 9.5));
        ui.painter().rect_filled(stack_rect, 2.5, Color32::from_rgba_unmultiplied(88, 68, 24, 215));
        ui.painter().rect_stroke(stack_rect, 2.5, Stroke::new(1.0_f32, Color32::from_rgb(196, 158, 72)), StrokeKind::Inside);
        paint_outlined_text(ui.painter(), stack_rect.center(), Align2::CENTER_CENTER, &stack_text, stack_font, Color32::from_rgb(255, 232, 152), 1.0);
        label_right = stack_rect.left() - 10.0;
    }

    let label_left = dur_rect.right() + 10.0;
    let label_rect = Rect::from_min_max(pos2(label_left, row.top() + 3.0), pos2(label_right.max(label_left), row.bottom() - 9.0));
    let label_font = control_font(13.5);
    let fitted = fit_text(ui.painter(), lang::label(&thought.label), &label_font, (label_rect.width() - 4.0).max(0.0));
    let p = ui.painter().with_clip_rect(label_rect.intersect(ui.clip_rect()));
    paint_outlined_text(&p, pos2(label_left, cy), Align2::LEFT_CENTER, &fitted, label_font, Color32::WHITE, 1.0);

    //仅当定义提供明确总时长时在底部独立槽位绘制剩余时长条。
    if !is_permanent(thought.remaining_hours) {
        if let Some(total) = world.resources.thoughts().thought(&thought.key).and_then(|d| d.duration_hours).filter(|&h| h > 0.0) {
            let ratio = (thought.remaining_hours / total).clamp(0.0, 1.0);
            let track = Rect::from_min_max(pos2(row.left() + 10.0, row.bottom() - 6.0), pos2(row.right() - 10.0, row.bottom() - 2.5));
            ui.painter().rect_filled(track, 1.5, Color32::from_rgba_unmultiplied(24, 19, 13, 195));
            let fill_w = track.width() * ratio;
            if fill_w > 0.5 {
                ui.painter().rect_filled(Rect::from_min_size(track.min, vec2(fill_w, track.height())), 1.5, accent);
            }
        }
    }

    resp.on_hover_ui(|ui| thought_tooltip_ui(ui, world, thought, None));
}

//绘制想法筛选、主要影响摘要与按居民和分类独立滚动的想法列表。
pub(super) fn thoughts(ui: &mut Ui, world: &GameWorld, c: &Citizen, summary: &MoraleSummary<'_>, rect: Rect) {
    let filter_id = ui.id().with(("morale_filter", c.id));
    let mut filter = ui.data(|d| d.get_temp::<ThoughtFilter>(filter_id)).unwrap_or_default();

    let bar_rect = Rect::from_min_size(rect.min, vec2(rect.width(), 28.0));
    draw_filter_and_breakdown(ui, world, c, summary, &mut filter, bar_rect);

    let top_rect = Rect::from_min_size(pos2(rect.left(), bar_rect.bottom() + 4.0), vec2(rect.width(), 26.0));
    let half_w = (top_rect.width() - 8.0) * 0.5;
    let pos_chip = Rect::from_min_size(top_rect.min, vec2(half_w, top_rect.height()));
    let neg_chip = Rect::from_min_size(pos2(pos_chip.right() + 8.0, top_rect.top()), vec2(half_w, top_rect.height()));
    draw_top_chip(ui, world, c, pos_chip, lang::tr("ui.character_sheet.max"), lang::tr("ui.character_sheet.positive_impact_time"), GOLD_ACCENT, POS_COLOR,
        ThoughtFilter::Positive, summary.top_pos, &mut filter);
    draw_top_chip(ui, world, c, neg_chip, lang::tr("ui.character_sheet.maximum_negative"), lang::tr("ui.character_sheet.negative_impact_time"), BLUE_ACCENT, NEG_COLOR,
        ThoughtFilter::Negative, summary.top_neg, &mut filter);
    ui.data_mut(|d| d.insert_temp(filter_id, filter));

    let list_rect = Rect::from_min_max(pos2(rect.left(), top_rect.bottom() + 4.0), rect.max);
    let filtered: Vec<&ThoughtEntry> = summary.sorted_all.iter().copied().filter(|t| filter.matches(t)).collect();
    let row_w = (list_rect.width() - 18.0).max(240.0);

    sh_clipped_child(ui, list_rect, |ui| {
        egui::ScrollArea::vertical().id_salt(("morale_thoughts", c.id, filter)).auto_shrink([false, false]).show(ui, |ui| {
            if filtered.is_empty() {
                let (area, _) = ui.allocate_exact_size(vec2(row_w, 40.0), Sense::hover());
                let msg = match filter {
                    ThoughtFilter::Positive => text("no_happy_thoughts"),
                    ThoughtFilter::Negative => text("no_unhappy_thoughts"),
                    ThoughtFilter::All => lang::tr("ui.character_sheet.s_mood_moment").to_owned(),
                };
                ui.painter().text(area.min + vec2(12.0, 12.0), Align2::LEFT_TOP, msg, control_font(13.5), INK);
                return;
            }
            let height = (filtered.len() as f32 * 44.0 - 2.0).max(42.0);
            let (area, _) = ui.allocate_exact_size(vec2(row_w, height), Sense::hover());
            for (j, thought) in filtered.iter().enumerate() {
                let row = Rect::from_min_size(pos2(area.left(), area.top() + j as f32 * 44.0), vec2(row_w, 42.0));
                if !ui.is_rect_visible(row) { continue; }
                draw_thought_row(ui, world, c, filter, j, thought, row);
            }
        });
    });
}
