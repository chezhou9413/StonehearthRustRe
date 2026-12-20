use egui::{Align, Context, Layout, Rect, ScrollArea, UiBuilder, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_assets::i18n::{available_languages, set_language, t};

use crate::audio::AudioEngine;
use crate::settings::GameSettings;
use crate::ui::{ScreenState, SettingsTab, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{checkbox, skin_button, skin_tab, slider, window_content};
pub(crate) mod controls;

mod quit;
pub use quit::{QuitTarget, draw_quit_confirm};

//按 settingsDiv 布局，内容在窗内滚动，五个页签紧贴窗框下沿。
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
    let available = ctx.screen_rect().size();
    let tab_height = 49.0_f32.min(available.y * 0.15);
    let size = vec2(660.0_f32.min(available.x), 845.0_f32.min(available.y - tab_height));
    let mut apply = false;
    let mut cancel = false;
    let response = egui::Modal::new("game_settings".into())
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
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
                                ui.label("界面比例");
                                ui.horizontal_wrapped(|ui| {
                                    for percent in [75, 90, 100, 110, 125, 150] {
                                        if skin_button(
                                            ui,
                                            tex,
                                            assets,
                                            &format!("{percent}%"),
                                            vec2(66.0, 36.0),
                                            draft.hud_scale_percent == percent,
                                        )
                                        .clicked()
                                        {
                                            draft.hud_scale_percent = percent;
                                        }
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    checkbox(ui, tex, assets, "实时阴影", &mut draft.shadows_enabled);
                                    checkbox(ui, tex, assets, "环境光遮蔽", &mut draft.ssao);
                                    checkbox(ui, tex, assets, "泛光", &mut draft.bloom);
                                    checkbox(ui, tex, assets, "抗锯齿", &mut draft.smaa);
                                });
                                checkbox(ui, tex, assets, "无边框全屏", &mut draft.fullscreen);
                                checkbox(ui, tex, assets, "显示帧率与渲染统计", &mut draft.show_perf_hud);
                                ui.label("始终显示区域边界");
                                for (label, enabled) in [
                                    ("挖掘区", &mut draft.zone_visibility.mining),
                                    ("农田", &mut draft.zone_visibility.farms),
                                    ("存储区", &mut draft.zone_visibility.stockpiles),
                                    ("牧场", &mut draft.zone_visibility.pastures),
                                    ("捕猎区", &mut draft.zone_visibility.trapping),
                                ] { checkbox(ui, tex, assets, label, enabled); }
                            }
                            SettingsTab::Audio => {
                                ui.heading(t("ui.settings.tab_audio"));
                                let mut preview = false;
                                for (value, label) in [
                                    (&mut draft.master_volume, "主音量"),
                                    (&mut draft.music_volume, "音乐"),
                                    (&mut draft.sfx_volume, "音效"),
                                ] {
                                    preview |= slider(ui, label, value, 0.0..=1.0, 0.01, |v| {
                                        format!("{:.0}%", v * 100.0)
                                    })
                                    .changed();
                                }
                                preview |= checkbox(ui, tex, assets, "静音", &mut draft.muted).changed();
                                if preview {
                                    audio.apply_settings(&draft);
                                }
                                if skin_button(ui, tex, assets, "试听音效", vec2(130.0, 48.0), false).clicked()
                                {
                                    actions.test_audio = true;
                                }
                                ui.label(format!("当前配乐　{}", audio.current_bgm_label()));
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
                            SettingsTab::Gameplay => {
                                ui.heading(t("ui.settings.tab_gameplay"));
                                checkbox(ui, tex, assets, "开工时自动向工坊下单", &mut draft.building_auto_queue_crafters);
                                checkbox(ui, tex, assets, "居民倒地时自动呼叫救援", &mut draft.auto_rescue)
                                    .on_hover_text("仅影响之后倒地的居民。选中伤员可单独呼叫或取消救援。");
                                ui.label("按整张图纸追加可制作的门窗、家具和建材订单，不扣除库存和已排工单。关闭后保留已有订单。");
                                ui.add_space(12.0);
                                checkbox(ui, tex, assets, &t("ui.settings.reduced_notifications"), &mut draft.reduced_notifications);
                                ui.label(t("ui.settings.reduced_notifications_tip"));
                                ui.add_space(12.0);
                                ui.label("默认开局人口");
                                ui.horizontal_wrapped(|ui| {
                                    for count in [5, 20, 50] {
                                        if skin_button(
                                            ui,
                                            tex,
                                            assets,
                                            &format!("{count} 人"),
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
                                    (&mut draft.camera_pan_speed, "平移灵敏度"),
                                    (&mut draft.camera_rot_speed, "旋转灵敏度"),
                                    (&mut draft.camera_zoom_speed, "缩放灵敏度"),
                                ] {
                                    slider(ui, label, value, 0.4..=2.2, 0.1, |v| format!("{v:.1}×"));
                                }
                                controls::draw(ui, tex, assets, &mut draft, state, actions);
                                egui::Grid::new("map_bindings").spacing(vec2(30.0, 8.0)).show(ui, |ui| {
                                    for (label, key) in [
                                        ("平移", "W A S D / 方向键"),
                                        ("旋转", "按住鼠标右键 / Q E"),
                                        ("自定义挖掘", "N"),
                                        ("调节挖掘宽度", "Shift + 滚轮"),
                                        ("调节挖掘深度", "Alt + 滚轮 / [ ]"),
                                        ("划定区域", "Z"),
                                        ("减去挖掘范围", "Ctrl + 拖选"),
                                        ("切换建筑视图", "V"),
                                        ("切换地下视图", "X"),
                                        ("切换地层剖面", "\\"),
                                        ("调节地层高度", "[ ] 每次五格，Ctrl + [ ] 每次一格"),
                                        ("查看日志", "F11"),
                                        ("性能分析", "Ctrl+F11"),
                                        ("开发者模式", "F12"),
                                        ("选择 / 退出当前工具", "鼠标右键 / Esc"),
                                    ] {
                                        ui.label(label);
                                        ui.label(key);
                                        ui.end_row();
                                    }
                                });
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
                if skin_button(&mut row, tex, assets, "恢复默认", button_size, false).clicked() {
                    draft = GameSettings::default();
                    set_language(&draft.language);
                    state.hotkey_capturing = None;
                    audio.apply_settings(&draft);
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(10.0);
                let width = ((size.x - 20.0) / 5.0).clamp(1.0, 112.0);
                for (tab, key) in [
                    (SettingsTab::Graphics, "ui.settings.tab_graphics"),
                    (SettingsTab::Audio, "ui.settings.tab_audio"),
                    (SettingsTab::System, "ui.settings.tab_system"),
                    (SettingsTab::Gameplay, "ui.settings.tab_gameplay"),
                    (SettingsTab::Controls, "ui.settings.tab_controls"),
                ] {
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
            close
        });
    let dismiss = response.is_top_modal && response.should_close();
    controls::dialog(ctx, tex, assets, &mut draft, state, actions);
    if apply {
        *settings = draft;
        actions.save_settings = true;
    } else if !(cancel || response.inner || dismiss) {
        state.settings_draft = Some(draft);
        return;
    }
    state.show_settings_panel = false;
    state.hotkey_capturing = None;
    set_language(&settings.language);
    audio.apply_settings(settings);
    actions.closed_menu = true;
}

//系统菜单沿用 300 像素窗口与继续按钮下方的额外间距。
pub fn draw_esc_menu(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    state: &mut UiState,
    actions: &mut UiActions,
) {
    if !state.show_esc_menu || state.show_settings_panel || state.quit_request.is_some() {
        return;
    }
    let size = vec2(300.0, 476.0).min(ctx.screen_rect().size());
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
                    if skin_button(ui, tex, assets, &t("ui.esc.settings"), size, false).clicked() {
                        state.show_settings_panel = true;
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
