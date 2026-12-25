use sh_assets::i18n as lang;
use super::board::{
    bulletin_focus_pos, choice_button, focus_bulletin, gift_row, linked_quest, measure_choice_height, scrolling_box,
    top_safe_margin,
};
use crate::audio::SfxKind;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{WindowPosition, control_font, fitted_area, hover_sound, skin_button, window_content};
use crate::ui_hud::skin;
use egui::{Color32, Context, Rect, RichText, TextFormat, Ui, pos2, text::LayoutJob, vec2};
use sh_assets::{AssetDatabase, i18n::t};
use sh_sim::{BulletinItem, BulletinKind, GameWorld, PlayerCommand};

const INK: Color32 = Color32::from_rgb(44, 28, 12);
const ACCENT_INK: Color32 = Color32::from_rgb(122, 48, 16);

//卷轴用深色强调交易双方的物品和数量，普通段落在同一行内自然换行。
fn message(ui: &mut Ui, text: &str) {
    let mut layout = LayoutJob::default();
    let mut rest = text;
    let mut emphasized = false;
    loop {
        let tag = if emphasized { "</strong>" } else { "<strong>" };
        let (part, tail) = rest.split_once(tag).map_or((rest, None), |(a, b)| (a, Some(b)));
        layout.append(part, 0.0, TextFormat {
            font_id: control_font(if emphasized { 21.0 } else { 19.0 }),
            color: if emphasized { ACCENT_INK } else { INK },
            ..Default::default()
        });
        let Some(next) = tail else { break };
        rest = next;
        emphasized = !emphasized;
    }
    ui.label(layout);
}

//通用公告使用右侧窗口、卷轴和自适应底部选择栏。只关窗不会替玩家答复商人。
pub(super) fn draw(
    ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    b: &BulletinItem, state: &mut UiState, actions: &mut UiActions,
) {
    let just_switched = state.notifications.begin_dialog_frame(b.id);
    if just_switched {
        ctx.request_repaint();
    }
    let profession = matches!(b.kind, BulletinKind::Profession { .. });
    let header = if profession { &b.message } else { &b.title };
    let quest = linked_quest(world, b);
    let can_focus = bulletin_focus_pos(world, b).is_some();
    let gifts = b.letter_gifts(world);
    let tribute = b.collection_progress(world);

    let screen = ctx.available_rect();
    let top_safe = top_safe_margin(screen, 360.0);
    let bottom_safe = 20.0;
    let size = vec2(
        588.0_f32.min((screen.width() - 20.0).max(380.0)),
        (screen.height() - top_safe - bottom_safe).clamp(360.0, 602.0),
    );
    let min_y = screen.top() + top_safe;
    let max_y = (screen.bottom() - size.y - bottom_safe).max(min_y);
    let start = pos2(
        (screen.right() - size.x - 10.0).max(screen.left() + 10.0),
        (screen.top() + 330.0).clamp(min_y, max_y),
    );

    let close = fitted_area(ctx, "sh_generic_bulletin_dialog", size, WindowPosition::TitleDrag(start), |ui, _| {
        window_content(ui, tex, assets, header, size, true, |ui, tex| {
            ui.push_id(b.id, |ui| {
                let area = ui.max_rect();
                let footer_w = (area.width() - 16.0).max(200.0);
                let has_choices = !profession && !b.resolved && !b.choices.is_empty();

                //预先测算底部选项与辅助按钮所需高度，避免多选项被截断。
                let choice_widths: Vec<f32> = if has_choices {
                    b.choices
                        .iter()
                        .map(|opt| {
                            (ctx.fonts(|f| f.layout_no_wrap(opt.clone(), control_font(19.0), Color32::WHITE))
                                .size()
                                .x
                                + 36.0)
                                .clamp(120.0, footer_w)
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                let choices_horizontal = has_choices
                    && choice_widths.iter().sum::<f32>() + 8.0 * b.choices.len().saturating_sub(1) as f32 <= footer_w
                    && b.choices
                        .iter()
                        .zip(&choice_widths)
                        .all(|(opt, &w)| measure_choice_height(ctx, opt, w) <= 48.5);
                let stacked_choice_w = (footer_w - 22.0).max(160.0);
                let stacked_heights: Vec<f32> = if has_choices && !choices_horizontal {
                    b.choices.iter().map(|opt| measure_choice_height(ctx, opt, stacked_choice_w)).collect()
                } else {
                    Vec::new()
                };
                let total_stacked_h: f32 =
                    stacked_heights.iter().sum::<f32>() + 6.0 * b.choices.len().saturating_sub(1) as f32;
                let choice_util_h = if has_choices && (quest.is_some() || can_focus) { 34.0 } else { 0.0 };
                let max_choices_h = (area.height() - 220.0 - choice_util_h).clamp(96.0, 174.0);
                let choices_h = if !has_choices {
                    0.0
                } else if choices_horizontal {
                    48.0
                } else {
                    total_stacked_h.min(max_choices_h)
                };

                let standard_two_rows = if !profession && !has_choices {
                    let mut needed = 0.0;
                    if quest.is_some() { needed += 165.0 + 8.0; }
                    if can_focus { needed += 136.0 + 8.0; }
                    if b.kind != BulletinKind::TradeOffer { needed += 116.0; }
                    needed > footer_w
                } else {
                    false
                };
                let footer_h = if has_choices {
                    choice_util_h + choices_h + 8.0
                } else if standard_two_rows {
                    106.0
                } else {
                    56.0
                };

                let footer = Rect::from_min_max(
                    pos2(area.left() + 8.0, (area.bottom() - footer_h - 4.0).max(area.top() + 140.0)),
                    pos2(area.right() - 8.0, area.bottom() - 4.0),
                );
                let scroll_top = area.top() + if profession { 0.0 } else { 8.0 };
                let scroll_bottom = (footer.top() - 8.0).max(scroll_top + 110.0);
                let scroll = if profession {
                    Rect::from_min_max(pos2(area.left() - 4.0, scroll_top), pos2(area.right() + 4.0, scroll_bottom))
                } else {
                    Rect::from_min_max(pos2(area.left() + 4.0, scroll_top), pos2(area.right() - 4.0, scroll_bottom))
                };
                skin::picture(ui, tex, assets, "stonehearth/ui/game/images/rhs_dialog_scroll.png", scroll);

                let padding = if profession { vec2(13.0, 15.0) } else { vec2(26.0, 26.0) };
                scrolling_box(ui, scroll.shrink2(padding), ("scroll_body", b.id), just_switched, |ui| {
                    ui.add(egui::Label::new(RichText::new(&b.title).font(control_font(30.0)).color(INK)).wrap());
                    ui.add_space(12.0);
                    if let BulletinKind::Profession { job, level, promotion } = b.kind {
                        if let Some(def) = b.recipient.and_then(|owner| world.job_definition(owner, job)) {
                            for perk in def.perks.iter().filter(|p| p.level == level || (promotion && p.level < level)) {
                                ability(ui, tex, assets, perk.icon_path.as_deref(), &perk.name, &perk.description);
                            }
                        }
                        if !promotion {
                            let text = &assets.vanilla.constants.job_text;
                            ability(
                                ui,
                                tex,
                                assets,
                                Some(&text.perk_icon),
                                &t(&text.perk_description),
                                "",
                            );
                        }
                    } else {
                        message(ui, &b.message);
                    }
                    if let Some(p) = &tribute {
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(super::dialog::collection_caption(p))
                                .font(control_font(17.0))
                                .color(ACCENT_INK),
                        );
                        for &(id, current, count) in &p.items {
                            let name = &world.resources.get(id).display_name;
                            let detail = if p.preparing_hours.is_some() || p.due {
                                format!("{name}：{current} / {count}")
                            } else {
                                format!("{name} × {count}")
                            };
                            ui.add(egui::Label::new(RichText::new(detail).size(15.0).color(INK)).wrap());
                        }
                    }
                    if !gifts.is_empty() {
                        ui.add_space(12.0);
                        let heading = if gifts.len() > 1 {
                            lang::trf("ui.bulletins.i_ll_write_gift_item", &[format_args!("{}", gifts.len())])
                        } else {
                            lang::tr("ui.bulletins.enclosed_gift").to_owned()
                        };
                        ui.label(RichText::new(heading).font(control_font(18.0)).color(ACCENT_INK));
                        ui.add_space(4.0);
                        for item in gifts {
                            gift_row(ui, tex, assets, world, item, INK);
                        }
                    }
                });

                skin::region(ui, footer, |ui| {
                    if let BulletinKind::Profession { promotion, .. } = b.kind {
                        ui.horizontal(|ui| {
                            let ok = skin_button(ui, tex, assets, &t("stonehearth.ui.game.common.ok"), vec2(116.0, 48.0), false);
                            hover_sound(&ok, actions);
                            if !just_switched && ok.clicked() {
                                acknowledge(b, state, actions);
                            }
                            if let Some(id) = b.zoom_to_citizen.filter(|id| world.citizens.iter().any(|c| c.id == *id)) {
                                let group = if promotion { "promote_bulletin" } else { "level_up_bulletin" };
                                let label = t(&format!("stonehearth.ui.game.bulletin.{group}.show_char_sheet"));
                                let show_w = (footer.width() - 128.0).clamp(130.0, 180.0);
                                let show = skin_button(ui, tex, assets, &label, vec2(show_w, 48.0), false);
                                hover_sound(&show, actions);
                                if !just_switched && show.clicked() {
                                    actions.focus_citizen(world, id);
                                    actions.clicked_ui = true;
                                    state.character_sheet_citizen_id = Some(id);
                                    state.character_sheet_tab = 0;
                                }
                            }
                        });
                        return;
                    }

                    if has_choices {
                        let mut choices_top = footer.top();
                        if choice_util_h > 0.0 {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if let Some(q) = quest {
                                    let btn = skin_button(ui, tex, assets, lang::tr("ui.bulletins.open_message"), vec2(146.0, 28.0), true);
                                    hover_sound(&btn, actions);
                                    if !just_switched && btn.clicked() {
                                        open_quest(q.id, state, actions);
                                    }
                                }
                                if can_focus {
                                    let btn = skin_button(ui, tex, assets, lang::tr("ui.bulletins.positioning_camera"), vec2(116.0, 28.0), false);
                                    hover_sound(&btn, actions);
                                    if !just_switched && btn.clicked() {
                                        actions.clicked_ui = true;
                                        focus_bulletin(world, b, actions);
                                    }
                                }
                            });
                            choices_top += choice_util_h;
                        }
                        let choices_rect = Rect::from_min_max(pos2(footer.left(), choices_top), footer.max);
                        let choices_need_scroll = !choices_horizontal && total_stacked_h > choices_rect.height() + 1.0;
                        let draw_choices = |ui: &mut Ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                            let mut render = |ui: &mut Ui| {
                                for (i, option) in b.choices.iter().enumerate() {
                                    let w = if choices_horizontal { choice_widths[i] } else { ui.available_width() };
                                    let h = if choices_horizontal { 48.0 } else { stacked_heights[i] };
                                    let button = choice_button(ui, tex, assets, option, w, h, false);
                                    hover_sound(&button, actions);
                                    if !just_switched && button.clicked() {
                                        actions.player_commands.push(PlayerCommand::ResolveBulletin {
                                            bulletin_id: b.id,
                                            choice_idx: i as u8,
                                        });
                                        state.active_bulletin_id = None;
                                        state.story_reveal = None;
                                        state.pending_visit_dialog = (b.kind == BulletinKind::TradeOffer && b.ref_id.is_none())
                                            .then_some((None, b.id));
                                        actions.clicked_ui = true;
                                        actions.extra_sfx.push(SfxKind::BulletinPageUp);
                                        break;
                                    }
                                }
                            };
                            if choices_horizontal {
                                ui.horizontal(render);
                            } else {
                                render(ui);
                            }
                        };
                        if choices_need_scroll {
                            scrolling_box(ui, choices_rect, ("scroll_choices", b.id), just_switched, draw_choices);
                        } else {
                            skin::region(ui, choices_rect, draw_choices);
                        }
                        return;
                    }

                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                        if let Some(q) = quest {
                            let btn = skin_button(ui, tex, assets, lang::tr("ui.bulletins.open_message"), vec2(165.0, 48.0), true);
                            hover_sound(&btn, actions);
                            if !just_switched && btn.clicked() {
                                open_quest(q.id, state, actions);
                            }
                        }
                        if can_focus {
                            let btn = skin_button(ui, tex, assets, lang::tr("ui.bulletins.positioning_camera"), vec2(136.0, 48.0), false);
                            hover_sound(&btn, actions);
                            if !just_switched && btn.clicked() {
                                actions.clicked_ui = true;
                                focus_bulletin(world, b, actions);
                            }
                        }
                        if b.kind != BulletinKind::TradeOffer {
                            let ok = skin_button(ui, tex, assets, &t("stonehearth.ui.game.common.ok"), vec2(116.0, 48.0), false);
                            hover_sound(&ok, actions);
                            if !just_switched && ok.clicked() {
                                acknowledge(b, state, actions);
                            }
                        }
                    });
                });
            });
        })
    });
    if close == Some(true) && !just_switched {
        if profession {
            acknowledge(b, state, actions);
        } else {
            state.active_bulletin_id = None;
            state.story_reveal = None;
            state.pending_visit_dialog = None;
            actions.clicked_ui = true;
            actions.extra_sfx.push(SfxKind::BulletinPageUp);
        }
    }
}

//跳转到关联活跃任务并清理当前公告窗口状态。
//公告和城镇概览共用任务清单入口。
pub(crate) fn open_quest(quest_id: u32, state: &mut UiState, actions: &mut UiActions) {
    state.active_bulletin_id = None;
    state.active_quest_id = Some(quest_id);
    state.story_reveal = None;
    state.pending_visit_dialog = None;
    actions.clicked_ui = true;
    actions.extra_sfx.push(SfxKind::BulletinPageDown);
}

//转职与升级窗口的确定和关闭都确认本封公告，查看人物详情仍保留公告。
fn acknowledge(b: &BulletinItem, state: &mut UiState, actions: &mut UiActions) {
    actions.player_commands.push(PlayerCommand::HandleBulletin { bulletin_id: b.id });
    state.active_bulletin_id = None;
    state.story_reveal = None;
    state.pending_visit_dialog = None;
    actions.clicked_ui = true;
    actions.extra_sfx.push(SfxKind::BulletinPageUp);
}

//职业专长与种族奖励共用八十像素图标栏和自适应说明栏。
fn ability(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, icon: Option<&str>, name: &str, description: &str) {
    let text_w = (ui.available_width() - 84.0).max(140.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let (slot, _) = ui.allocate_exact_size(vec2(80.0, 64.0), egui::Sense::hover());
        if let Some(image) = icon.and_then(|p| tex.get_or_load_icon(ui.ctx(), assets, p)) {
            let size = image.size_vec2().min(vec2(76.0, 64.0));
            skin::icon(ui, &image, Rect::from_center_size(slot.center(), size), Color32::WHITE);
        }
        ui.vertical(|ui| {
            ui.set_width(text_w);
            ui.add(egui::Label::new(RichText::new(name).font(control_font(24.0)).color(INK)).wrap());
            if !description.is_empty() {
                ui.add(egui::Label::new(RichText::new(description).size(16.0).color(INK)).wrap());
            }
        });
    });
    ui.add_space(20.0);
}
