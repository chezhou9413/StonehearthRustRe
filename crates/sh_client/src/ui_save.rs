use sh_assets::i18n as lang;
use egui::{
    Align, Align2, Color32, Context, FontId, Id, Layout, Pos2, Rect, RichText, Sense,
    TextEdit, Ui, Vec2,
};
use sh_assets::AssetDatabase;
use sh_assets::i18n::t;
use sh_assets::palette::Season;
use sh_sim::{KingdomKind, SaveSlotMeta};

mod confirmation;
pub(crate) use confirmation::ConfirmSlot;
mod mods;
pub(crate) use mods::ModReview;

use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::tools::{self, ToolIcon};
use crate::ui_shell_kit::{
    paint_gui_title, paint_gui_well, paint_gui_window, sh_clipped_child, sh_close_button,
    sh_flat_button, sh_green_button,
};

mod list;
use list::{SaveFilterKind, SaveFilterState, draw_filter_bar, draw_save_row};

//同名存档覆盖后按图片内容刷新缓存。没有截图的存档保持文字布局。
pub(crate) fn thumbnail(ctx: &Context, meta: &SaveSlotMeta) -> Option<egui::TextureHandle> {
    if meta.thumbnail.is_empty() { return None; }
    let key = Id::new(("save_thumbnail", &meta.slot_id));
    let version = Id::new(&meta.thumbnail);
    if let Some((id, cached)) = ctx.data(|d| d.get_temp::<(Id, Option<egui::TextureHandle>)>(key))
        && id == version { return cached; }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&meta.thumbnail), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(192);
    limits.max_image_height = Some(192);
    reader.limits(limits);
    let texture = reader.decode().inspect_err(|e| log::warn!("无法读取存档 {} 的缩略图。{e}", meta.slot_id))
        .ok().map(|img| {
            let rgb = img.into_rgb8();
            let size = [rgb.width() as usize, rgb.height() as usize];
            ctx.load_texture("save_thumbnail", egui::ColorImage::from_rgb(size, &rgb), egui::TextureOptions::LINEAR)
        });
    ctx.data_mut(|d| d.insert_temp(key, (version, texture.clone())));
    texture
}

//存档列表只允许对兼容版本读取和覆盖，客机不具备完整的模拟状态。
#[allow(clippy::too_many_arguments)]
pub fn draw_original_save_view(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    slots: &[SaveSlotMeta],
    autosave_enabled: &mut bool,
    allow_save: bool,
    remote: bool,
    ui_state: &mut UiState,
    actions: &mut UiActions,
) {
    if !ui_state.show_save_panel || ui_state.show_mods_panel {
        return;
    }
    let review_profile = slots
        .iter()
        .find(|m| ui_state.selected_save_slot.as_deref() == Some(m.slot_id.as_str()))
        .filter(|m| !m.mods.is_empty() && m.version == sh_sim::SAVE_FORMAT_VERSION);
    if review_profile.is_none() {
        ui_state.save_mod_review = None;
    }
    let mut filter = SaveFilterState::load(ctx);
    if ui_state.focus_saved_slot {
        filter = SaveFilterState::default();
    }
    let mut reset_filter = false;
    let dismiss = crate::ui_game_skin::fitted_modal(ctx, "sh_original_save_view", Vec2::new(720.0, 520.0), |ui, win_r| {
        paint_gui_window(ui.painter(), ctx, tex, assets, win_r, 1.0);
        paint_gui_title(
            ui.painter(),
            ctx,
            tex,
            assets,
            Rect::from_min_size(win_r.min + Vec2::new(14.0, 8.0), Vec2::new(win_r.width() - 28.0, 38.0)),
            &if ui_state.save_mod_review.is_some() {
                lang::tr("ui.save.mods_save").to_owned()
            } else if allow_save {
                t("ui.save.title_save")
            } else {
                t("ui.save.title_load")
            },
            17.0,
            1.0,
        );
        let close_r = Rect::from_min_size(Pos2::new(win_r.right() - 42.0, win_r.top() + 12.0), Vec2::splat(26.0));
        if sh_close_button(ui, tex, close_r) {
            ui_state.show_save_panel = false;
            ui_state.save_mod_review = None;
            ui_state.save_confirmation = None;
            reset_filter = true;
            actions.closed_menu = true;
            return;
        }

        if remote {
            ui.painter().text(
                win_r.center(),
                Align2::CENTER_CENTER,
                lang::tr("ui.save.host_saves_multiplayer_progress_return"),
                FontId::proportional(16.0),
                Color32::WHITE,
            );
            return;
        }

        if let Some(slot) = review_profile.filter(|_| ui_state.save_mod_review.is_some()) {
            let review_r = Rect::from_min_max(
                Pos2::new(win_r.left() + 18.0, win_r.top() + 56.0),
                Pos2::new(win_r.right() - 18.0, win_r.bottom() - 96.0),
            );
            paint_gui_well(ui.painter(), ctx, tex, assets, review_r);
            mods::draw(ui, ctx, tex, assets, slot, review_r, !allow_save, ui_state, actions);
            return;
        }

        let toolbar_r = Rect::from_min_max(
            Pos2::new(win_r.left() + 18.0, win_r.top() + 54.0),
            Pos2::new(win_r.right() - 18.0, win_r.top() + 86.0),
        );
        let previous_query = filter.query.clone();
        let previous_kind = filter.kind;
        let visible_slots = draw_filter_bar(ui, tex, toolbar_r, slots, &mut filter, actions);

        //筛选或检索隐藏旧选中项时立即清除选中与待确认状态，防止误操作不可见存档。
        if ui_state
            .selected_save_slot
            .as_deref()
            .is_some_and(|id| !visible_slots.iter().any(|m| m.slot_id == id))
        {
            ui_state.selected_save_slot = None;
            ui_state.save_confirmation = None;
            ui_state.save_mod_review = None;
        }
        let list_r = Rect::from_min_max(
            Pos2::new(win_r.left() + 18.0, win_r.top() + 92.0),
            Pos2::new(win_r.right() - 18.0, win_r.bottom() - 96.0),
        );
        paint_gui_well(ui.painter(), ctx, tex, assets, list_r);

        sh_clipped_child(ui, list_r.shrink(10.0), |ui| {
            if slots.is_empty() {
                ui.add_space(20.0);
                ui.label(
                    RichText::new(t("ui.save.empty"))
                        .size(14.0)
                        .color(Color32::from_rgb(206, 198, 180)),
                );
            } else if visible_slots.is_empty() {
                ui.add_space(20.0);
                ui.label(
                    RichText::new(lang::tr("ui.save.saves_match_search_filters"))
                        .size(14.0)
                        .color(Color32::from_rgb(206, 198, 180)),
                );
                if filter.is_active() {
                    ui.add_space(8.0);
                    if ToolIcon::Clear.labeled(ui, tex, lang::tr("ui.save.clear_filters"), false, Vec2::new(140.0, 30.0)).clicked() {
                        filter.query.clear();
                        filter.kind = SaveFilterKind::All;
                        actions.small_click = true;
                    }
                }
            } else {
                let mut area = egui::ScrollArea::vertical().id_salt("sh_save_slots");
                if filter.kind != previous_kind || filter.query != previous_query {
                    area = area.vertical_scroll_offset(0.0);
                }
                area.show(ui, |ui| {
                    for meta in &visible_slots {
                        draw_save_row(ui, assets, meta, ui.available_width(), ui_state, actions);
                    }
                });
            }
        });

        let selected = visible_slots
            .iter()
            .copied()
            .find(|m| ui_state.selected_save_slot.as_deref() == Some(m.slot_id.as_str()));
        let profile = selected.filter(|m| !m.mods.is_empty() && m.version == sh_sim::SAVE_FORMAT_VERSION);

        //底部自定义槽名输入、自动存档开关、反馈与操作按钮。
        let auto_r = Rect::from_min_size(Pos2::new(win_r.left() + 20.0, list_r.bottom() + 8.0), Vec2::new(380.0, 24.0));
        sh_clipped_child(ui, auto_r, |ui| {
            ui.horizontal(|ui| {
                if ui.checkbox(autosave_enabled, t(if assets.vanilla.constants.heatmaps.is_some() { "ace_autosave" } else { "ui.save.autosave" })).changed() {
                    actions.save_settings = true;
                }
                if allow_save {
                    ui.add(
                        TextEdit::singleline(&mut ui_state.new_save_name)
                            .char_limit(40)
                            .hint_text(lang::tr("ui.save.new_save_name_optional"))
                            .desired_width(180.0),
                    );
                }
            });
        });

        if let Some(msg) = &ui_state.save_feedback {
            let feedback = Rect::from_min_max(
                Pos2::new(auto_r.right(), auto_r.top()),
                Pos2::new(win_r.right() - 20.0, auto_r.bottom() + 10.0),
            );
            sh_clipped_child(ui, feedback, |ui| {
                ui.add(egui::Label::new(RichText::new(msg).size(12.5).color(Color32::WHITE)).wrap())
                    .on_hover_text(msg);
            });
        }

        let btn_y = win_r.bottom() - 52.0;
        let mut x = win_r.left() + 20.0;
        let area = Rect::from_min_size(Pos2::new(x, btn_y), Vec2::new(680.0, 36.0));
        if ui_state.save_busy {
            ui.painter().text(area.center(), Align2::CENTER_CENTER, lang::tr("ui.save.saving_game"),
                FontId::proportional(15.0), Color32::WHITE);
        } else if let (Some(operation), Some(meta)) = (ui_state.save_confirmation, selected) {
            reset_filter = confirmation::confirm(ui, ctx, tex, assets, area, operation, meta, ui_state, actions);
        } else {
            let compatible = selected.is_some_and(|m| m.version == sh_sim::SAVE_FORMAT_VERSION);
            if allow_save {
                let r_new = Rect::from_min_size(Pos2::new(x, btn_y), Vec2::new(134.0, 36.0));
                if sh_green_button(ui, ctx, tex, assets, r_new, &t("ui.save.new_save"), 14.0, 0.84).clicked() {
                    actions.save_new_slot = true;
                    actions.clicked_ui = true;
                }
                x += 144.0;

                if compatible {
                    let r_ov = Rect::from_min_size(Pos2::new(x, btn_y), Vec2::new(134.0, 36.0));
                    if sh_flat_button(ui, ctx, tex, assets, r_ov, &t("ui.save.overwrite"), 13.5, 0.85, true).clicked() {
                        ui_state.save_confirmation = Some(ConfirmSlot::Overwrite);
                        actions.clicked_ui = true;
                    }
                    x += 144.0;
                }
            }

            if let Some(meta) = selected {
                let slot = meta.slot_id.clone();
                let r_ld = Rect::from_min_size(Pos2::new(x, btn_y), Vec2::new(134.0, 36.0));
                if compatible && sh_green_button(ui, ctx, tex, assets, r_ld, &t("ui.save.load"), 14.0, 0.84).clicked() {
                    if allow_save {
                        ui_state.save_confirmation = Some(ConfirmSlot::Load);
                    } else {
                        actions.load_save_slot = Some(slot);
                        ui_state.show_save_panel = false;
                        reset_filter = true;
                    }
                    actions.clicked_ui = true;
                }
                if let Some(mod_meta) = profile {
                    let r_mods = Rect::from_min_size(Pos2::new(x + 144.0, btn_y), Vec2::new(114.0, 36.0));
                    let label = if mod_meta.mods == assets.resources.active_mods {
                        lang::tr("ui.save.mod_list")
                    } else {
                        lang::tr("ui.save.compare_mods")
                    };
                    if sh_flat_button(ui, ctx, tex, assets, r_mods, label, 13.0, 0.85, true).clicked() {
                        let discovered = ui_state.scanned_mods.as_deref().unwrap_or(&assets.discovered_mods);
                        ui_state.save_mod_review = Some(ModReview::new(mod_meta, discovered, assets));
                        ui_state.save_feedback = None;
                        actions.small_click = true;
                    }
                }
                let r_del = Rect::from_min_size(Pos2::new(win_r.right() - 134.0, btn_y), Vec2::new(114.0, 36.0));
                if sh_flat_button(ui, ctx, tex, assets, r_del, &t("ui.save.delete"), 13.5, 0.85, true).clicked() {
                    ui_state.save_confirmation = Some(ConfirmSlot::Delete);
                    actions.small_click = true;
                }
            }
        }
    });
    if dismiss {
        if ui_state.save_mod_review.take().is_none() && ui_state.save_confirmation.take().is_none() {
            ui_state.show_save_panel = false;
            ui_state.save_confirmation = None;
            reset_filter = true;
        }
        actions.closed_menu = true;
    }
    if reset_filter {
        SaveFilterState::reset(ctx);
    } else {
        filter.store(ctx);
    }
}
