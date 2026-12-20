use sh_assets::i18n as lang;
use egui::{
    Align2, Color32, Context, CursorIcon, FontId, Rect, RichText, Sense, TextFormat, Ui, Vec2, pos2,
    text::LayoutJob, vec2,
};
use sh_assets::{AssetDatabase, i18n::t};
use sh_sim::{BulletinItem, GameWorld, PlayerCommand, TributeProgress};

use super::board::{
    bulletin_focus_pos, choice_button, focus_bulletin, gift_row, linked_quest, measure_choice_height, scrolling_box,
    top_safe_margin,
};
use crate::audio::SfxKind;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{WindowPosition, border_image, control_font, fitted_area, hover_sound, skin_button};
use crate::ui_shell_kit::{paint_icon_contain, paint_outlined_text, sh_clipped_child, sh_close_button};

//textillate 以十五毫秒为单位，逐字延迟系数为一点五。
const DELAY: f32 = 0.015 * 1.5;
const FADE: f32 = 1.0;
const BUTTON_FADE: f32 = 0.3;

//拆解正文中的强调标签并统计可见字数，避免原样露出标签。
fn parse_segments(message: &str) -> (Vec<(&str, bool)>, usize) {
    let mut parts = Vec::new();
    let mut rest = message;
    let mut emphasized = false;
    let mut count = 0;
    loop {
        let tag = if emphasized { "</strong>" } else { "<strong>" };
        let (part, tail) = rest.split_once(tag).map_or((rest, None), |(a, b)| (a, Some(b)));
        if !part.is_empty() {
            count += part.chars().count();
            parts.push((part, emphasized));
        }
        let Some(next) = tail else { break };
        rest = next;
        emphasized = !emphasized;
    }
    (parts, count)
}

//隐藏部分也参与排版，当前行和后续行在文字显现时不会跳动。
fn paragraph(ctx: &Context, segments: &[(&str, bool)], age: f32, char_delay: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = 524.0;
    let append = |job: &mut LayoutJob, text: &str, alpha: f32, emphasized: bool| {
        let (r, g, b) = if emphasized { (255, 212, 111) } else { (245, 238, 220) };
        job.append(text, 0.0, TextFormat {
            font_id: FontId::proportional(16.0),
            line_height: Some(24.0),
            color: Color32::from_rgba_unmultiplied(r, g, b, (255.0 * alpha) as u8),
            ..Default::default()
        });
    };
    let mut index = 0usize;
    for &(segment, emphasized) in segments {
        let mut offset = 0;
        for (start, ch) in segment.char_indices() {
            let progress = (age - index as f32 * char_delay) / FADE;
            index += 1;
            if progress >= 1.0 { continue; }
            if start > offset { append(&mut job, &segment[offset..start], 1.0, emphasized); }
            if progress <= 0.0 {
                append(&mut job, &segment[start..], 0.0, emphasized);
                offset = segment.len();
                index += segment[start..].chars().count().saturating_sub(1);
                break;
            }
            offset = start + ch.len_utf8();
            append(&mut job, &segment[start..offset], progress, emphasized);
        }
        if offset < segment.len() {
            append(&mut job, &segment[offset..], 1.0, emphasized);
        }
    }
    ctx.fonts(|fonts| fonts.layout_job(job))
}

//区分分轮收取的贡品、树精交付清单和已经发生的追缴。
pub(super) fn collection_caption(p: &TributeProgress) -> String {
    let Some((number, total)) = p.round else {
        return if p.due { lang::tr("ui.bulletins.return_wood_deliverable_required").into() }
            else if p.items.is_empty() { lang::tr("ui.bulletins.genie_didn_t_find_wood").into() }
            else { lang::tr("ui.bulletins.wood_genie_taken_away").into() };
    };
    let round = lang::trf("ui.bulletins.i_don_t_think_so", &[format_args!("{number}"), format_args!("{total}")]);
    if let Some(hours) = p.preparing_hours {
        lang::trf("ui.bulletins.sheik_will_i_ll_back", &[format_args!("{round}"), format_args!("{hours:.1}")])
    } else if p.due {
        lang::trf("ui.bulletins.sheikhs_have_returned_will_ready", &[format_args!("{round}")])
    } else { lang::trf("ui.bulletins.chief_waiting_answer_deliverable_required", &[format_args!("{round}")]) }
}

//物品使用独立的图标、名称和数量区域，长名字缩小后也不会遮挡缺口。
fn tribute_rows(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, p: &TributeProgress) {
    let ctx = ui.ctx().clone();
    let gold = Color32::from_rgb(255, 212, 111);
    let tracking = p.round.is_some() || p.due;
    ui.add(egui::Label::new(RichText::new(collection_caption(p)).size(16.0).color(gold)).wrap());
    let row_w = ui.available_width().clamp(200.0, 526.0);
    for &(id, current, count) in &p.items {
        let (row, response) = ui.allocate_exact_size(vec2(row_w, 32.0), Sense::hover());
        let icon = tex.resource_icon(&ctx, assets, id);
        let image = Rect::from_min_size(row.min + vec2(12.0, 1.0), Vec2::splat(30.0));
        paint_icon_contain(ui.painter(), image, &icon, Color32::WHITE);
        let name = &world.resources.get(id).display_name;
        let amount = if !tracking { format!("× {count}") }
            else if current < count { lang::trf("ui.bulletins.missing", &[format_args!("{current}"), format_args!("{count}"), format_args!("{}", count - current)]) }
            else { format!("{current} / {count}") };
        let measure = |s: &str| ui.painter().layout_no_wrap(s.to_owned(), control_font(16.0), gold).size().x;
        let avail_name = (row.width() - measure(&amount) - 72.0).max(40.0);
        let size = (16.0 * (avail_name / measure(name).max(1.0)).min(1.0)).clamp(11.0, 16.0);
        let ink = if tracking && current < count { Color32::from_rgb(255, 119, 88) } else { gold };
        let name_clip = Rect::from_min_max(
            pos2(row.left() + 50.0, row.top()),
            pos2(row.left() + 50.0 + avail_name, row.bottom()),
        )
        .intersect(ui.clip_rect());
        ui.painter().with_clip_rect(name_clip).text(
            row.left_center() + vec2(50.0, 0.0),
            Align2::LEFT_CENTER,
            name,
            control_font(size),
            gold,
        );
        ui.painter().text(
            row.right_center() - vec2(4.0, 0.0),
            Align2::RIGHT_CENTER,
            amount.as_str(),
            control_font(16.0),
            ink,
        );
        if p.round.is_none() && !p.due {
            response.on_hover_text(lang::trf("ui.bulletins.deducted_city_s_stock", &[format_args!("{name}"), format_args!("{amount}")]));
        } else {
            response.on_hover_text(lang::trf("ui.bulletins.only_complete_items_city_s", &[format_args!("{name}"), format_args!("{amount}")]));
        }
    }
    if p.due && !p.payable() {
        ui.add(
            egui::Label::new(
                RichText::new(lang::tr("ui.bulletins.current_available_stocks_sufficient_ready"))
                    .size(13.5)
                    .color(Color32::from_rgb(255, 142, 112)),
            )
            .wrap(),
        );
    }
}

//剧情选择由模拟端确认，继续对话时跟随原事件的新一页。
fn choose(state: &mut UiState, actions: &mut UiActions, world: &GameWorld, b: &BulletinItem, index: usize) {
    if b.choices.is_empty() {
        actions.player_commands.push(PlayerCommand::HandleBulletin { bulletin_id: b.id });
    } else {
        actions.player_commands.push(PlayerCommand::ResolveBulletin { bulletin_id: b.id, choice_idx: index as u8 });
        state.pending_visit_dialog = if b.is_town_letter() || b.is_forest_letter() || b.recipient.is_some_and(|owner| world.is_scout_letter(owner, b.id)) {
            Some((None, b.id))
        } else {
            b.ref_id.filter(|&event| b.recipient.and_then(|owner| world.dialog_bulletin(owner, event)) == Some(b.id)).map(|event| (Some(event), b.id))
        };
    }
    state.active_bulletin_id = None;
    state.story_reveal = None;
    actions.clicked_ui = true;
}

//对话框右上角悬挂立绘，长文、多赠礼与多选项均在屏幕安全区内独立滚动。
pub(super) fn draw(
    ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    b: &BulletinItem, state: &mut UiState, actions: &mut UiActions,
) {
    let just_switched = state.notifications.begin_dialog_frame(b.id);
    if just_switched {
        ctx.request_repaint();
    }
    let now = ctx.input(|i| i.time);
    if state.story_reveal.is_none_or(|(id, _)| id != b.id) {
        state.story_reveal = Some((b.id, now));
    }
    let age = (now - state.story_reveal.unwrap().1) as f32;
    let (segments, visible_chars) = parse_segments(&b.message);
    let char_delay = if visible_chars <= 1 { DELAY } else { DELAY.min(3.5 / (visible_chars - 1) as f32) };
    let text_end = if visible_chars == 0 { 0.0 } else { FADE + char_delay * (visible_chars - 1) as f32 };
    let items = b.letter_gifts(world);
    let item_step = if items.is_empty() { 0.3 } else { 0.3_f32.min(1.5 / items.len() as f32) };
    let end = text_end + items.len() as f32 * item_step;
    if age < end + BUTTON_FADE {
        ctx.request_repaint();
    }

    let tribute = b.collection_progress(world);
    let quest = linked_quest(world, b);
    let can_focus = bulletin_focus_pos(world, b).is_some();
    let body = paragraph(ctx, &segments, age, char_delay);
    let gift_header_h = if items.is_empty() { 0.0 } else { 26.0 };
    let tribute_height = tribute.as_ref().map_or(0.0, |p| {
        34.0 + 36.0 * p.items.len() as f32 + if p.due && !p.payable() { 24.0 } else { 0.0 }
    });
    let needed_content_h = (body.size().y + gift_header_h + 36.0 * items.len() as f32 + tribute_height + 12.0).max(40.0);

    let default = [t("stonehearth.ui.game.common.ok")];
    let labels = if b.choices.is_empty() { &default[..] } else { &b.choices };
    let widths: Vec<f32> = labels
        .iter()
        .map(|label| {
            (ctx.fonts(|f| f.layout_no_wrap(label.clone(), control_font(19.0), Color32::WHITE)).size().x + 40.0)
                .clamp(120.0, 550.0)
        })
        .collect();
    let horizontal_fits = widths.iter().sum::<f32>() + 8.0 * labels.len().saturating_sub(1) as f32 <= 550.0
        && labels.iter().zip(&widths).all(|(label, &w)| measure_choice_height(ctx, label, w) <= 48.5);
    let stacked = !horizontal_fits;
    let stacked_heights: Vec<f32> = labels
        .iter()
        .map(|label| measure_choice_height(ctx, label, 526.0))
        .collect();
    let total_buttons_h = if stacked {
        stacked_heights.iter().sum::<f32>() + 6.0 * labels.len().saturating_sub(1) as f32
    } else {
        48.0
    };

    let screen = ctx.available_rect();
    let top_safe = top_safe_margin(screen, 320.0);
    let bottom_safe = 20.0;
    let portrait_offset = (b.portrait_offset() as f32).clamp(-40.0, 15.0);
    let top = if b.portrait_path.is_some() {
        (205.0 - portrait_offset.min(0.0)).max(205.0)
    } else {
        42.0
    };
    let util_h = if quest.is_some() || can_focus { 34.0 } else { 0.0 };
    let chrome_h = top + 66.0 + 12.0 + util_h;
    let max_total_h = (screen.height() - top_safe - bottom_safe).max(chrome_h + 150.0);
    let inner_budget = (max_total_h - chrome_h).max(150.0);
    let buttons_h = if stacked {
        total_buttons_h.min(220.0).min((inner_budget * 0.48).max(96.0))
    } else {
        48.0
    };
    let max_content_h = (inner_budget - buttons_h).clamp(80.0, 260.0);
    let content_h = needed_content_h.clamp(40.0, max_content_h);
    let buttons_need_scroll = stacked && total_buttons_h > buttons_h + 1.0;

    let size = vec2(616.0, chrome_h + content_h + buttons_h);
    let scale = (screen.width() / size.x).min(screen.height() / size.y).min(1.0);
    let bounds = egui::emath::TSTransform::from_scaling(scale).inverse() * screen;
    let min_y = bounds.top() + (top_safe / scale).min((bounds.height() - size.y).max(0.0));
    let max_y = (bounds.bottom() - size.y - bottom_safe / scale).max(min_y);
    let start = pos2(
        (bounds.right() - size.x - 10.0).max(bounds.left()),
        (bounds.top() + 500.0 - top).clamp(min_y, max_y),
    );

    fitted_area(ctx, "sh_rpg_story_dialog", size, WindowPosition::Fixed(start), |ui, window| {
        ui.push_id(b.id, |ui| {
            let frame = Rect::from_min_max(window.min + vec2(0.0, top), window.max);
            let reveal = ui.interact(frame, ui.id().with("reveal"), Sense::click());
            ui.painter().rect_filled(frame.shrink(10.0), 0.0, Color32::from_black_alpha(179));
            if let Some(bg) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/root/css/images/gui/rpg_dialog_bg.png") {
                border_image(ui.painter(), frame, &bg, [13.0; 4], [13.0; 4], 6.0, Color32::WHITE);
            }
            if let Some(path) = &b.portrait_path && let Some(ic) = tex.subject_icon(ctx, assets, path) {
                let portrait = Rect::from_min_size(
                    frame.right_top() - vec2(200.0, 205.0 - portrait_offset),
                    Vec2::splat(200.0),
                );
                paint_icon_contain(ui.painter(), portrait, &ic, Color32::WHITE);
            }
            let heading = b.speaker_name.as_deref().filter(|s| !s.is_empty()).unwrap_or(&b.title);
            let width = if b.portrait_path.is_some() { 394.0 } else { 582.0 };
            let length = ui.painter().layout_no_wrap(heading.to_owned(), control_font(26.0), Color32::WHITE).size().x.max(1.0);
            let font_px = (26.0 * (width / length).min(1.0)).clamp(14.0, 26.0);
            let heading_clip = Rect::from_min_max(
                frame.left_top() + vec2(13.0, -top),
                frame.left_top() + vec2(13.0 + width, 2.0),
            );
            paint_outlined_text(
                &ui.painter().with_clip_rect(heading_clip.intersect(ui.clip_rect())),
                frame.left_top() + vec2(13.0, -3.0),
                Align2::LEFT_BOTTOM,
                heading,
                control_font(font_px),
                Color32::from_rgb(255, 192, 0),
                1.5,
            );
            if length > width {
                let tip_rect = Rect::from_min_max(
                    frame.left_top() + vec2(13.0, -36.0),
                    frame.left_top() + vec2(13.0 + width, 0.0),
                );
                ui.interact(tip_rect, ui.id().with("heading_tip"), Sense::hover()).on_hover_text(heading);
            }
            let close = Rect::from_min_size(frame.right_top() + vec2(-38.0, 12.0), Vec2::splat(24.0));
            if sh_close_button(ui, ctx, tex, assets, close) && !just_switched {
                state.active_bulletin_id = None;
                state.story_reveal = None;
                state.pending_visit_dialog = None;
                actions.clicked_ui = true;
                actions.extra_sfx.push(SfxKind::BulletinPageUp);
                return;
            }

            let content = Rect::from_min_size(frame.min + vec2(33.0, 33.0), vec2(550.0, content_h));
            let mut skip_clicked = reveal.clicked();
            scrolling_box(ui, content, ("dialog_body", b.id), just_switched, |ui| {
                let body_sense = if age < end { Sense::click() } else { Sense::hover() };
                let (rect, body_resp) = ui.allocate_exact_size(body.size(), body_sense);
                if age < end && body_resp.clicked() {
                    skip_clicked = true;
                }
                ui.painter().galley(rect.min, body, Color32::WHITE);
                if let Some(p) = &tribute {
                    ui.add_space(6.0);
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.multiply_opacity(((age - text_end) / BUTTON_FADE).clamp(0.0, 1.0));
                        tribute_rows(ui, tex, assets, world, p);
                    });
                }
                if !items.is_empty() {
                    ui.add_space(6.0);
                    let header_text = if let Some(expiry) = b.expires_at {
                        let minutes = ((expiry - world.sim_time).max(0.0) * 60.0 / sh_sim::calendar::SIM_SECONDS_PER_HOUR).ceil() as u32;
                        lang::trf("ui.bulletins.i_ll_write_gift_item_2", &[format_args!("{}", items.len()),
                            format_args!("{}", minutes / 60),
                            format_args!("{}", minutes % 60)])
                    } else if items.len() > 1 {
                        lang::trf("ui.bulletins.i_ll_write_gift_item", &[format_args!("{}", items.len())])
                    } else {
                        lang::tr("ui.bulletins.enclosed_gift").to_owned()
                    };
                    ui.scope(|ui| {
                        ui.multiply_opacity(((age - text_end) / item_step.max(0.1)).clamp(0.0, 1.0));
                        ui.label(RichText::new(header_text).font(control_font(15.0)).color(Color32::from_rgb(255, 192, 0)));
                    });
                    for (index, item) in items.iter().enumerate() {
                        ui.scope(|ui| {
                            ui.multiply_opacity(((age - text_end) / item_step.max(0.1) - index as f32).clamp(0.0, 1.0));
                            gift_row(ui, tex, assets, world, item, Color32::from_rgb(255, 212, 111));
                        });
                    }
                }
            });

            let mut next_top = content.bottom() + 8.0;
            let mut opened_quest = false;
            if util_h > 0.0 {
                let util_rect = Rect::from_min_size(pos2(content.left(), next_top), vec2(550.0, 28.0));
                sh_clipped_child(ui, util_rect, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if let Some(q) = quest {
                            let btn = skin_button(ui, tex, assets, lang::tr("ui.bulletins.open_message"), vec2(146.0, 28.0), true);
                            hover_sound(&btn, actions);
                            if !just_switched && btn.clicked() {
                                state.active_bulletin_id = None;
                                state.active_quest_id = Some(q.id);
                                state.pending_visit_dialog = None;
                                state.story_reveal = None;
                                actions.clicked_ui = true;
                                actions.extra_sfx.push(SfxKind::BulletinPageDown);
                                opened_quest = true;
                            }
                        }
                        if can_focus {
                            let btn = skin_button(ui, tex, assets, lang::tr("ui.bulletins.targeting"), vec2(116.0, 28.0), false);
                            hover_sound(&btn, actions);
                            if !just_switched && btn.clicked() {
                                actions.clicked_ui = true;
                                focus_bulletin(world, b, actions);
                            }
                        }
                    });
                });
                next_top += util_h;
            } else {
                next_top = content.bottom() + 12.0;
            }
            if opened_quest {
                return;
            }

            let buttons = Rect::from_min_size(pos2(content.left(), next_top), vec2(550.0, buttons_h));
            if age < end {
                let hint_resp = ui.interact(buttons, ui.id().with("skip_reveal"), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                ui.painter().text(
                    buttons.center(),
                    Align2::CENTER_CENTER,
                    lang::tr("ui.bulletins.show_all_contents_immediately_clicking"),
                    control_font(14.5),
                    Color32::from_rgba_unmultiplied(232, 218, 184, 200),
                );
                if !just_switched && (skip_clicked || hint_resp.clicked()) {
                    state.story_reveal = Some((b.id, now - f64::from(end + BUTTON_FADE)));
                    ctx.request_repaint();
                    actions.clicked_ui = true;
                    actions.small_click = true;
                }
                return;
            }

            let draw_buttons = |ui: &mut Ui| {
                ui.multiply_opacity(((age - end) / BUTTON_FADE).clamp(0.0, 1.0));
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                let mut draw = |ui: &mut Ui| {
                    for (index, label) in labels.iter().enumerate() {
                        let w = if stacked { ui.available_width() } else { widths[index] };
                        let h = if stacked { stacked_heights[index] } else { 48.0 };
                        let action = tribute.as_ref().filter(|_| index == 0);
                        let short_gold = index == 0 && world.extortion_cost(b).is_some_and(|price| world.player_gold(world.viewer) < price);
                        let disabled = short_gold || action.is_some_and(|p| p.due && !p.payable());
                        let mut response = ui
                            .add_enabled_ui(!disabled, |ui| choice_button(ui, tex, assets, label, w, h, false))
                            .inner;
                        if disabled {
                            response = response.on_disabled_hover_text(if short_gold { lang::tr("ui.bulletins.we_re_short_gold_we") }
                                else { lang::tr("ui.bulletins.inadequate_delivery_complete_items_stock") });
                        } else {
                            hover_sound(&response, actions);
                        }
                        if !just_switched && !disabled && response.clicked() {
                            if action.is_some_and(|p| p.preparing_hours.is_some()) {
                                state.active_bulletin_id = None;
                                state.story_reveal = None;
                                actions.clicked_ui = true;
                                actions.extra_sfx.push(SfxKind::BulletinPageUp);
                            } else {
                                choose(state, actions, world, b, index);
                                if action.is_some_and(|p| !p.due) { state.pending_visit_dialog = None; }
                            }
                            break;
                        }
                    }
                };
                if stacked { draw(ui); } else { ui.horizontal(draw); }
            };
            if buttons_need_scroll {
                scrolling_box(ui, buttons, ("dialog_choices", b.id), just_switched, draw_buttons);
            } else {
                sh_clipped_child(ui, buttons, draw_buttons);
            }
        });
    });
}
