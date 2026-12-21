use sh_assets::i18n as lang;
use egui::{Align2, Color32, Context, Order, Pos2, Rect, RichText, ScrollArea, Sense, Vec2};
use sh_assets::AssetDatabase;
use sh_assets::logger::{self, LogLevel};
use sh_assets::palette::Season;
use sh_sim::{CampKind, DevAction, GameWorld, WeatherKind};

use crate::renderer::RenderStats;
use crate::settings::GameSettings;
use crate::ui::{ScreenState, SelectedTarget, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{
    SkinButtonStyle, WindowPosition, control_font, game_window, skin_button_variant,
    skin_section_bar,
};
use crate::ui_hud::skin;
use crate::ui_shell_kit::{paint_gui_window, paint_outlined_text, sh_close_button};

mod units;
pub(crate) use units::UnitTools;

const ICON_ALERT: &str = "stonehearth/ui/game/bulletin/bulletin_notification/images/alert_icon.png";
const ICON_QUEST: &str = "stonehearth/ui/game/bulletin/bulletin_notification/images/quest_icon.png";
const ICON_SEARCH: &str = "stonehearth/ui/game/modes/build_mode/building_templates/images/search_icon.png";

const BAR_Y: f32 = 6.0;
const BAR_HEIGHT: f32 = 46.0;

//建筑模式和城镇警戒共用开发者栏实际占用的高度。
pub(crate) fn toolbar_space(enabled: bool) -> f32 {
    if enabled { BAR_HEIGHT + 2.0 * BAR_Y } else { 0.0 }
}

//顶部开发者工具栏，可通过 F12 或设置开关。
#[allow(clippy::too_many_arguments)]
pub fn draw_dev_tools(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    screen: ScreenState,
    selected: Option<SelectedTarget>,
    remote: bool,
    hover_cell: Option<glam::IVec3>,
    fps: f32,
    stats: RenderStats,
    settings: &mut GameSettings,
    state: &mut UiState,
    actions: &mut UiActions,
) {
    if !settings.dev_mode || screen == ScreenState::InGame && state.dev_toolbar_hidden {
        state.dev_units.reset();
        return;
    }

    let screen_r = ctx.screen_rect();
    let (errs, warns, _) = logger::counts();
    let in_game = screen == ScreenState::InGame;
    let bar_w = if in_game { 790.0_f32 } else { 422.0_f32 }.min(screen_r.width() - 24.0);
    let bar_h = BAR_HEIGHT;
    let bar_pos = Pos2::new(screen_r.center().x - bar_w * 0.5, screen_r.top() + BAR_Y);

    egui::Area::new("sh_dev_bar".into())
        .order(Order::Foreground)
        .fixed_pos(bar_pos)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(bar_w, bar_h), Sense::click());
            paint_gui_window(ui.painter(), ctx, tex, assets, rect, 1.0);

            skin::region(ui, rect.shrink2(Vec2::new(10.0, 6.0)), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                    if let Some(ic) = tex.get_or_load_icon(ctx, assets, if errs > 0 { ICON_ALERT } else { ICON_QUEST }) {
                        skin::icon(ui, &ic, ir, Color32::WHITE);
                    }
                    let (tr, _) = ui.allocate_exact_size(Vec2::new(52.0, 30.0), Sense::hover());
                    paint_outlined_text(
                        ui.painter(),
                        tr.center(),
                        Align2::CENTER_CENTER,
                        lang::tr("ui.dev_tools.developer"),
                        control_font(14.5),
                        Color32::from_rgb(255, 204, 58),
                        1.5,
                    );

                    let log_style = if errs > 0 {
                        SkinButtonStyle::Red
                    } else if warns > 0 {
                        SkinButtonStyle::Warn
                    } else if state.show_dev_log {
                        SkinButtonStyle::Gold
                    } else {
                        SkinButtonStyle::Metal
                    };
                    if skin_button_variant(
                        ui,
                        tex,
                        assets,
                        &lang::trf("ui.dev_tools.log", &[format_args!("{errs}"), format_args!("{warns}")]),
                        Vec2::new(98.0, 31.0),
                        log_style,
                    )
                    .on_hover_text(lang::tr("ui.dev_tools.view_log_f11"))
                    .clicked()
                    {
                        state.show_dev_log = !state.show_dev_log;
                        actions.small_click = true;
                    }
                    if skin_button_variant(ui, tex, assets, lang::tr("ui.dev_tools.profiler"), Vec2::new(92.0, 31.0),
                        if state.show_profiler { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal })
                        .on_hover_text(lang::tr("ui.dev_tools.performance_analyzer_ctrl_f")).clicked() {
                        state.show_profiler = !state.show_profiler;
                        actions.small_click = true;
                    }

                    if in_game {
                        if skin_button_variant(
                            ui,
                            tex,
                            assets,
                            lang::tr("ui.dev_tools.debug_action"),
                            Vec2::new(84.0, 31.0),
                            if state.show_dev_actions { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal },
                        )
                        .on_hover_text(lang::tr("ui.dev_tools.adjustment_resources_hearthlings_buildings_weath"))
                        .clicked()
                        {
                            state.show_dev_actions = !state.show_dev_actions;
                            actions.small_click = true;
                        }
                        if skin_button_variant(
                            ui,
                            tex,
                            assets,
                            lang::tr("ui.dev_tools.viewer"),
                            Vec2::new(72.0, 31.0),
                            if state.show_dev_inspector { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal },
                        )
                        .on_hover_text(lang::tr("ui.dev_tools.checking_residential_missions_building_progress"))
                        .clicked()
                        {
                            state.show_dev_inspector = !state.show_dev_inspector;
                            actions.small_click = true;
                        }
                        if skin_button_variant(
                            ui,
                            tex,
                            assets,
                            lang::tr("ui.dev_tools.god_mode"),
                            Vec2::new(86.0, 31.0),
                            if state.dev_god_mode { SkinButtonStyle::Green } else { SkinButtonStyle::Metal },
                        )
                        .on_hover_text(lang::tr("ui.dev_tools.free_furniture_placed_build_building"))
                        .clicked()
                        {
                            state.dev_god_mode = !state.dev_god_mode;
                            logger::push_log(
                                LogLevel::Info,
                                "dev",
                                lang::trf("ui.dev_tools.god_mode_already", &[format_args!("{}", if state.dev_god_mode { lang::tr("ui.dev_tools.on") } else { lang::tr("ui.dev_tools.close") })]),
                            );
                            actions.small_click = true;
                        }
                    }

                    if skin_button_variant(
                        ui,
                        tex,
                        assets,
                        lang::tr("ui.dev_tools.mods"),
                        Vec2::new(62.0, 31.0),
                        if state.show_mods_panel { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal },
                    )
                    .on_hover_text(lang::tr("ui.dev_tools.manage_mod_load_order"))
                    .clicked()
                    {
                        state.show_mods_panel = !state.show_mods_panel;
                        actions.small_click = true;
                    }

                    let (close_r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                    if sh_close_button(ui, ctx, tex, assets, close_r) {
                        settings.dev_mode = false;
                        actions.save_settings = true;
                        actions.closed_menu = true;
                    }
                });
            });
        });

    if in_game && settings.dev_mode && (state.show_dev_actions || state.show_dev_inspector) {
        state.dev_units.select(selected, remote);
        if state.show_dev_actions {
            draw_dev_actions_palette(ctx, tex, assets, state, actions);
        }
        if state.show_dev_inspector {
            draw_dev_inspector(ctx, tex, assets, world, selected, hover_cell, fps, stats, state, actions);
        }
        state.dev_units.dialog(ctx, tex, assets, world, actions);
    } else {
        state.dev_units.reset();
    }
}

//按类别搜索调试指令，选中单位的操作固定显示在搜索栏旁。
fn draw_dev_actions_palette(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    state: &mut UiState,
    actions: &mut UiActions,
) {
    let mut open = true;
    game_window(
        ctx,
        tex,
        assets,
        "sh_dev_actions_palette",
        lang::tr("ui.dev_tools.debug_action"),
        Vec2::new(900.0, 580.0),
        WindowPosition::TitleDrag(egui::pos2(180.0, 62.0)),
        &mut open,
        |ui, tex| {
            ui.horizontal(|ui| {
                let (sr, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                if let Some(ic) = tex.get_or_load_icon(ctx, assets, ICON_SEARCH) {
                    skin::icon(ui, &ic, sr, Color32::WHITE);
                }
                ui.add(
                    egui::TextEdit::singleline(&mut state.dev_action_search)
                        .hint_text(lang::tr("ui.dev_tools.search_debug_command_golds_experiences"))
                        .desired_width(340.0),
                );
                state.dev_units.buttons(ui, tex, assets, actions);
            });
            state.dev_units.feedback(ui);
            ui.add_space(6.0);
            let q = state.dev_action_search.trim().to_ascii_lowercase();
            let avail = ui.available_rect_before_wrap();
            ui.allocate_rect(avail, Sense::hover());
            let col_w = (avail.width() - 16.0) / 3.0;
            let cols = [
                Rect::from_min_size(avail.min, Vec2::new(col_w, avail.height())),
                Rect::from_min_size(Pos2::new(avail.left() + col_w + 8.0, avail.top()), Vec2::new(col_w, avail.height())),
                Rect::from_min_size(Pos2::new(avail.left() + (col_w + 8.0) * 2.0, avail.top()), Vec2::new(col_w, avail.height())),
            ];
            for r in cols {
                skin::well(ui, tex, assets, r);
            }

            let mut add_btn = |ui: &mut egui::Ui, tex: &mut UiTextures, label: &str, style: SkinButtonStyle, act: DevAction| {
                if !q.is_empty() && !label.to_ascii_lowercase().contains(&q) {
                    return;
                }
                if skin_button_variant(ui, tex, assets, label, Vec2::new(ui.available_width(), 32.0), style).clicked() {
                    actions.dev_actions.push(act);
                    actions.small_click = true;
                }
            };

            //资源、经济与居民
            let mut unlock_clicked = false;
            skin::region(ui, cols[0].shrink(8.0), |ui| {
                ScrollArea::vertical().id_salt("dev_col_1").show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    skin_section_bar(ui, tex, assets, lang::tr("ui.dev_tools.resources_gold"));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.gold_2"), SkinButtonStyle::Gold, DevAction::AddGold(1000));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.gold"), SkinButtonStyle::Gold, DevAction::AddGold(10000));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.logs_dropped_camp"), SkinButtonStyle::Metal, DevAction::DropResource("wood", 20));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.camp_drops_stones"), SkinButtonStyle::Metal, DevAction::DropResource("stone", 20));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.camp_drops_foods"), SkinButtonStyle::Metal, DevAction::DropResource("berry", 20));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.fibres_dropped_camp"), SkinButtonStyle::Metal, DevAction::DropResource("fiber", 20));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.distribution_all_workshop_products"), SkinButtonStyle::Green, DevAction::GrantAllCrafted(5));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.distribution_all_career_information"), SkinButtonStyle::Gold, DevAction::GrantAllTalismans(2));
                    unlock_clicked = state.dev_units.unlock_button(ui, tex, assets, &q);
                    add_btn(ui, tex, lang::tr("ui.dev_tools.call_merchant_s_convoy_immediately"), SkinButtonStyle::Blue, DevAction::SummonTrader);
                    ui.add_space(4.0);
                    skin_section_bar(ui, tex, assets, lang::tr("ui.dev_tools.hearthlings_professions"));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.generate_new_resident"), SkinButtonStyle::Green, DevAction::SpawnCitizens(1));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.generate_new_hearthlings"), SkinButtonStyle::Green, DevAction::SpawnCitizens(5));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.they_re_all_full_blood"), SkinButtonStyle::Green, DevAction::HealAndBuffAll);
                    add_btn(ui, tex, lang::tr("ui.dev_tools.total_number_persons_promoted_level"), SkinButtonStyle::Gold, DevAction::LevelUpAllCitizens);
                    add_btn(ui, tex, lang::tr("ui.dev_tools.all_hearthlings_have_one_key"), SkinButtonStyle::Gold, DevAction::MaxAllExperience);
                });
            });

            // 第 2 列：建筑、农田与战役敌营
            skin::region(ui, cols[1].shrink(8.0), |ui| {
                ScrollArea::vertical().id_salt("dev_col_2").show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    skin_section_bar(ui, tex, assets, lang::tr("ui.dev_tools.construction_facilities"));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.all_construction_completed_immediately"), SkinButtonStyle::Green, DevAction::FinishAllBuildings);
                    add_btn(ui, tex, lang::tr("ui.dev_tools.all_furniture_installed_completed_immediately"), SkinButtonStyle::Green, DevAction::FinishAllFurniture);
                    add_btn(ui, tex, lang::tr("ui.dev_tools.all_agricultural_crops_must_cleared"), SkinButtonStyle::Green, DevAction::MatureAllCrops);
                    add_btn(ui, tex, lang::tr("ui.dev_tools.force_trigger_today_s_immigration"), SkinButtonStyle::Blue, DevAction::ForceDailyReport);
                    ui.add_space(4.0);
                    skin_section_bar(ui, tex, assets, lang::tr("ui.dev_tools.enemy_battalion_leader"));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.generating_goblin_looting_camp"), SkinButtonStyle::Red, DevAction::SpawnCamp(CampKind::GoblinRaidCamp));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.generate_front_line_wolf_cage"), SkinButtonStyle::Red, DevAction::SpawnCamp(CampKind::GoblinWolfOutpost));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.s_military_camp"), SkinButtonStyle::Red, DevAction::SpawnCamp(CampKind::OgoInvasionCamp));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.generate_red_kiln_doghead_post"), SkinButtonStyle::Red, DevAction::SpawnCamp(CampKind::KoboldOutpost));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.generate_orcs_fort"), SkinButtonStyle::Red, DevAction::SpawnCamp(CampKind::OrcWarchiefFortress));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.creates_tomb_dead_night"), SkinButtonStyle::Red, DevAction::SpawnCamp(CampKind::UndeadCrypt));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.ringing_war_calling_corruption_titan"), SkinButtonStyle::Red, DevAction::RingTitanGong);
                    add_btn(ui, tex, lang::tr("ui.dev_tools.one_key_clear_enemy_enemy"), SkinButtonStyle::Warn, DevAction::ClearAllHostiles);
                });
            });

            // 第 3 列：时间、季节、天气与诊断
            let mut test_log_clicked = false;
            skin::region(ui, cols[2].shrink(8.0), |ui| {
                ScrollArea::vertical().id_salt("dev_col_3").show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    skin_section_bar(ui, tex, assets, lang::tr("ui.dev_tools.time_season"));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.jump_morning"), SkinButtonStyle::Blue, DevAction::SetTimeOfDay(6.0));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.jump_midday"), SkinButtonStyle::Gold, DevAction::SetTimeOfDay(12.0));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.jump_dusk"), SkinButtonStyle::Warn, DevAction::SetTimeOfDay(19.5));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.jump_till_late_night"), SkinButtonStyle::Blue, DevAction::SetTimeOfDay(23.0));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.game_day"), SkinButtonStyle::Gold, DevAction::AdvanceOneDay);
                    for s in Season::ALL {
                        add_btn(ui, tex, &lang::trf("ui.dev_tools.switch_season_season", &[format_args!("{}", s.label())]), SkinButtonStyle::Metal, DevAction::SetSeason(s));
                    }
                    ui.add_space(4.0);
                    skin_section_bar(ui, tex, assets, lang::tr("ui.dev_tools.weather_2"));
                    for w in WeatherKind::ALL {
                        add_btn(ui, tex, &lang::trf("ui.dev_tools.weather", &[format_args!("{}", w.label())]), SkinButtonStyle::Blue, DevAction::SetWeather(w));
                    }
                    ui.add_space(4.0);
                    skin_section_bar(ui, tex, assets, lang::tr("ui.dev_tools.diagnosis_logs"));
                    add_btn(ui, tex, lang::tr("ui.dev_tools.export_world_diagnostic_snapshots_logs"), SkinButtonStyle::Gold, DevAction::DumpWorldDiagnostics);
                    let test_lbl = lang::tr("ui.dev_tools.writing_test_info_warn_error");
                    if (q.is_empty() || test_lbl.to_ascii_lowercase().contains(&q))
                        && skin_button_variant(ui, tex, assets, test_lbl, Vec2::new(ui.available_width(), 32.0), SkinButtonStyle::Warn).clicked()
                    {
                        logger::push_log(LogLevel::Info, "dev", lang::tr("ui.dev_tools.test_info_log_info"));
                        logger::push_log(LogLevel::Warn, "dev", lang::tr("ui.dev_tools.test_warning_log_warning"));
                        logger::push_log(LogLevel::Error, "dev", lang::tr("ui.dev_tools.test_error_log_error"));
                        test_log_clicked = true;
                    }
                });
            });
            drop(add_btn);
            if test_log_clicked || unlock_clicked {
                actions.small_click = true;
            }
        },
    );
    if !open {
        state.show_dev_actions = false;
        actions.closed_menu = true;
    }
}

//显示性能、地图坐标和选中目标的状态。
#[allow(clippy::too_many_arguments)]
fn draw_dev_inspector(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    selected: Option<SelectedTarget>,
    hover_cell: Option<glam::IVec3>,
    fps: f32,
    stats: RenderStats,
    state: &mut UiState,
    actions: &mut UiActions,
) {
    let mut open = true;
    game_window(
        ctx,
        tex,
        assets,
        "sh_dev_inspector",
        lang::tr("ui.dev_tools.viewer"),
        Vec2::new(430.0, 500.0),
        WindowPosition::TitleDrag(egui::pos2(24.0, 62.0)),
        &mut open,
        |ui, tex| {
            let well_r = ui.available_rect_before_wrap();
            ui.allocate_rect(well_r, Sense::hover());
            skin::well(ui, tex, assets, well_r);
            skin::region(ui, well_r.shrink(8.0), |ui| {
                ScrollArea::vertical().id_salt("dev_inspector_scroll").show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    skin_section_bar(ui, tex, assets, lang::tr("ui.dev_tools.performance_maps"));
                    ui.label(lang::trf("ui.dev_tools.fps_visible_blocks_drawcalls", &[format_args!("{fps:.1}"),
                            format_args!("{}", stats.visible_chunks),
                            format_args!("{}", stats.total_chunks),
                            format_args!("{}", stats.draw_calls)]));
                    let [sim, panel, mesh, render] = stats.phase_ms;
                    ui.small(lang::trf("ui.dev_tools.simulation_interface_grid_render_ms", &[format_args!("{sim:.1}"),
                        format_args!("{panel:.1}"),
                        format_args!("{mesh:.1}"),
                        format_args!("{render:.1}")]))
                        .on_hover_text(lang::tr("ui.dev_tools.average_time_per_frame_main"));
                    ui.label(lang::trf("ui.dev_tools.simulation_time_s_i_don", &[format_args!("{:.1}", world.sim_time),
                            format_args!("{}", world.calendar.total_day()),
                            format_args!("{}", world.calendar.clock_text()),
                            format_args!("{}", world.weather.label())]));
                    if let Some(cell) = hover_cell {
                        let mat = world.terrain.get(cell.x, cell.y, cell.z);
                        let walk = world.terrain.is_walkable(cell.x, cell.y + 1, cell.z);
                        let material = match world.ore_name(mat) {
                            Some(name) => format!("{name} ({mat:?})"),
                            None => format!("{mat:?}"),
                        };
                        ui.label(lang::trf("ui.dev_tools.mouse_vases_materials_s_okay", &[format_args!("{}", cell.x),
                                format_args!("{}", cell.y),
                                format_args!("{}", cell.z),
                                format_args!("{material}"),
                                format_args!("{walk}")]));
                    }
                    ui.add_space(6.0);
                    skin_section_bar(ui, tex, assets, lang::tr("ui.dev_tools.selected_targets"));
                    ui.horizontal_wrapped(|ui| state.dev_units.buttons(ui, tex, assets, actions));
                    state.dev_units.feedback(ui);
                    match selected {
                        Some(SelectedTarget::Citizen(id)) => {
                            if let Some(c) = world.citizens.iter().find(|c| c.id == id) {
                                ui.label(
                                    RichText::new(lang::trf("ui.dev_tools.citizens_lv", &[format_args!("{id}"),
                                        format_args!("{}", c.name),
                                        format_args!("{}", world.job_label(c)),
                                        format_args!("{}", c.job_level)]))
                                        .strong()
                                        .color(Color32::from_rgb(255, 224, 124)),
                                );
                                ui.label(lang::trf("ui.dev_tools.coordinates_paths_remaining_blocks", &[format_args!("{:.2}", c.pos.x),
                                    format_args!("{:.2}", c.pos.y),
                                    format_args!("{:.2}", c.pos.z),
                                    format_args!("{}", c.path.len())]));
                                ui.label(lang::trf("ui.dev_tools.animation_t_tasks", &[format_args!("{:?}", c.anim_state),
                                    format_args!("{:.2}", c.anim_time),
                                    format_args!("{:?}", c.task)]));
                                ui.label(lang::trf("ui.dev_tools.hp_feeding_tired_mood", &[format_args!("{:.1}", c.hp),
                                        format_args!("{:.1}", c.max_hp),
                                        format_args!("{:.1}", c.food_energy),
                                        format_args!("{:.1}", c.sleepiness),
                                        format_args!("{:.1}", c.happiness)]));
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    if skin_button_variant(ui, tex, assets, lang::tr("ui.dev_tools.full_state_restored"), Vec2::new(108.0, 32.0), SkinButtonStyle::Green).clicked() {
                                        actions.dev_actions.push(DevAction::KillCitizenOrHeal(id, true));
                                        actions.small_click = true;
                                    }
                                    if skin_button_variant(ui, tex, assets, lang::tr("ui.dev_tools.career_promotion"), Vec2::new(108.0, 32.0), SkinButtonStyle::Gold).clicked() {
                                        actions.dev_actions.push(DevAction::LevelUpCitizen(id));
                                        actions.small_click = true;
                                    }
                                    if skin_button_variant(ui, tex, assets, lang::tr("ui.dev_tools.tested_serious_injuries"), Vec2::new(96.0, 32.0), SkinButtonStyle::Red).clicked() {
                                        actions.dev_actions.push(DevAction::KillCitizenOrHeal(id, false));
                                        actions.small_click = true;
                                    }
                                });
                                ui.add_enabled_ui(world.job_can_level(c), |ui| {
                                    if skin_button_variant(ui, tex, assets, lang::tr("ui.dev_tools.one_key_full_experience"), Vec2::new(ui.available_width(), 32.0), SkinButtonStyle::Gold)
                                        .on_hover_text(lang::tr("ui.dev_tools.only_current_occupation_selected_hearthlings"))
                                        .on_disabled_hover_text(lang::tr("ui.dev_tools.current_occupation_resident_graded_full"))
                                        .clicked()
                                    {
                                        actions.dev_actions.push(DevAction::MaxCitizenExperience(id));
                                        actions.small_click = true;
                                    }
                                });
                            }
                        }
                        Some(SelectedTarget::Building(id)) => {
                            if let Some(b) = world.buildings.iter().find(|b| b.id == id) {
                                ui.label(
                                    RichText::new(lang::trf("ui.dev_tools.buildings", &[format_args!("{id}"), format_args!("{}", b.name)]))
                                        .strong()
                                        .color(Color32::from_rgb(255, 224, 124)),
                                );
                                ui.label(lang::trf("ui.dev_tools.phase_origin_dimensions", &[format_args!("{:?}", b.phase), format_args!("{:?}", b.origin), format_args!("{:?}", b.size)]));
                                ui.label(lang::trf("ui.dev_tools.body_spare_parts", &[format_args!("{}", b.placed_voxel_count()),
                                        format_args!("{}", b.voxels.len()),
                                        format_args!("{}", b.placed_fixture_count()),
                                        format_args!("{}", b.fixtures.len())]));
                                if let Some(ref m) = b.missing_reason {
                                    ui.colored_label(Color32::from_rgb(255, 204, 96), lang::trf("ui.dev_tools.reasons_obstruction", &[format_args!("{m}")]));
                                }
                                if b.phase != sh_sim::ConstructionPhase::Completed
                                    && skin_button_variant(ui, tex, assets, lang::tr("ui.dev_tools.finish_now"), Vec2::new(186.0, 34.0), SkinButtonStyle::Green).clicked()
                                {
                                    actions.dev_actions.push(DevAction::FinishSingleBuilding(id));
                                    actions.small_click = true;
                                }
                            }
                        }
                        _ => {
                            ui.label(
                                RichText::new(lang::tr("ui.dev_tools.select_hearthlings_see_task_building"))
                                    .size(13.0)
                                    .color(Color32::from_rgb(196, 188, 170)),
                            );
                        }
                    }
                });
            });
        },
    );
    if !open {
        state.show_dev_inspector = false;
        actions.closed_menu = true;
    }
}
