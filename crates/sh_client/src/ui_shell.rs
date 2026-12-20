use sh_assets::i18n as lang;
mod about;
mod title;
pub use title::draw_title_screen;

use egui::{Align2, Color32, Context, Frame, Pos2, Rect, RichText, Sense, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::{EmbarkConfig, GameModeKind, KingdomKind};

use crate::ui::{StoryPickerTab, StoryStep, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_shell_kit::{
    Stage1080, paint_gui_title, paint_gui_window, paint_outlined_text, reveal_chars,
    sh_clipped_child, sh_flat_button, sh_green_button,
};

//绘制故事书的三个选项和分层插画。
pub fn draw_story_screen(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    ui_state: &mut UiState,
    embark: &mut EmbarkConfig,
    actions: &mut UiActions,
) {
    let full_uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

    Stage1080::show_page(ctx, "embark_story", |ui, stage| {
            let s = stage.scale;
            //故事书底图随逻辑画布一起缩放。
            stage.paint_backdrop(ui.painter());
            if let Some(bg) = tex.get_or_load_icon(
                ctx,
                assets,
                "stonehearth/ui/shell/select_game_story/images/background.png",
            ) {
                stage.paint_canvas(ui.painter(), &bg);
            }

            //标题和返回按钮位于书页上方。
            paint_outlined_text(
                ui.painter(),
                stage.pos(20.0, 20.0),
                Align2::LEFT_TOP,
                lang::tr("ui.shell.choose_adventure"),
                crate::ui_game_skin::control_font(36.0 * s),
                Color32::from_rgb(0xff, 0xc0, 0x00),
                (2.0 * s).max(1.0),
            );
            if sh_green_button(
                ui,
                ctx,
                tex,
                assets,
                stage.rect(1686.0, 14.0, 206.0, 48.0),
                lang::tr("ui.shell.return_title"),
                19.0 * s,
                s,
            )
            .clicked()
            {
                if !ui_state.story_biome_warning {
                    ui_state.quit_request = Some(crate::ui_settings::QuitTarget::Menu);
                    actions.small_click = true;
                }
            }

            //左侧装饰保留原图长宽比。
            if let Some(side) = tex.get_or_load_icon(
                ctx,
                assets,
                "stonehearth/ui/shell/select_game_story/images/sideblock.png",
            ) {
                ui.painter().image(side.id(), stage.rect(94.0, 126.0, 193.0, 849.0), full_uv, Color32::WHITE);
            }

            //按背景、怪物、居民、画框的顺序叠放插画。
            let pic_inner = stage.rect(1052.0, 188.0, 710.0, 730.0);
            let pic_p = ui.painter().with_clip_rect(pic_inner);
            if ui_state.story_pic_bg_alpha > 0.01
                && let Some(b_art) = tex.get_or_load_icon(ctx, assets, embark.biome.story_board_image())
            {
                let a = (ui_state.story_pic_bg_alpha.clamp(0.0, 1.0) * 255.0) as u8;
                pic_p.image(b_art.id(), pic_inner, full_uv, Color32::from_rgba_unmultiplied(255, 255, 255, a));
            }
            if ui_state.story_pic_mon_alpha > 0.01
                && embark.game_mode != GameModeKind::Peaceful
                && let Some(m_art) = tex.get_or_load_icon(ctx, assets, embark.biome.story_monster_image())
            {
                let a = (ui_state.story_pic_mon_alpha.clamp(0.0, 1.0) * 255.0) as u8;
                pic_p.image(m_art.id(), pic_inner, full_uv, Color32::from_rgba_unmultiplied(255, 255, 255, a));
            }
            if ui_state.story_pic_cit_alpha > 0.01
                && let Some(k_art) = tex.get_or_load_icon(ctx, assets, embark.kingdom.story_board_image())
            {
                let a = (ui_state.story_pic_cit_alpha.clamp(0.0, 1.0) * 255.0) as u8;
                pic_p.image(k_art.id(), pic_inner, full_uv, Color32::from_rgba_unmultiplied(255, 255, 255, a));
            }
            if let Some(border) = tex.get_or_load_icon(
                ctx,
                assets,
                "stonehearth/ui/shell/select_game_story/images/picture_boarder.png",
            ) {
                ui.painter().image(border.id(), stage.rect(1027.0, 126.0, 748.0, 850.0), full_uv, Color32::WHITE);
            }

            //三项选完后只让红字接收点击，跳过书写的整页热区随之撤掉。
            let text_box = stage.rect(327.0, 196.0, 660.0, 746.0);
            let mut begin_top = text_box.top();
            let interactive = ui_state.quit_request.is_none() && !ui_state.story_biome_warning;
            let ready = ui_state.story_step == StoryStep::Ready;
            if interactive && !ready && ui_state.story_step_time < 6.0
                && ui.interact(text_box, ui.id().with("story_text"), Sense::click()).clicked() {
                ui_state.story_step_time = 6.0;
            }

            let ink = Color32::from_rgb(18, 14, 10);
            let can_reopen = ready && interactive;
            let typed_chars = (ui_state.story_step_time * 32.0) as usize;

            sh_clipped_child(ui, text_box, |ui| {
                ui.style_mut().interaction.selectable_labels = false;
                ui.vertical(|ui| {
                    let heading = if ui_state.story_step == StoryStep::PickKingdom {
                        reveal_chars(lang::tr("ui.shell.story"), typed_chars.max(1))
                    } else {
                        lang::tr("ui.shell.story")
                    };
                    ui.label(RichText::new(heading).font(crate::ui_game_skin::control_font(50.0*s)).color(ink));
                    ui.add_space(stage.px(16.0));

                    // 第一段：派系
                    let s1_chars = if ui_state.story_step == StoryStep::PickKingdom {
                        typed_chars.saturating_sub(5)
                    } else {
                        999
                    };
                    if s1_chars > 0 || ui_state.story_step >= StoryStep::PickBiome {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(stage.px(4.0), stage.px(9.0));
                            let pre = lang::tr("ui.shell.brave_band_settlers");
                            if ui_state.story_step >= StoryStep::PickBiome {
                                ui.label(RichText::new(pre).size(stage.px(32.0)).color(ink));
                                if story_crimson_link(ui, embark.kingdom_name(&assets.vanilla), stage.px(32.0), can_reopen) {
                                    ui_state.story_popup = Some(StoryPickerTab::Kingdom);
                                    actions.small_click = true;
                                }
                                let post_full = embark.profile(&assets.vanilla).map_or_else(|| embark.kingdom.story_post_text(), |p| lang::label(&p.story));
                                let post = if ui_state.story_step == StoryStep::PickBiome {
                                    reveal_chars(post_full, typed_chars)
                                } else {
                                    post_full
                                };
                                ui.label(RichText::new(post).size(stage.px(32.0)).color(ink));
                            } else {
                                ui.label(RichText::new(reveal_chars(pre, s1_chars)).size(stage.px(32.0)).color(ink));
                                if s1_chars >= pre.chars().count() {
                                    ui.label(RichText::new("……").size(stage.px(32.0)).color(Color32::from_rgb(122, 0, 0)));
                                }
                            }
                        });
                    }

                    // 第二段：生态与难度模式
                    let post_len = embark.profile(&assets.vanilla).map_or_else(|| embark.kingdom.story_post_text(), |p| lang::label(&p.story)).chars().count();
                    let show_p2 = ui_state.story_step > StoryStep::PickBiome
                        || (ui_state.story_step == StoryStep::PickBiome && typed_chars >= post_len);
                    if show_p2 {
                        ui.add_space(stage.px(16.0));
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(stage.px(4.0), stage.px(9.0));
                            let p2_pre = lang::tr("ui.shell.seeking_land_adventure_they_set");
                            if ui_state.story_step >= StoryStep::PickGameMode {
                                ui.label(RichText::new(p2_pre).size(stage.px(32.0)).color(ink));
                                if story_crimson_link(ui, if embark.biome.slot < 3 { embark.biome.story_phrase() } else { assets.resources.biome_label(embark.biome) }, stage.px(32.0), can_reopen) {
                                    ui_state.story_popup = Some(StoryPickerTab::Biome);
                                    actions.small_click = true;
                                }
                                let mid = lang::tr("ui.shell.place_destined");
                                if ui_state.story_step == StoryStep::Ready {
                                    ui.label(RichText::new(mid).size(stage.px(32.0)).color(ink));
                                    if story_crimson_link(ui, embark.game_mode.story_phrase(), stage.px(32.0), can_reopen) {
                                        ui_state.story_popup = Some(StoryPickerTab::GameMode);
                                        actions.small_click = true;
                                    }
                                    let end_txt = reveal_chars("。", typed_chars.max(1));
                                    ui.label(RichText::new(end_txt).size(stage.px(32.0)).color(ink));
                                } else {
                                    ui.label(RichText::new(reveal_chars(mid, typed_chars)).size(stage.px(32.0)).color(ink));
                                    if typed_chars >= mid.chars().count() {
                                        ui.label(RichText::new("……").size(stage.px(32.0)).color(Color32::from_rgb(122, 0, 0)));
                                    }
                                }
                            } else {
                                let sub = typed_chars.saturating_sub(post_len);
                                ui.label(RichText::new(reveal_chars(p2_pre, sub)).size(stage.px(32.0)).color(ink));
                                if sub >= p2_pre.chars().count() {
                                    ui.label(RichText::new("……").size(stage.px(32.0)).color(Color32::from_rgb(122, 0, 0)));
                                }
                            }
                        });
                    }

                    begin_top = ui.cursor().top() + 50.0*s;
                });
            });

            //三个选项确定后允许进入选人。
            if can_reopen && ui_state.story_popup.is_none() {
                let ready_alpha = (ui_state.story_step_time / 0.35).clamp(0.0, 1.0);
                if ready_alpha > 0.05
                    && sh_flat_button(
                        ui,
                        ctx,
                        tex,
                        assets,
                        Rect::from_min_size(Pos2::new(text_box.left(), begin_top.min(text_box.bottom()-78.0*s)), Vec2::new(text_box.width(),78.0*s)),
                        lang::tr("ui.shell.choose_hearthlings"),
                        40.0 * s,
                        s,
                        true,
                    )
                    .clicked()
                {
                    if embark.biome != embark.home_biome(&assets.vanilla) {
                        ui_state.story_biome_warning = true;
                        actions.small_click = true;
                    } else {
                        actions.goto_roster = true;
                        actions.opened_menu = true;
                    }
                }
            }

            //按当前段落或玩家重新打开的选项显示选择卡。
            if interactive && ui_state.story_popup.is_some()
                && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                ui_state.story_popup = None;
                actions.closed_menu = true;
            }
            let auto_picker_ready = match ui_state.story_step {
                StoryStep::PickKingdom => ui_state.story_step_time >= 0.45,
                StoryStep::PickBiome => ui_state.story_step_time >= 0.55,
                StoryStep::PickGameMode => ui_state.story_step_time >= 0.35,
                StoryStep::Ready => false,
            };
            let active_picker = ui_state.story_popup.or(if auto_picker_ready {
                match ui_state.story_step {
                    StoryStep::PickKingdom => Some(StoryPickerTab::Kingdom),
                    StoryStep::PickBiome => Some(StoryPickerTab::Biome),
                    StoryStep::PickGameMode => Some(StoryPickerTab::GameMode),
                    StoryStep::Ready => None,
                }
            } else {
                None
            });

            if let Some(tab) = active_picker && interactive {
                let (pop_y, title) = match tab {
                    StoryPickerTab::Kingdom => (350.0, lang::tr("ui.shell.choose_kingdom")),
                    StoryPickerTab::Biome => (615.0, lang::tr("ui.shell.choose_land")),
                    StoryPickerTab::GameMode => (650.0, lang::tr("ui.shell.choose_game_mode")),
                };
                let pop_rect = stage.rect(330.0, pop_y, 750.0, 344.0);
                let _pop_block = ui.allocate_rect(pop_rect, Sense::click());
                paint_gui_window(ui.painter(), ctx, tex, assets, pop_rect, s);
                paint_outlined_text(
                    ui.painter(),
                    Pos2::new(pop_rect.left() + stage.px(20.0), pop_rect.top() + stage.px(28.0)),
                    Align2::LEFT_CENTER,
                    title,
                    crate::ui_game_skin::control_font(30.0 * s),
                    Color32::from_rgb(0xff, 0xc0, 0x00),
                    (1.5 * s).max(1.0),
                );

                let card_w = 240.0;
                let card_h = 281.0;
                let gap = 3.0;
                let start_x = 343.0;
                let start_y = pop_y + 56.0;

                let page_for = |ui: &mut egui::Ui, id: &str, count: usize, selected: usize| {
                    let pages = count.div_ceil(3);
                    let key = ui.id().with(id);
                    let mut page = ui.data(|d| d.get_temp::<usize>(key)).unwrap_or(selected / 3).min(pages - 1);
                    if pages > 1 {
                        let rect = stage.rect(910.0, pop_y + 9.0, 150.0, 36.0);
                        if ui.put(rect, egui::Button::new(lang::trf("ui.shell.next", &[format_args!("{}", page + 1), format_args!("{}", pages)]))).clicked() {
                            page = (page + 1) % pages;
                            ui.data_mut(|d| d.insert_temp(key, page));
                        }
                    }
                    page
                };
                match tab {
                    StoryPickerTab::Kingdom => {
                        let count = KingdomKind::ALL.len() + assets.vanilla.kingdoms.len();
                        let page = page_for(ui, "kingdom_page", count, embark.kingdom_slot());
                        for (i, slot) in (page * 3..count).take(3).enumerate() {
                            let r = stage.rect(start_x + i as f32 * (card_w + gap), start_y, card_w, card_h);
                            let desc;
                            let (card, name, details) = if let Some(&k) = KingdomKind::ALL.get(slot) {
                                desc = format!("{}\n{}", k.description(), k.starting_specialty());
                                (k.card_image(), k.label(), desc.as_str())
                            } else {
                                let p = &assets.vanilla.kingdoms[slot - KingdomKind::ALL.len()];
                                (p.card.as_str(), lang::label(&p.name), lang::label(&p.description))
                            };
                            if draw_story_picker_card(ui, ctx, tex, assets, r, s, card, name, details) {
                                if embark.roster_kingdom.is_none() || slot != embark.kingdom_slot() {
                                    embark.select_kingdom(slot, &assets.vanilla, ready);
                                    let key = ui.id().with("biome_page");
                                    ui.data_mut(|d| d.remove::<usize>(key));
                                }
                                ui_state.story_popup = None;
                                if ui_state.story_step == StoryStep::PickKingdom {
                                    ui_state.story_step = StoryStep::PickBiome;
                                    ui_state.story_step_time = 0.0;
                                    actions.play_story_writing = Some(2);
                                }
                                actions.small_click = true;
                            }
                        }
                    }
                    StoryPickerTab::Biome => {
                        let home = embark.home_biome(&assets.vanilla);
                        let entries = &assets.resources.biomes;
                        let page = page_for(ui, "biome_page", entries.len(), embark.biome.slot as usize);
                        for (i, entry) in entries.iter().skip(page * 3).take(3).enumerate() {
                            let b = entry.kind;
                            let ecology = assets.vanilla.ecology.biome(b);
                            let r = stage.rect(start_x + i as f32 * (card_w + gap), start_y, card_w, card_h);
                            let name = if b == home {
                                lang::trf("ui.shell.recommended", &[format_args!("{}", assets.resources.biome_label(b))])
                            } else {
                                assets.resources.biome_label(b).to_string()
                            };
                            let def_s = ecology.default_starting_season;
                            let full_desc = lang::trf("ui.shell.ndefault_start_days", &[format_args!("{}", if b.slot < 3 { b.description() } else { &ecology.description }),
                                    format_args!("{}", ecology.season_config(def_s).display_name),
                                    format_args!("{}", ecology.season_config(def_s).duration_days)]);
                            if draw_story_picker_card(ui, ctx, tex, assets, r, s, &entry.card, &name, &full_desc) {
                                if !ready || b != embark.biome {
                                    embark.select_biome(b);
                                    embark.starting_season = def_s;
                                }
                                ui_state.story_popup = None;
                                if ui_state.story_step == StoryStep::PickBiome {
                                    ui_state.story_step = StoryStep::PickGameMode;
                                    ui_state.story_step_time = 0.0;
                                    actions.play_story_writing = Some(3);
                                }
                                actions.small_click = true;
                            }
                        }
                    }
                    StoryPickerTab::GameMode => {
                        for (i, m) in GameModeKind::ALL.iter().copied().enumerate() {
                            let r = stage.rect(start_x + i as f32 * (card_w + gap), start_y, card_w, card_h);
                            if draw_story_picker_card(ui, ctx, tex, assets, r, s, m.card_image(), m.label(), m.description()) {
                                embark.game_mode = m;
                                ui_state.story_popup = None;
                                if ui_state.story_step != StoryStep::Ready {
                                    ui_state.story_step = StoryStep::Ready;
                                    ui_state.story_step_time = 0.0;
                                }
                                actions.small_click = true;
                            }
                        }
                    }
                }
            }

        });
    if ui_state.story_biome_warning && ui_state.quit_request.is_none() {
        draw_biome_warning(ctx, tex, assets, embark, ui_state, actions);
    }
}

//生态确认单独占用弹窗层，正文、选项卡和后方快捷键都不会收到同一击。
fn draw_biome_warning(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    embark: &EmbarkConfig,
    state: &mut UiState,
    actions: &mut UiActions,
) {
    let screen = ctx.screen_rect();
    if !screen.is_positive() {
        return;
    }
    let scale = Stage1080::from_screen(screen).scale;
    let dialog = egui::Modal::new("embark_biome_warning".into()).frame(Frame::NONE).show(ctx, |ui| {
        let (outer, _) = ui.allocate_exact_size(Vec2::new(530.0, 270.0) * scale, Sense::hover());
        let at = |x, y, w, h| Rect::from_min_size(outer.min + egui::vec2(x, y) * scale, egui::vec2(w, h) * scale);
        paint_gui_window(ui.painter(), ctx, tex, assets, outer, scale);
        paint_gui_title(ui.painter(), ctx, tex, assets, at(0.0,0.0,530.0,52.0), lang::tr("ui.shell.challenging_biome"), 24.0 * scale, scale);
        sh_clipped_child(ui, at(26.0,66.0,478.0,118.0), |ui| {
            ui.label(RichText::new(lang::trf("ui.shell.best_suited_settling_will_make", &[format_args!("{}", embark.kingdom_name(&assets.vanilla)),
                format_args!("{}", assets.resources.biome_label(embark.home_biome(&assets.vanilla))),
                format_args!("{}", assets.resources.biome_label(embark.biome))]))
                .size(20.0 * scale).color(Color32::WHITE));
        });
        let confirm = sh_green_button(ui, ctx, tex, assets, at(55.0,198.0,190.0,52.0), lang::tr("ui.shell.continue"), 20.0 * scale, scale).clicked();
        let cancel = sh_green_button(ui, ctx, tex, assets, at(285.0,198.0,190.0,52.0), lang::tr("ui.shell.cancel"), 20.0 * scale, scale).clicked();
        (confirm, cancel)
    });
    let (confirm, cancel) = dialog.inner;
    if confirm || cancel || (dialog.is_top_modal && dialog.should_close()) {
        state.story_biome_warning = false;
        actions.goto_roster = confirm;
        actions.opened_menu = confirm;
        actions.closed_menu = !confirm;
    }
}

//红字按实际换行分配点击区域，悬停时整段一起变亮。
fn story_crimson_link(ui: &mut egui::Ui, text: &str, font_px: f32, clickable: bool) -> bool {
    let sense = if clickable { Sense::click() } else { Sense::hover() };
    let (pos, galley, resp) = egui::Label::new(RichText::new(text).size(font_px))
        .sense(sense).layout_in_ui(ui);
    let color = if clickable && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        Color32::from_rgb(0xee, 0x27, 0x27)
    } else {
        Color32::from_rgb(0x7a, 0, 0)
    };
    ui.painter().galley_with_override_text_color(pos, galley, color);
    clickable && resp.clicked()
}

//按素材原始宽高比绘制故事书选择卡。
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_story_picker_card(ui: &mut egui::Ui, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
    rect: Rect, scale: f32, img_path: &str, title: &str, desc: &str) -> bool {
    let response = ui.allocate_rect(rect, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(143, 120, 70, 77));
    }
    let padding = 5.0 * scale;
    let inner = rect.shrink2(egui::vec2(2.0 * padding, padding));
    let painter = ui.painter().with_clip_rect(inner);
    let gold = Color32::from_rgb(255, 192, 0);
    let name = painter.layout(title.to_owned(), crate::ui_game_skin::control_font(16.0 * scale), gold, inner.width());
    let body = painter.layout(desc.to_owned(), egui::FontId::proportional(14.0 * scale), Color32::WHITE, inner.width());
    let art_height = (inner.height() - name.size().y - body.size().y - 2.0 * padding)
        .clamp(0.0, 180.0 * scale);
    let mut text_top = inner.top();
    if let Some(image) = tex.get_or_load_icon(ctx, assets, img_path) {
        let fit = (inner.width() / image.size_vec2().x).min(art_height / image.size_vec2().y);
        let size = image.size_vec2() * fit;
        let art = Rect::from_min_size(Pos2::new(rect.center().x - size.x * 0.5, text_top), size);
        ui.painter().image(image.id(), art, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        text_top = art.bottom() + padding;
    }
    let text = egui::pos2(inner.left(), text_top);
    let body_top = text + egui::vec2(0.0, name.size().y + padding);
    painter.galley(text, name, gold);
    painter.galley(body_top, body, Color32::WHITE);
    response.clicked()
}
