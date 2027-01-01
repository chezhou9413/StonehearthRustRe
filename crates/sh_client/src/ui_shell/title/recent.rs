use sh_assets::i18n as lang;
use egui::{Align2, Color32, Context, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use sh_assets::{AssetDatabase, i18n::t};
use sh_sim::{KingdomKind, SaveSlotMeta};

use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_save::ModReview;
use crate::ui_shell_kit::{Stage1080, paint_icon_contain, paint_outlined_text, sh_flat_button, title_flat_button};

//标题页只使用最近存档头，点击继续才读取完整地图。
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ui: &mut Ui,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    stage: Stage1080,
    x: f32,
    slot: &SaveSlotMeta,
    state: &mut UiState,
    actions: &mut UiActions,
) {
    let s = stage.scale;
    let origin = Pos2::new(x, stage.rect.top() + 220.0 * s);
    let rect = |dx, dy, w, h| Rect::from_min_size(origin + egui::vec2(dx, dy) * s, Vec2::new(w, h) * s);
    let card = rect(0.0, 0.0, 700.0, 160.0);
    let painter = ui.painter().with_clip_rect(card);
    painter.rect_filled(card, 0.0, Color32::from_black_alpha(153));
    painter.rect_stroke(card, 0.0, Stroke::new(3.0 * s, Color32::BLACK), egui::StrokeKind::Inside);
    if let Some(banner) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/title/images/continue_banner.png") {
        let size = banner.size_vec2() * s;
        let banner_rect = Rect::from_min_size(card.left_bottom() + egui::vec2(10.0 * s, -size.y), size);
        paint_icon_contain(&painter, banner_rect, &banner, Color32::WHITE);
    }
    let kingdom = slot.kingdom_name.as_deref().or_else(|| KingdomKind::ALL.get(slot.kingdom_idx as usize).map(|k| k.short_label())).unwrap_or(lang::tr("ui.shell.recent_town"));
    paint_outlined_text(&painter, rect(100.0, 28.0, 300.0, 30.0).left_center(),
        Align2::LEFT_CENTER, kingdom, stage.font(20.0), Color32::WHITE, s);
    let text_width = if let Some(texture) = tex.save_thumbnail(ctx, slot) {
        paint_icon_contain(&painter, rect(551.0, 72.0, 136.0, 76.5), &texture, Color32::WHITE);
        441.0
    } else { 550.0 };
    let name = rect(100.0, 66.0, text_width, 48.0);
    paint_outlined_text(&painter.with_clip_rect(name), name.left_center(), Align2::LEFT_CENTER,
        &slot.town_name, stage.font(36.0), Color32::WHITE, 1.5 * s);
    ui.allocate_rect(name, Sense::hover()).on_hover_text(format!("{} · {}", slot.town_name, slot.slot_id));
    let date = rect(100.0, 116.0, text_width, 28.0);
    paint_outlined_text(&painter.with_clip_rect(rect(100.0, 116.0, text_width - 175.0, 28.0)), date.left_center(),
        Align2::LEFT_CENTER, &slot.date_text, stage.font(17.0), Color32::WHITE, s);
    paint_outlined_text(&painter, date.right_center(), Align2::RIGHT_CENTER,
        &crate::local_time::stamp(slot.saved_unix_secs), stage.font(17.0), Color32::WHITE, s);

    for (i, (name, label, count)) in [
        ("soldier", lang::tr("ui.shell.soldier"), slot.soldiers),
        ("crafter", lang::tr("ui.shell.crafter"), slot.crafters),
        ("worker", lang::tr("ui.shell.worker"), slot.workers),
    ].into_iter().enumerate() {
        let counter = rect(624.0 - i as f32 * 70.0, 0.0, 70.0, 70.0);
        let path = format!("stonehearth/ui/game/town/images/{name}_count_bg.png");
        if let Some(icon) = tex.get_or_load_icon(ctx, assets, &path) {
            paint_icon_contain(&painter, counter, &icon, Color32::WHITE);
        }
        let font = crate::ui_game_skin::control_font(if count >= 100 { 24.0 * s } else { 32.0 * s });
        paint_outlined_text(&painter, counter.center(), Align2::CENTER_CENTER,
            &count.to_string(), font, Color32::WHITE, 1.5 * s);
        ui.allocate_rect(counter, Sense::hover()).on_hover_text(lang::trf("ui.shell.hearthlings", &[format_args!("{label}"), format_args!("{count}")]));
    }

    let continue_rect = rect(0.0, 160.0, 700.0, 64.0);
    let compatible = slot.version == sh_sim::SAVE_FORMAT_VERSION;
    let start = if compatible {
        title_flat_button(ui, ctx, tex, assets, continue_rect, lang::tr("ui.shell.resume_game"), s)
    } else {
        sh_flat_button(ui, ctx, tex, assets, continue_rect, lang::tr("ui.shell.resume_game"), 40.0 * s, s, false)
            .on_hover_text(lang::trf("ui.shell.save_format_v_incompatible_version", &[format_args!("{}", slot.version)]))
    };
    if compatible && start.clicked() {
        state.selected_save_slot = Some(slot.slot_id.clone());
        state.save_feedback = None;
        if !slot.mods.is_empty() && slot.mods != assets.resources.active_mods {
            let discovered = state.scanned_mods.as_deref().unwrap_or(&assets.discovered_mods);
            state.save_mod_review = Some(ModReview::new(slot, discovered, assets));
            state.show_save_panel = true;
            actions.opened_menu = true;
        } else {
            actions.load_save_slot = Some(slot.slot_id.clone());
            actions.clicked_ui = true;
        }
    }
    if sh_flat_button(ui, ctx, tex, assets, rect(0.0, 224.0, 700.0, 78.0),
        &t("ui.title.load_game"), 40.0 * s, s, true).on_hover_text(t("ui.title.load_tip")).clicked()
    {
        state.save_mod_review = None;
        state.show_save_panel = true;
        actions.opened_menu = true;
    }
}
