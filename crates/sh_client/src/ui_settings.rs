use sh_assets::i18n as lang;
use egui::{Align, Context, Layout, Rect, ScrollArea, UiBuilder, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_assets::i18n::{available_languages, set_language, t};

use crate::audio::AudioEngine;
use crate::settings::GameSettings;
use crate::ui::{ScreenState, SettingsTab, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{checkbox, skin_button, skin_tab, slider, window_content};
pub(crate) mod controls;
mod graphics;
mod ace;

mod quit;
pub use quit::{QuitTarget, draw_quit_confirm};

//设置内容独立滚动，界面放大时保留底部确认区和全部页签。
pub fn draw_settings_window(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    audio: &mut AudioEngine,
    settings: &mut GameSettings,
    state: &mut UiState,
    screen: ScreenState,
    actions: &mut UiActions,
) {
    if !state.show_settings_panel {
        return;
    }
    let mut draft = state.settings_draft.take().unwrap_or_else(|| {
        //旧配置中的语言包可能已移除，按当前生效的语言显示选中项。
        settings.language = sh_assets::i18n::current_language();
        settings.clone()
    });
    let tab_height = 49.0;
    let size = vec2(660.0, (ctx.screen_rect().height() - tab_height).clamp(420.0, 845.0));
    let mut apply = false;
    let mut cancel = false;
    let dismiss = crate::ui_game_skin::fitted_modal(
        ctx, "game_settings", size + vec2(0.0, tab_height), |ui, _| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let close = window_content(ui, tex, assets, &t("ui.settings.title"), size, true, |ui, tex| {
                let bounds = ui.available_rect_before_wrap();
                let footer_height = 60.0_f32.min(bounds.height() * 0.32);
                let body = Rect::from_min_max(bounds.min, pos2(bounds.right(), bounds.bottom() - footer_height));
                let mut page = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
                page.set_clip_rect(body.intersect(ui.clip_rect()));
                ScrollArea::vertical()
                    .id_salt(state.settings_tab as u8)
                    .auto_shrink([false, false])
                    .show(&mut page, |ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 12.0);
                        match state.settings_tab {
                            SettingsTab::Graphics => {
                                ui.heading(t("ui.settings.tab_graphics"));
                                graphics::draw(ui, tex, assets, &mut draft);
                                checkbox(ui, tex, assets, lang::tr("ui.settings.borderless_fullscreen"), &mut draft.fullscreen);
                                checkbox(ui, tex, assets, lang::tr("ui.settings.show_frame_rate_rendering_stats"), &mut draft.show_perf_hud);
                                checkbox(ui, tex, assets, lang::tr("ui.settings.citizen_paths"), &mut draft.show_citizen_paths);
                                ui.label(lang::tr("ui.settings.always_show_zone_borders"));
                                for (label, enabled) in [
                                    (lang::tr("ui.settings.mining_zones"), &mut draft.zone_visibility.mining),
                                    (lang::tr("ui.settings.farm"), &mut draft.zone_visibility.farms),
                                    (lang::tr("ui.settings.stockpiles"), &mut draft.zone_visibility.stockpiles),
                                    (lang::tr("ui.settings.pasture"), &mut draft.zone_visibility.pastures),
                                    (lang::tr("ui.settings.trapping_grounds"), &mut draft.zone_visibility.trapping),
                                ] { checkbox(ui, tex, assets, label, enabled); }
                            }
                            SettingsTab::Audio => {
                                ui.heading(t("ui.settings.tab_audio"));
                                let mut preview = false;
                                for (value, label) in [
                                    (&mut draft.master_volume, lang::tr("ui.settings.master_volume")),
                                    (&mut draft.music_volume, lang::tr("ui.settings.music")),
                                    (&mut draft.sfx_volume, lang::tr("ui.settings.sound_effects")),
                                    (&mut draft.ui_volume, lang::tr("ui.settings.ui_volume")),
                                    (&mut draft.world_volume, lang::tr("ui.settings.world_volume")),
                                ] {
                                    preview |= slider(ui, label, value, 0.0..=1.0, 0.01, |v| {
                                        format!("{:.0}%", v * 100.0)
                                    })
                                    .changed();
                                }
                                preview |= checkbox(ui, tex, assets, lang::tr("ui.settings.mute"), &mut draft.muted).changed();
                                if preview {
                                    audio.apply_settings(&draft);
                                }
                                if skin_button(ui, tex, assets, lang::tr("ui.settings.preview_sound"), vec2(130.0, 48.0), false).clicked()
                                {
                                    actions.test_audio = true;
                                }
                                ui.label(lang::trf("ui.settings.now_playing", &[format_args!("{}", audio.current_bgm_label())]));
                            }
                            SettingsTab::System => {
                                ui.heading(t("ui.settings.tab_system"));
                                ui.add_space(6.0);
                                ui.label(egui::RichText::new(t("ui.settings.language")).strong());
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    for loc in available_languages() {
                                        let active = draft.language == loc.code;
                                        if skin_button(
                                            ui,
                                            tex,
                                            assets,
                                            &loc.display_name,
                                            vec2(176.0, 38.0),
                                            active,
                                        )
                                        .clicked()
                                        {
                                            set_language(&loc.code);
                                            draft.language = loc.code;
                                            actions.small_click = true;
                                        }
                                    }
                                });
                                ui.add_space(10.0);
                                checkbox(
                                    ui,
                                    tex,
                                    assets,
                                    &t("ui.settings.developer_mode"),
                                    &mut draft.dev_mode,
                                );
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    if screen != ScreenState::SelectStory
                                        && skin_button(ui, tex, assets, &t("ui.title.mods"), vec2(112.0, 44.0), false)
                                            .clicked()
                                    {
                                        state.show_mods_panel = true;
                                        actions.opened_menu = true;
                                    }
                                    if skin_button(ui, tex, assets, &t("ui.settings.logs"), vec2(156.0, 44.0), false)
                                        .clicked()
                                    {
                                        state.show_dev_log = true;
                                        actions.opened_menu = true;
                                    }
                                    if skin_button(ui, tex, assets, &t("ui.settings.open_log"), vec2(146.0, 44.0), false).clicked() {
                                        actions.open_player_log = true;
                                        actions.small_click = true;
                                    }
                                    if skin_button(ui, tex, assets, &t("ui.settings.profiler"), vec2(126.0, 44.0), false)
                                        .on_hover_text(t("ui.settings.profile_tip")).clicked() {
                                        state.show_profiler = true;
                                        actions.opened_menu = true;
                                    }
                                    if screen == ScreenState::InGame
                                        && skin_button(ui, tex, assets, &t("ui.settings.clock"), vec2(158.0, 44.0), false)
                                            .clicked()
                                    {
                                        state.show_clock_popup = true;
                                        actions.opened_menu = true;
                                    }
                                });
                            }
                            SettingsTab::Ace => ace::draw(ui, tex, assets, &mut draft),
                            SettingsTab::Gameplay => {
                                ui.heading(t("ui.settings.tab_gameplay"));
                                checkbox(ui, tex, assets, lang::tr("ui.build_designer.grid_tip"), &mut draft.building_grid);
                                checkbox(ui, tex, assets, lang::tr("ui.settings.order_workshop_items_when_construction"), &mut draft.building_auto_queue_crafters);
                                checkbox(ui, tex, assets, lang::tr("ui.settings.automatically_call_rescue_when_hearthling"), &mut draft.auto_rescue)
                                    .on_hover_text(lang::tr("ui.settings.applies_hearthlings_who_fall_after"));
                                ui.label(lang::tr("ui.settings.orders_all_craftable_doors_windows"));
                                ui.add_space(12.0);
                                checkbox(ui, tex, assets, &t("ui.settings.reduced_notifications"), &mut draft.reduced_notifications)
                                    .on_hover_text(t("ui.settings.reduced_notifications_tip"));
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(lang::tr("ui.bulletins.show_banners"));
                                    for (key, enabled) in crate::ui_bulletins::NOTICE_CATEGORIES.iter().zip(&mut draft.notification_categories) {
                                        checkbox(ui, tex, assets, lang::tr(key), enabled);
                                    }
                                });
                                ui.add_space(12.0);
                                let default = assets.vanilla.constants.default_max_citizens;
                                let mut limit = draft.population_limit.unwrap_or(default);
                                ui.horizontal(|ui| {
                                    if ui.add(egui::Slider::new(&mut limit, crate::settings::TOWN_POPULATION).logarithmic(true).text(lang::tr("ui.settings.population_limit"))).changed() {
                                        draft.population_limit = Some(limit);
                                    }
                                    if ui.button(lang::tr("ui.settings.population_default")).clicked() {
                                        draft.population_limit = None;
                                    }
                                }).response.on_hover_text(lang::tr("ui.settings.population_limit_tip"));
                                ui.add_space(12.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(lang::tr("ui.settings.inventory_limit"));
                                    let mut unlimited = draft.ace.inventory_limit.is_none();
                                    if checkbox(ui, tex, assets, lang::tr("ui.settings.inventory_unlimited"), &mut unlimited).changed() {
                                        draft.ace.inventory_limit = (!unlimited).then_some(100_000);
                                    }
                                    if let Some(limit) = &mut draft.ace.inventory_limit {
                                        ui.add(egui::Slider::new(limit, 1_200..=1_000_000_000).logarithmic(true));
                                    }
                                }).response.on_hover_text(lang::tr("ui.settings.inventory_limit_tip"));
                                ui.add_space(12.0);
                                ui.label(lang::tr("ui.settings.starting_population"));
                                ui.horizontal_wrapped(|ui| {
                                    for count in sh_sim::EmbarkConfig::SIZES {
                                        if skin_button(
                                            ui,
                                            tex,
                                            assets,
                                            &lang::trf("ui.settings.hearthlings", &[format_args!("{count}")]),
                                            vec2(80.0, 42.0),
                                            draft.default_colony_scale == count,
                                        )
                                        .clicked()
                                        {
                                            draft.default_colony_scale = count;
                                        }
                                    }
                                });
                            }
                            SettingsTab::Controls => {
                                ui.heading(t("ui.settings.tab_controls"));
                                for (value, label) in [
                                    (&mut draft.camera_pan_speed, lang::tr("ui.settings.pan_sensitivity")),
                                    (&mut draft.camera_rot_speed, lang::tr("ui.settings.rotation_sensitivity")),
                                    (&mut draft.camera_zoom_speed, lang::tr("ui.settings.zoom_sensitivity")),
                                ] {
                                    slider(ui, label, value, 0.4..=2.2, 0.1, |v| format!("{v:.1}×"));
                                }
                                controls::draw(ui, tex, assets, &mut draft, state, actions);
                            }
                        }
                    });
                let footer = Rect::from_min_max(pos2(bounds.left(), body.bottom()), bounds.max);
                let mut row = ui.new_child(
                    UiBuilder::new()
                        .max_rect(footer)
                        .layout(Layout::right_to_left(Align::Center)),
                );
                let width = ((footer.width() - 12.0) / 3.0).clamp(1.0, 124.0);
                let button_size = vec2(width, footer_height.min(54.0));
                row.spacing_mut().item_spacing.x = 5.0;
                cancel = skin_button(&mut row, tex, assets, &t("ui.settings.cancel"), button_size, false).clicked();
                apply = skin_button(&mut row, tex, assets, &t("ui.settings.ok"), button_size, false).clicked();
                if skin_button(&mut row, tex, assets, lang::tr("ui.settings.restore_defaults"), button_size, false).clicked() {
                    draft = GameSettings::default();
                    set_language(&draft.language);
                    draft.init_multiplayer_names();
                    state.hotkey_capturing = None;
                    audio.apply_settings(&draft);
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(10.0);
                let ace = assets.vanilla.constants.heatmaps.is_some();
                let width = ((size.x - 20.0) / if ace { 6.0 } else { 5.0 }).clamp(1.0, 112.0);
                for (tab, key) in [
                    (SettingsTab::Graphics, "ui.settings.tab_graphics"),
                    (SettingsTab::Audio, "ui.settings.tab_audio"),
                    (SettingsTab::System, "ui.settings.tab_system"),
                    (SettingsTab::Gameplay, "ui.settings.tab_gameplay"),
                    (SettingsTab::Controls, "ui.settings.tab_controls"),
                    (SettingsTab::Ace, "ace_tab"),
                ] {
                    if tab == SettingsTab::Ace && !ace { continue; }
                    if skin_tab(
                        ui,
                        tex,
                        assets,
                        &t(key),
                        vec2(width, tab_height),
                        state.settings_tab == tab,
                    )
                    .clicked()
                    {
                        state.settings_tab = tab;
                        state.hotkey_capturing = None;
                        actions.small_click = true;
                    }
                }
            });
            cancel |= close;
        });
    controls::dialog(ctx, tex, assets, &mut draft, state, actions);
    if apply {
        //物品、建筑和职业名称在内容加载时编译，等新目录就绪后再保存语言。
        if settings.language != draft.language {
            actions.change_language = Some(std::mem::replace(&mut draft.language, settings.language.clone()));
        }
        *settings = draft;
        actions.save_settings = true;
    } else if !(cancel || dismiss) {
        state.settings_draft = Some(draft);
        return;
    }
    state.show_settings_panel = false;
    state.hotkey_capturing = None;
    set_language(&settings.language);
    audio.apply_settings(settings);
    actions.closed_menu = true;
}

//落营后可从系统菜单翻阅本城图鉴，关书时回到同一层菜单。
pub fn draw_esc_menu(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    state: &mut UiState,
    in_town: bool,
    actions: &mut UiActions,
) {
    if !state.show_esc_menu || state.show_settings_panel || state.feedback.open || state.announcements.open
        || state.quit_request.is_some() {
        return;
    }
    let size = vec2(300.0, if in_town { 677.0 } else { 610.0 }).min(ctx.screen_rect().size());
    let response = egui::Modal::new("system_menu".into())
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            window_content(ui, tex, assets, &t("ui.esc.title"), size, false, |ui, tex| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                    let size = vec2(ui.available_width(), 61.0);
                    if skin_button(ui, tex, assets, &t("ui.esc.resume"), size, false).clicked() {
                        state.show_esc_menu = false;
                        actions.closed_menu = true;
                    }
                    ui.add_space(20.0);
                    if skin_button(ui, tex, assets, &t("ui.esc.save_load"), size, false).clicked() {
                        state.show_esc_menu = false;
                        state.show_save_panel = true;
                        actions.opened_menu = true;
                    }
                    if in_town && skin_button(ui, tex, assets, lang::tr("ui.compendium.title"), size, false).clicked() {
                        state.compendium.open = true;
                        actions.opened_menu = true;
                    }
                    if skin_button(ui, tex, assets, &t("ui.esc.settings"), size, false).clicked() {
                        state.show_settings_panel = true;
                        actions.opened_menu = true;
                    }
                    if skin_button(ui, tex, assets, lang::tr("ui.announcements.title"), size, false).clicked() {
                        state.announcements.browse();
                        actions.opened_menu = true;
                    }
                    let feedback = if state.feedback.needs_info() { "ui.feedback.reminder" } else { "ui.feedback.title" };
                    if skin_button(ui, tex, assets, lang::tr(feedback), size, false).clicked() {
                        state.feedback.open_center();
                        actions.opened_menu = true;
                    }
                    if skin_button(ui, tex, assets, &t("ui.esc.main_menu"), size, false).clicked() {
                        state.quit_request = Some(QuitTarget::Menu);
                        actions.small_click = true;
                    }
                    if skin_button(ui, tex, assets, &t("ui.esc.quit"), size, false).clicked() {
                        state.quit_request = Some(QuitTarget::Desktop);
                        actions.small_click = true;
                    }
                });
            })
        });
    if response.is_top_modal && response.should_close() {
        state.show_esc_menu = false;
        actions.closed_menu = true;
    }
}
