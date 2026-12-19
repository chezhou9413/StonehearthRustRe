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
    if !settings.dev_mode {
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
                        "开发者",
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
                        &format!("日志 {errs}/{warns}"),
                        Vec2::new(98.0, 31.0),
                        log_style,
                    )
                    .on_hover_text("查看日志 [F11]")
                    .clicked()
                    {
                        state.show_dev_log = !state.show_dev_log;
                        actions.small_click = true;
                    }
                    if skin_button_variant(ui, tex, assets, "性能分析", Vec2::new(92.0, 31.0),
                        if state.show_profiler { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal })
                        .on_hover_text("性能分析器 [Ctrl+F11]").clicked() {
                        state.show_profiler = !state.show_profiler;
                        actions.small_click = true;
                    }

                    if in_game {
                        if skin_button_variant(
                            ui,
                            tex,
                            assets,
                            "调试动作",
                            Vec2::new(84.0, 31.0),
                            if state.show_dev_actions { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal },
                        )
                        .on_hover_text("调整资源、居民、建筑、天气和时间")
                        .clicked()
                        {
                            state.show_dev_actions = !state.show_dev_actions;
                            actions.small_click = true;
                        }
                        if skin_button_variant(
                            ui,
                            tex,
                            assets,
                            "检视器",
                            Vec2::new(72.0, 31.0),
                            if state.show_dev_inspector { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal },
                        )
                        .on_hover_text("查看居民任务、建筑进度和地图坐标")
                        .clicked()
                        {
                            state.show_dev_inspector = !state.show_dev_inspector;
                            actions.small_click = true;
                        }
                        if skin_button_variant(
                            ui,
                            tex,
                            assets,
                            "上帝模式",
                            Vec2::new(86.0, 31.0),
                            if state.dev_god_mode { SkinButtonStyle::Green } else { SkinButtonStyle::Metal },
                        )
                        .on_hover_text("免费放置家具，立即建成蓝图中的建筑")
                        .clicked()
                        {
                            state.dev_god_mode = !state.dev_god_mode;
                            logger::push_log(
                                LogLevel::Info,
                                "dev",
                                format!("上帝模式已{}", if state.dev_god_mode { "开启" } else { "关闭" }),
                            );
                            actions.small_click = true;
                        }
                    }

                    if skin_button_variant(
                        ui,
                        tex,
                        assets,
                        "模组",
                        Vec2::new(62.0, 31.0),
                        if state.show_mods_panel { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal },
                    )
                    .on_hover_text("管理模组和加载顺序")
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
        "调试动作",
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
                        .hint_text("搜索调试指令（金币 / 经验 / 建筑 / 天气 / 居民）")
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
                    skin_section_bar(ui, tex, assets, "资源与金币");
                    add_btn(ui, tex, "+1000 金币", SkinButtonStyle::Gold, DevAction::AddGold(1000));
                    add_btn(ui, tex, "+10000 金币", SkinButtonStyle::Gold, DevAction::AddGold(10000));
                    add_btn(ui, tex, "营地投放 20 原木", SkinButtonStyle::Metal, DevAction::DropResource("wood", 20));
                    add_btn(ui, tex, "营地投放 20 石料", SkinButtonStyle::Metal, DevAction::DropResource("stone", 20));
                    add_btn(ui, tex, "营地投放 20 食物", SkinButtonStyle::Metal, DevAction::DropResource("berry", 20));
                    add_btn(ui, tex, "营地投放 20 纤维", SkinButtonStyle::Metal, DevAction::DropResource("fiber", 20));
                    add_btn(ui, tex, "发放全工坊成品各 ×5", SkinButtonStyle::Green, DevAction::GrantAllCrafted(5));
                    add_btn(ui, tex, "发放全职业信物各 ×2", SkinButtonStyle::Gold, DevAction::GrantAllTalismans(2));
                    unlock_clicked = state.dev_units.unlock_button(ui, tex, assets, &q);
                    add_btn(ui, tex, "立即召唤行商车队", SkinButtonStyle::Blue, DevAction::SummonTrader);
                    ui.add_space(4.0);
                    skin_section_bar(ui, tex, assets, "居民与职业");
                    add_btn(ui, tex, "生成 1 名新居民", SkinButtonStyle::Green, DevAction::SpawnCitizens(1));
                    add_btn(ui, tex, "生成 5 名新居民", SkinButtonStyle::Green, DevAction::SpawnCitizens(5));
                    add_btn(ui, tex, "全体满血满饱食满心情", SkinButtonStyle::Green, DevAction::HealAndBuffAll);
                    add_btn(ui, tex, "全体居民职业升 1 级", SkinButtonStyle::Gold, DevAction::LevelUpAllCitizens);
                    add_btn(ui, tex, "全体居民一键满经验", SkinButtonStyle::Gold, DevAction::MaxAllExperience);
                });
            });

            // 第 2 列：建筑、农田与战役敌营
            skin::region(ui, cols[1].shrink(8.0), |ui| {
                ScrollArea::vertical().id_salt("dev_col_2").show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    skin_section_bar(ui, tex, assets, "建筑与设施");
                    add_btn(ui, tex, "立即竣工所有建筑", SkinButtonStyle::Green, DevAction::FinishAllBuildings);
                    add_btn(ui, tex, "立即完成所有待装家具", SkinButtonStyle::Green, DevAction::FinishAllFurniture);
                    add_btn(ui, tex, "立即催熟所有农田作物", SkinButtonStyle::Green, DevAction::MatureAllCrops);
                    add_btn(ui, tex, "强制触发今日移民报告", SkinButtonStyle::Blue, DevAction::ForceDailyReport);
                    ui.add_space(4.0);
                    skin_section_bar(ui, tex, assets, "敌营与首领");
                    add_btn(ui, tex, "生成哥布林掠夺营地", SkinButtonStyle::Red, DevAction::SpawnCamp(CampKind::GoblinRaidCamp));
                    add_btn(ui, tex, "生成前锋狼笼哨站", SkinButtonStyle::Red, DevAction::SpawnCamp(CampKind::GoblinWolfOutpost));
                    add_btn(ui, tex, "生成奥戈大军营寨", SkinButtonStyle::Red, DevAction::SpawnCamp(CampKind::OgoInvasionCamp));
                    add_btn(ui, tex, "生成红窑狗头人哨所", SkinButtonStyle::Red, DevAction::SpawnCamp(CampKind::KoboldOutpost));
                    add_btn(ui, tex, "生成兽人战酋要塞", SkinButtonStyle::Red, DevAction::SpawnCamp(CampKind::OrcWarchiefFortress));
                    add_btn(ui, tex, "生成夜间亡灵墓穴", SkinButtonStyle::Red, DevAction::SpawnCamp(CampKind::UndeadCrypt));
                    add_btn(ui, tex, "敲响战锣，召唤腐化泰坦", SkinButtonStyle::Red, DevAction::RingTitanGong);
                    add_btn(ui, tex, "一键清除所有敌军与敌营", SkinButtonStyle::Warn, DevAction::ClearAllHostiles);
                });
            });

            // 第 3 列：时间、季节、天气与诊断
            let mut test_log_clicked = false;
            skin::region(ui, cols[2].shrink(8.0), |ui| {
                ScrollArea::vertical().id_salt("dev_col_3").show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    skin_section_bar(ui, tex, assets, "时间与季节");
                    add_btn(ui, tex, "跳至清晨 (06:00)", SkinButtonStyle::Blue, DevAction::SetTimeOfDay(6.0));
                    add_btn(ui, tex, "跳至正午 (12:00)", SkinButtonStyle::Gold, DevAction::SetTimeOfDay(12.0));
                    add_btn(ui, tex, "跳至黄昏 (19:30)", SkinButtonStyle::Warn, DevAction::SetTimeOfDay(19.5));
                    add_btn(ui, tex, "跳至深夜 (23:00)", SkinButtonStyle::Blue, DevAction::SetTimeOfDay(23.0));
                    add_btn(ui, tex, "快进 +1 游戏日", SkinButtonStyle::Gold, DevAction::AdvanceOneDay);
                    for s in Season::ALL {
                        add_btn(ui, tex, &format!("切换季节: {}季", s.label()), SkinButtonStyle::Metal, DevAction::SetSeason(s));
                    }
                    ui.add_space(4.0);
                    skin_section_bar(ui, tex, assets, "天气");
                    for w in WeatherKind::ALL {
                        add_btn(ui, tex, &format!("天气: {}", w.label()), SkinButtonStyle::Blue, DevAction::SetWeather(w));
                    }
                    ui.add_space(4.0);
                    skin_section_bar(ui, tex, assets, "诊断与日志");
                    add_btn(ui, tex, "导出世界诊断快照到日志", SkinButtonStyle::Gold, DevAction::DumpWorldDiagnostics);
                    let test_lbl = "写入测试 Info/Warn/Error";
                    if (q.is_empty() || test_lbl.to_ascii_lowercase().contains(&q))
                        && skin_button_variant(ui, tex, assets, test_lbl, Vec2::new(ui.available_width(), 32.0), SkinButtonStyle::Warn).clicked()
                    {
                        logger::push_log(LogLevel::Info, "dev", "测试信息日志 (Info)");
                        logger::push_log(LogLevel::Warn, "dev", "测试警告日志 (Warning)");
                        logger::push_log(LogLevel::Error, "dev", "测试错误日志 (Error)");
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
        "检视器",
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
                    skin_section_bar(ui, tex, assets, "性能与地图");
                    ui.label(format!(
                        "FPS: {fps:.1} · 可见区块: {}/{} · DrawCalls: {}",
                        stats.visible_chunks, stats.total_chunks, stats.draw_calls
                    ));
                    let [sim, panel, mesh, render] = stats.phase_ms;
                    ui.small(format!("模拟 {sim:.1} · 界面 {panel:.1} · 网格 {mesh:.1} · 渲染 {render:.1} ms"))
                        .on_hover_text("主线程每帧各项平均耗时。模拟只统计本机推进的时间，渲染包含等待画面和提交绘制的时间。");
                    ui.label(format!(
                        "模拟时间: {:.1}s · 第 {} 天 {} · 天气: {}",
                        world.sim_time,
                        world.calendar.total_day(),
                        world.calendar.clock_text(),
                        world.weather.label()
                    ));
                    if let Some(cell) = hover_cell {
                        let mat = world.terrain.get(cell.x, cell.y, cell.z);
                        let walk = world.terrain.is_walkable(cell.x, cell.y + 1, cell.z);
                        let material = match world.ore_name(mat) {
                            Some(name) => format!("{name} ({mat:?})"),
                            None => format!("{mat:?}"),
                        };
                        ui.label(format!(
                            "鼠标体素 ({}, {}, {}) · 材质 {material} · 上方可行走={walk}",
                            cell.x, cell.y, cell.z
                        ));
                    }
                    ui.add_space(6.0);
                    skin_section_bar(ui, tex, assets, "选中目标");
                    ui.horizontal_wrapped(|ui| state.dev_units.buttons(ui, tex, assets, actions));
                    state.dev_units.feedback(ui);
                    match selected {
                        Some(SelectedTarget::Citizen(id)) => {
                            if let Some(c) = world.citizens.iter().find(|c| c.id == id) {
                                ui.label(
                                    RichText::new(format!("居民 #{id} · {} ({} Lv.{})", c.name, world.job_label(c), c.job_level))
                                        .strong()
                                        .color(Color32::from_rgb(255, 224, 124)),
                                );
                                ui.label(format!("坐标: ({:.2}, {:.2}, {:.2}) · 路径剩余: {} 格", c.pos.x, c.pos.y, c.pos.z, c.path.len()));
                                ui.label(format!("动画: {:?} (t={:.2}) · 任务: {:?}", c.anim_state, c.anim_time, c.task));
                                ui.label(format!(
                                    "HP: {:.1}/{:.1} · 饱食: {:.1} · 疲惫: {:.1} · 心情: {:.1}",
                                    c.hp, c.max_hp, c.food_energy, c.sleepiness, c.happiness
                                ));
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    if skin_button_variant(ui, tex, assets, "满状态恢复", Vec2::new(108.0, 32.0), SkinButtonStyle::Green).clicked() {
                                        actions.dev_actions.push(DevAction::KillCitizenOrHeal(id, true));
                                        actions.small_click = true;
                                    }
                                    if skin_button_variant(ui, tex, assets, "职业升 1 级", Vec2::new(108.0, 32.0), SkinButtonStyle::Gold).clicked() {
                                        actions.dev_actions.push(DevAction::LevelUpCitizen(id));
                                        actions.small_click = true;
                                    }
                                    if skin_button_variant(ui, tex, assets, "测试重伤", Vec2::new(96.0, 32.0), SkinButtonStyle::Red).clicked() {
                                        actions.dev_actions.push(DevAction::KillCitizenOrHeal(id, false));
                                        actions.small_click = true;
                                    }
                                });
                                ui.add_enabled_ui(world.job_can_level(c), |ui| {
                                    if skin_button_variant(ui, tex, assets, "一键满经验", Vec2::new(ui.available_width(), 32.0), SkinButtonStyle::Gold)
                                        .on_hover_text("仅将选中居民的当前职业升至满级")
                                        .on_disabled_hover_text("该居民的当前职业没有等级或已满级")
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
                                    RichText::new(format!("建筑 #{id} · {}", b.name))
                                        .strong()
                                        .color(Color32::from_rgb(255, 224, 124)),
                                );
                                ui.label(format!("阶段: {:?} · 原点: {:?} · 尺寸: {:?}", b.phase, b.origin, b.size));
                                ui.label(format!(
                                    "体素: {}/{} · 配件: {}/{}",
                                    b.placed_voxel_count(),
                                    b.voxels.len(),
                                    b.placed_fixture_count(),
                                    b.fixtures.len()
                                ));
                                if let Some(ref m) = b.missing_reason {
                                    ui.colored_label(Color32::from_rgb(255, 204, 96), format!("阻塞原因: {m}"));
                                }
                                if b.phase != sh_sim::ConstructionPhase::Completed
                                    && skin_button_variant(ui, tex, assets, "立即竣工", Vec2::new(186.0, 34.0), SkinButtonStyle::Green).clicked()
                                {
                                    actions.dev_actions.push(DevAction::FinishSingleBuilding(id));
                                    actions.small_click = true;
                                }
                            }
                        }
                        _ => {
                            ui.label(
                                RichText::new("选择居民查看任务，或选择建筑查看施工进度。")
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
