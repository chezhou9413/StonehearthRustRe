use sh_assets::i18n as lang;
use egui::{Align2, Color32, Context, Frame, Pos2, Rect, Sense, Stroke, Vec2};
use sh_assets::AssetDatabase;
use sh_assets::i18n::t;
use sh_assets::manifest::ModSummary;
use sh_mods::ModRuntime;
use sh_sim::{EmbarkConfig, KingdomKind, SaveSlotMeta, StressScenario};

use super::about::draw_about;
use crate::audio::AudioEngine;
use crate::stress_bench::ConstructionTest;
use crate::ui::{AboutTab, DebugScene, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_shell_kit::{Stage1080, paint_outlined_text, sh_flat_button};

mod recent;

//绘制发布版标题画面和新游戏入口。
#[allow(clippy::too_many_arguments)]
pub fn draw_title_screen(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    scripts: &ModRuntime,
    audio: &AudioEngine,
    state: &mut UiState,
    embark: &mut EmbarkConfig,
    gpu_name: &str,
    mods: &[ModSummary],
    save_slots: &[SaveSlotMeta],
    shell_time: f32,
    actions: &mut UiActions,
) {
    let screen = ctx.screen_rect();
    let stage = Stage1080::from_screen(screen);
    let s = stage.scale;
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
        if !state.title_splash_skipped && shell_time < 2.2 {
            ui.painter().rect_filled(screen, 0.0, Color32::BLACK);
            let alpha = (shell_time / 0.6).min((2.2 - shell_time) / 0.55).clamp(0.0, 1.0);
            if let Some(logo) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/title/images/radiant.png") {
                let rect = Rect::from_center_size(screen.center(), logo.size_vec2() * s);
                ui.painter()
                    .image(logo.id(), rect, uv, Color32::from_white_alpha((alpha * 255.0) as u8));
            }
            if ui.allocate_rect(screen, Sense::click()).clicked() || ctx.input(|input| !input.keys_down.is_empty())
            {
                state.title_splash_skipped = true;
            }
            return;
        }
        state.title_splash_skipped = true;

        if let Some(tile) =
            tex.get_or_load_repeat_icon(ctx, assets, "stonehearth/ui/shell/title/images/parchment.png")
        {
            let repeats = screen.size() / (tile.size_vec2() * s);
            ui.painter().image(
                tile.id(),
                screen,
                Rect::from_min_size(Pos2::ZERO, repeats),
                Color32::WHITE,
            );
        }
        if let Some(art) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/title/images/foreground.png") {
            let fit = screen.size() / art.size_vec2();
            let size = art.size_vec2() * fit.x.max(fit.y);
            let rect = Rect::from_min_size(screen.left_bottom() - egui::vec2(0.0, size.y), size);
            ui.painter().image(art.id(), rect, uv, Color32::WHITE);
        }

        //以屏幕右边定位标题与菜单，宽屏上的插画仍贴左下角。
        let x = screen.right() - 794.0 * s;
        let offset = if let Some(slot) = save_slots.first() {
            recent::draw(ui, ctx, tex, assets, stage, x, slot, state, actions);
            310.0
        } else {
            0.0
        };
        let rect = |dx: f32, y: f32, w: f32, h: f32| {
            Rect::from_min_size(Pos2::new(x + dx * s, stage.rect.top() + (y + offset) * s), Vec2::new(w, h) * s)
        };
        if let Some(logo) =
            tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/title/images/stonehearth_logo.png")
        {
            let size = logo.size_vec2() * s;
            let corner = Pos2::new(screen.right() - 100.0 * s - size.x, stage.rect.top() + 60.0 * s);
            ui.painter()
                .image(logo.id(), Rect::from_min_size(corner, size), uv, Color32::WHITE);
        }
        let heading = rect(0.0, 220.0, 700.0, 76.0);
        ui.painter().rect_filled(heading, 0.0, Color32::from_black_alpha(153));
        ui.painter().rect_stroke(
            heading,
            0.0,
            Stroke::new(3.0 * s, Color32::BLACK),
            egui::StrokeKind::Inside,
        );
        paint_outlined_text(
            ui.painter(),
            heading.center(),
            Align2::CENTER_CENTER,
            &t("ui.title.new_game"),
            stage.font(40.0),
            Color32::WHITE,
            2.0 * s,
        );

        if crate::ui_shell_kit::title_flat_button(
            ui,
            ctx,
            tex,
            assets,
            rect(0.0, 296.0, 346.0, 64.0),
            &t("ui.title.singleplayer"),
            s,
        )
        .clicked()
        {
            actions.start_new_story = true;
            actions.opened_menu = true;
        }
        if crate::ui_shell_kit::title_flat_button(
            ui,
            ctx,
            tex,
            assets,
            rect(354.0, 296.0, 346.0, 64.0),
            &t("ui.title.trial"),
            s,
        )
        .on_hover_text(t("ui.title.trial_tip"))
        .clicked()
        {
            actions.start_trial = true;
            actions.opened_menu = true;
        }
        if sh_flat_button(
            ui,
            ctx,
            tex,
            assets,
            rect(0.0, 360.0, 700.0, 78.0),
            &t("ui.title.multiplayer"),
            40.0 * s,
            s,
            true,
        )
        .on_hover_text(t("ui.title.multiplayer_tip"))
        .clicked()
        {
            state.show_mp_join_modal = true;
            actions.opened_menu = true;
        }

        let external = mods.iter().filter(|entry| !entry.is_core).count();
        let loaded = scripts.native.packages.len();
        if sh_flat_button(
            ui,
            ctx,
            tex,
            assets,
            rect(0.0, 446.0, 346.0, 68.0),
            &t("ui.title.mods"),
            36.0 * s,
            s,
            true,
        )
        .on_hover_text(lang::trf("ui.shell.external_mods_mounted_native_libraries", &[format_args!("{external}"), format_args!("{loaded}")]))
        .clicked()
        {
            state.show_mods_panel = true;
            actions.small_click = true;
        }
        if sh_flat_button(
            ui, ctx, tex, assets, rect(354.0, 446.0, 346.0, 68.0),
            lang::tr("ui.announcements.title"), 34.0 * s, s, true,
        ).clicked() {
            state.announcements.browse();
            actions.opened_menu = true;
        }
        let feedback = if state.feedback.needs_info() { "ui.feedback.short_request" } else { "ui.feedback.short" };
        for (idx, label) in [t("ui.title.about"), t("ui.title.settings"), t(feedback), t("ui.title.quit")].iter().enumerate() {
            if sh_flat_button(
                ui,
                ctx,
                tex,
                assets,
                rect(idx as f32 * 177.0, 522.0, 169.0, 78.0),
                label,
                32.0 * s,
                s,
                true,
            )
            .clicked()
            {
                match idx {
                    0 => {
                        state.show_about_panel = true;
                        state.about_tab = AboutTab::Version;
                    }
                    1 => state.show_settings_panel = true,
                    2 => state.feedback.open_center(),
                    _ => actions.exit_app = true,
                }
                actions.small_click = true;
            }
        }

        //快速开局和压力场景放在版本徽标下方。
        let badge = Rect::from_min_size(
            screen.left_bottom() + egui::vec2(10.0, -70.0) * s,
            egui::vec2(178.0, 68.0) * s,
        );
        let response = ui
            .allocate_rect(badge, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(lang::tr("ui.shell.client_tools_quick_start_stress"));
        if let Some(icon) =
            tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/title/images/patch_notes_button.png")
        {
            ui.painter().image(
                icon.id(),
                Rect::from_min_size(badge.min, icon.size_vec2() * s),
                uv,
                Color32::WHITE,
            );
        }
        paint_outlined_text(
            ui.painter(),
            badge.left_center() + egui::vec2(72.0 * s, -10.0 * s),
            Align2::LEFT_CENTER,
            lang::tr("ui.shell.client_tools"),
            stage.font(18.0),
            Color32::WHITE,
            s,
        );
        paint_outlined_text(
            ui.painter(),
            badge.left_center() + egui::vec2(72.0 * s, 11.0 * s),
            Align2::LEFT_CENTER,
            concat!("v", env!("CARGO_PKG_VERSION")),
            stage.font(16.0),
            Color32::WHITE,
            s,
        );
        if response.clicked() {
            ui.memory_mut(|memory| memory.toggle_popup(response.id));
        }
        egui::popup_above_or_below_widget(
            ui,
            response.id,
            &response,
            egui::AboveOrBelow::Above,
            egui::PopupCloseBehavior::CloseOnClickOutside,
            |ui| {
                ui.label(format!("Rust · {gpu_name}"));
                ui.label(audio.current_bgm_label());
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    for (slot, name) in KingdomKind::choices(&assets.vanilla).enumerate() {
                        if ui.selectable_label(embark.kingdom_slot() == slot, name).clicked() {
                            embark.select_kingdom(slot, &assets.vanilla, false);
                            actions.small_click = true;
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    for b in assets.resources.biomes.iter().map(|b| b.kind) {
                        if ui.selectable_label(embark.biome == b, assets.resources.biome_label(b)).clicked() {
                            embark.select_biome(b, &assets.vanilla);
                            actions.small_click = true;
                        }
                    }
                });
                let size = egui::vec2(196.0, 39.0);
                if crate::ui_game_skin::skin_button(ui, tex, assets, lang::tr("ui.shell.quick_embark"), size, false).clicked() {
                    actions.quick_embark = true;
                    ui.memory_mut(|m| m.close_popup());
                }
                for (label, scene) in [
                    (lang::tr("ui.shell.building_test"), DebugScene::Construction(ConstructionTest::Inn)),
                    (lang::tr("ui.shell.tower_stress_test"), DebugScene::Construction(ConstructionTest::Tower)),
                    (lang::tr("ui.shell.colony_stress_test"), DebugScene::Stress(StressScenario::Colony500)),
                    (lang::tr("ui.shell.battle_stress_test_vs"), DebugScene::Stress(StressScenario::Battle500v500)),
                ] {
                    if crate::ui_game_skin::skin_button(ui, tex, assets, label, size, false).clicked() {
                        actions.start_debug_scene = Some(scene);
                        ui.memory_mut(|m| m.close_popup());
                    }
                }
                if crate::ui_game_skin::skin_button(ui, tex, assets, lang::tr("ui.shell.live_log_f11"), size, false).clicked() {
                    state.show_dev_log = true;
                    actions.opened_menu = true;
                    ui.memory_mut(|m| m.close_popup());
                }
            },
        );
        if state.title_fade < 1.0 {
            ui.painter().rect_filled(
                screen,
                0.0,
                Color32::from_black_alpha(((1.0 - state.title_fade.clamp(0.0, 1.0)) * 255.0) as u8),
            );
        }
    });
    if state.show_about_panel {
        draw_about(ctx, tex, assets, stage, state, actions);
    }
}
