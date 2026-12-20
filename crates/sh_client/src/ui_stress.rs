use sh_assets::i18n as lang;
use egui::{Align2, Color32, Context, FontId, Order, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::{BuildWorkKind, CitizenTask, GameWorld, StressScenario};

use crate::stress_bench::{ConstructionTest, StressBenchPhase, StressBenchState};
use crate::ui::{DebugScene, SelectedTarget, UiActions};
use crate::ui_assets::UiTextures;
use crate::ui_build::CustomBuildConfig;
use crate::ui_shell_kit::{
    paint_gui_title, paint_gui_window, paint_highlight_corners, paint_nine_slice, paint_outlined_text,
    sh_clipped_child, sh_flat_button, sh_green_button,
};

//建造测试不限时，工地拆除后仍能一键重开同一张图。
fn construction_hud(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    id: u32, test: ConstructionTest, build: &mut CustomBuildConfig, actions: &mut UiActions) {
    let site = world.buildings.iter().find(|s| s.id == id);
    egui::Area::new(egui::Id::new("construction_test"))
        .order(Order::Background)
        .default_pos(Pos2::new(14.0, 86.0))
        .show(ctx, |ui| {
            egui::Frame::window(ui.style()).show(ui, |ui| {
                ui.set_width(324.0);
                if let Some(s) = site {
                    let (mut pickup, mut delivery, mut travel, mut onsite) = (0, 0, 0, 0);
                    let (mut access, mut returning, mut idle) = (0, 0, 0);
                    for c in &world.citizens {
                        let loaded = c.carrying.is_some() || c.carrying_reserve.is_some();
                        if c.construction_site() != Some(id) {
                            if loaded && matches!(c.task, CitizenTask::Idle | CitizenTask::MoveTo
                                | CitizenTask::HaulLoose { .. } | CitizenTask::HaulDeliver { .. } | CitizenTask::PuttingDown { .. }) {
                                returning += 1;
                            } else if matches!(c.task, CitizenTask::Idle) && c.path.is_empty() && c.conversation.is_none() {
                                idle += 1;
                            }
                            continue;
                        }
                        if matches!(c.task, CitizenTask::BuildWork {
                            kind: BuildWorkKind::BuildLadder { .. } | BuildWorkKind::BuildScaffold { .. }, ..
                        }) { access += 1; }
                        match c.task {
                            CitizenTask::WorkSupply(_) if loaded => delivery += 1,
                            CitizenTask::WorkSupply(_) => pickup += 1,
                            CitizenTask::BuildWork { stand, .. } if c.path.is_empty() && c.cell_pos() == stand => onsite += 1,
                            _ => travel += 1,
                        }
                    }
                    let active = pickup + delivery + travel + onsite;
                    let (platforms, ladders) = s.active_support_counts();
                    let phase = s.closing_status().unwrap_or_else(|| s.phase.label());
                    ui.strong(lang::trf("ui.stress.construction_test", &[format_args!("{}", s.name)]));
                    ui.label(lang::trf("ui.stress.operations_hearthlings", &[format_args!("{phase}"), format_args!("{active}"), format_args!("{}", world.citizens.len())])).on_hover_ui(|ui| {
                        for c in &world.citizens {
                            ui.label(format!("{} · {}", c.name, c.status_text(&world.resources)));
                        }
                    });
                    ui.label(lang::trf("ui.stress.getting_material_delivery_dismissed", &[format_args!("{pickup}"), format_args!("{delivery}"), format_args!("{returning}")]));
                    ui.label(lang::trf("ui.stress.get_out_here_place_stand", &[format_args!("{travel}"), format_args!("{onsite}"), format_args!("{idle}")]));
                    if s.phase == sh_sim::ConstructionPhase::Clearing {
                        let dug = s.excavation.iter().filter(|c| c.done).count();
                        ui.label(lang::trf("ui.stress.bases_dig", &[format_args!("{dug}"), format_args!("{}", s.excavation.len())]));
                    }
                    ui.label(lang::trf("ui.stress.blocks_spare_parts", &[format_args!("{}", s.placed_voxel_count()),
                        format_args!("{}", s.voxels.len()),
                        format_args!("{}", s.placed_fixture_count()),
                        format_args!("{}", s.fixtures.len())]));
                    if s.phase == sh_sim::ConstructionPhase::PlacingFixtures || access > 0 {
                        let installing = s.fixtures.iter().filter(|f| !f.placed && f.reserved_by.is_some()).count();
                        ui.label(lang::trf("ui.stress.delivery_fittings_hearthlings_take_lift", &[format_args!("{installing}"), format_args!("{access}")]));
                    }
                    ui.label(lang::trf("ui.stress.scaffold_blocks_ladder_blocks", &[format_args!("{platforms}"), format_args!("{ladders}")]));
                    if let Some(reason) = &s.missing_reason {
                        ui.colored_label(Color32::LIGHT_RED, reason);
                    }
                    if test == ConstructionTest::Tower {
                        ui.label(lang::tr("ui.stress.ongoing_construction_free_hunger_fatigue"));
                        let center = s.center_world();
                        let base = s.origin.y as f32;
                        ui.horizontal(|ui| {
                            for (label, height) in [(lang::tr("ui.stress.bottom"), base + 3.0), (lang::tr("ui.stress.middle"), center.y), (lang::tr("ui.stress.roof"), base + s.size.y as f32 - 2.0)] {
                                if crate::ui_game_skin::skin_button(ui, tex, assets, label, Vec2::new(98.0, 32.0), false).clicked() {
                                    actions.focus_pos = Some(center.with_y(height));
                                }
                            }
                        });
                    }
                } else {
                    ui.label(lang::tr("ui.stress.construction_test_site_removed"));
                }
                ui.horizontal(|ui| {
                    let size = Vec2::new(150.0, 34.0);
                    if let Some(s) = site {
                        let stranded = s.stranded_worker();
                        let blocked = stranded.is_none() && !s.unreachable_cells.is_empty();
                        let label = if stranded.is_some() { lang::tr("ui.stress.targeting_victims") } else if blocked { lang::tr("ui.stress.locate_obstruction") } else { lang::tr("ui.stress.positioning_sites") };
                        let mut button = crate::ui_game_skin::skin_button(ui, tex, assets, label, size, false);
                        if blocked { button = button.on_hover_text(build.issue_tip(world, s)); }
                        if button.clicked() {
                            if let Some(c) = world.citizens.iter().find(|c| Some(c.id) == stranded) {
                                actions.focus_pos = Some(c.pos);
                                actions.select_target = Some(SelectedTarget::Citizen(c.id));
                            } else if blocked {
                                actions.select_target = Some(SelectedTarget::Building(id));
                                build.focus_issue(s, actions);
                            } else {
                                actions.focus_pos = Some(s.center_world());
                                actions.select_target = Some(SelectedTarget::Building(id));
                            }
                        }
                    }
                    if crate::ui_game_skin::skin_button(ui, tex, assets, lang::tr("ui.stress.retest"), size, false).clicked() {
                        actions.start_debug_scene = Some(DebugScene::Construction(test));
                    }
                });
            });
        });
}

//调试地图按场景展示施工进度或性能统计。
pub fn draw_stress_hud(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    bench: &StressBenchState,
    world: &GameWorld,
    build: &mut CustomBuildConfig,
    actions: &mut UiActions,
) {
    let screen = ctx.available_rect();
    match bench.phase {
        StressBenchPhase::Inactive | StressBenchPhase::ReportOpen => return,
        StressBenchPhase::Construction(id, test) => return construction_hud(ctx, tex, assets, world, id, test, build, actions),
        StressBenchPhase::FreeRoam => {
            let btn_w = 216.0;
            let btn_h = 44.0;
            let rect = Rect::from_min_size(
                Pos2::new(screen.center().x - btn_w * 0.5, screen.top() + 12.0),
                Vec2::new(btn_w, btn_h),
            );
            egui::Area::new(egui::Id::new("stress_reopen_badge"))
                .order(Order::Background)
                .fixed_pos(rect.min)
                .show(ctx, |ui| {
                    if sh_green_button(ui, ctx, tex, assets, rect, lang::tr("ui.stress.view_pressure_performance_report"), 16.0, 0.9).clicked()
                    {
                        actions.reopen_stress_report = true;
                        actions.opened_menu = true;
                    }
                });
            return;
        }
        StressBenchPhase::Running => {}
    }

    let snap = bench.snapshot;
    let max_panel_w = match bench.init.scenario {
        StressScenario::Colony500 => 608.0,
        StressScenario::Battle500v500 => 656.0,
    };
    let panel_w = (screen.width() - 16.0).clamp(1.0, max_panel_w);
    let battle = bench.init.scenario == StressScenario::Battle500v500;
    let panel_h = if battle { 160.0 } else { 138.0 };
    let rect = Rect::from_min_size(
        Pos2::new(screen.center().x - panel_w * 0.5, screen.top() + 10.0),
        Vec2::new(panel_w, panel_h),
    );
    let full_uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

    egui::Area::new(egui::Id::new("stonehearth_stress_hud"))
        .order(Order::Background)
        .fixed_pos(rect.min)
        .default_size(rect.size())
        .show(ctx, |ui| {
            ui.set_min_size(rect.size());
            let p = ui.painter();
            paint_gui_window(p, ctx, tex, assets, rect, 0.95);
            let title_r = Rect::from_min_size(rect.min, Vec2::new(panel_w, 36.0));
            let hud_title = match bench.init.scenario {
                StressScenario::Colony500 => lang::trf("ui.stress.pressure_tests_progress_s_s", &[format_args!("{:.1}", bench.elapsed_secs),
                        format_args!("{:.0}", bench.target_duration_secs)]),
                StressScenario::Battle500v500 => lang::trf("ui.stress.v500_war_pressure_measurements_s", &[format_args!("{:.1}", bench.elapsed_secs),
                        format_args!("{:.0}", bench.target_duration_secs)]),
            };
            paint_gui_title(
                p,
                ctx,
                tex,
                assets,
                title_r,
                &hud_title,
                16.0,
                0.9,
            );

            // 标题栏右侧快捷按钮：提前生成报告 / 退出
            let exit_r =
                Rect::from_min_size(Pos2::new(rect.right() - 82.0, rect.top() + 4.0), Vec2::new(72.0, 28.0));
            if sh_flat_button(ui, ctx, tex, assets, exit_r, lang::tr("ui.stress.quit"), 13.0, 0.72, true).clicked() {
                actions.back_to_menu = true;
                actions.closed_menu = true;
            }
            let fin_r = Rect::from_min_size(
                Pos2::new(exit_r.left() - 108.0, rect.top() + 4.0),
                Vec2::new(102.0, 28.0),
            );
            if sh_green_button(ui, ctx, tex, assets, fin_r, lang::tr("ui.stress.generate_report"), 13.0, 0.72).clicked() {
                actions.finish_stress_test = true;
            }

            //进度条（progressbar/background.png + meter.png）
            let bar_r = Rect::from_min_size(
                Pos2::new(rect.left() + 14.0, rect.top() + 42.0),
                Vec2::new(panel_w - 28.0, 18.0),
            );
            if let Some(bg) =
                tex.get_or_load_icon(ctx, assets, "stonehearth/ui/root/css/images/progressbar/background.png")
            {
                paint_nine_slice(ui.painter(), bar_r, &bg, [4.0, 4.0, 4.0, 4.0], 0.85, Color32::WHITE);
            } else {
                ui.painter().rect_filled(bar_r, 2.0, Color32::from_rgb(24, 20, 16));
            }
            let prog = (bench.elapsed_secs / bench.target_duration_secs).clamp(0.02, 1.0);
            let fill_r = Rect::from_min_size(
                bar_r.min + Vec2::splat(2.0),
                Vec2::new((bar_r.width() - 4.0) * prog, bar_r.height() - 4.0),
            );
            if let Some(m) =
                tex.get_or_load_icon(ctx, assets, "stonehearth/ui/root/css/images/progressbar/meter.png")
            {
                paint_nine_slice(ui.painter(), fill_r, &m, [4.0, 4.0, 4.0, 6.0], 0.85, Color32::WHITE);
            }

            //战斗时在性能指标和兵力之间单列双方避险人数。
            let well_r = Rect::from_min_max(
                Pos2::new(rect.left() + 12.0, rect.top() + 65.0),
                Pos2::new(rect.right() - 12.0, rect.bottom() - 10.0),
            );
            if let Some(w) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/root/css/images/gui/well.png") {
                paint_nine_slice(ui.painter(), well_r, &w, [6.0, 8.0, 6.0, 10.0], 0.85, Color32::WHITE);
            }

            let wp = ui.painter().with_clip_rect(well_r.shrink(4.0));
            let cur_fps = if bench.live_fps > 0.1 {
                bench.live_fps
            } else {
                bench.avg_fps()
            };
            let cur_tps = if bench.live_tps > 0.1 {
                bench.live_tps
            } else {
                bench.avg_tps()
            };
            let metrics = lang::trf("ui.stress.fps_average_tps_average_simulation", &[format_args!("{cur_fps:.1}"),
                format_args!("{:.1}", bench.avg_fps()),
                format_args!("{cur_tps:.1}"),
                format_args!("{:.1}", bench.avg_tps()),
                format_args!("{:.2}", bench.avg_sim_ms())]);
            if battle {
                paint_outlined_text(&wp, Pos2::new(well_r.center().x, well_r.top() + 41.0), Align2::CENTER_CENTER,
                    &lang::trf("ui.stress.guards_enemy_forces", &[format_args!("{}", snap.panic_summary())]), FontId::proportional(13.5),
                    Color32::from_rgb(244, 238, 222), 1.0);
            }
            paint_outlined_text(
                &wp,
                Pos2::new(well_r.center().x, well_r.top() + 18.0),
                Align2::CENTER_CENTER,
                &metrics,
                FontId::proportional(14.0),
                Color32::from_rgb(0xff, 0xe1, 0x56),
                1.1,
            );

            let items = match bench.init.scenario {
                StressScenario::Colony500 => [
                    (
                        "stonehearth/ui/game/start_menu/images/citizens.png",
                        lang::trf("ui.stress.active", &[format_args!("{}", snap.working_total()), format_args!("{}", snap.total_citizens)]),
                    ),
                    (
                        "stonehearth/ui/game/start_menu/images/harvest.png",
                        lang::trf("ui.stress.picking", &[format_args!("{}", snap.active_harvest)]),
                    ),
                    (
                        "stonehearth/ui/game/start_menu/images/zone_farm.png",
                        lang::trf("ui.stress.farming_2", &[format_args!("{}", snap.active_farm)]),
                    ),
                    (
                        "stonehearth/ui/game/start_menu/images/build.png",
                        lang::trf("ui.stress.design_build", &[format_args!("{}", snap.active_build)]),
                    ),
                ],
                StressScenario::Battle500v500 => [
                    (
                        "stonehearth/ui/game/start_menu/images/citizens.png",
                        lang::trf("ui.stress.guard", &[format_args!("{}", snap.standing_citizens()),
                            format_args!("{}", bench.init.citizens_spawned)]),
                    ),
                    (
                        "stonehearth/ui/game/start_menu/images/town_defense.png",
                        lang::trf("ui.stress.enemy", &[format_args!("{}", snap.alive_hostiles), format_args!("{}", bench.init.hostiles_spawned)]),
                    ),
                    (
                        "stonehearth/jobs/archer/images/icon.png",
                        lang::trf("ui.stress.combat_play", &[format_args!("{}", snap.active_fight), format_args!("{}", snap.active_projectiles)]),
                    ),
                    (
                        "stonehearth/jobs/cleric/images/icon.png",
                        lang::trf("ui.stress.kill_them_here", &[format_args!("{}", bench.hostiles_defeated_events),
                            format_args!("{}", snap.incapacitated_citizens)]),
                    ),
                ],
            };
            let slot_w = (well_r.width() - 16.0) / 4.0;
            let row2_y = well_r.bottom() - 17.0;
            for (i, (icon_p, txt)) in items.into_iter().enumerate() {
                let sx = well_r.left() + 10.0 + i as f32 * slot_w;
                if let Some(ic) = tex.get_or_load_icon(ctx, assets, icon_p) {
                    let ir = Rect::from_center_size(Pos2::new(sx + 12.0, row2_y), Vec2::splat(22.0));
                    wp.image(ic.id(), ir, full_uv, Color32::WHITE);
                }
                paint_outlined_text(
                    &wp,
                    Pos2::new(sx + 27.0, row2_y),
                    Align2::LEFT_CENTER,
                    &txt,
                    FontId::proportional(13.5),
                    Color32::from_rgb(244, 238, 222),
                    1.0,
                );
            }
        });
}

//汇总并显示压力场景的性能数据。
#[allow(clippy::too_many_arguments)]
pub fn draw_stress_report_modal(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    bench: &mut StressBenchState,
    gpu_name: &str,
    actions: &mut UiActions,
) {
    if bench.phase != StressBenchPhase::ReportOpen {
        return;
    }

    let screen = ctx.screen_rect();
    let win_w = 880.0;
    let battle = bench.init.scenario == StressScenario::Battle500v500;
    let medicine = bench.medicine_summary();
    let detail_height = 28.0 * (2 * usize::from(battle) + usize::from(medicine.is_some())) as f32;
    let win_h = 668.0 + detail_height;
    let viewport = screen.size().min(Vec2::new(win_w, win_h));
    let full_uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

    let snap = bench.snapshot;
    let (fps_min, fps_max, fps_low1, fps_low01) = bench.fps_range_and_lows();
    let (tps_min, tps_max) = bench.tps_min_max();

    let response = egui::Modal::new(egui::Id::new("stonehearth_stress_report_modal"))
        .frame(egui::Frame::NONE)
        .backdrop_color(Color32::from_black_alpha(156))
        .show(ctx, |ui| {
            //在小窗口或放大 HUD 时沿原报告画布滚动，底部四个操作始终可达。
            ui.set_min_size(viewport);
            ui.set_max_size(viewport);
            let axes = crate::ui_game_skin::scroll_axes(Vec2::new(win_w, win_h), viewport, ui.spacing().scroll.allocated_width());
            egui::ScrollArea::new(axes)
                .id_salt("performance_report")
                .max_width(viewport.x)
                .max_height(viewport.y)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let (win_rect, _) = ui.allocate_exact_size(Vec2::new(win_w, win_h), Sense::hover());

                    //绘制窗口和标题栏。
                    paint_gui_window(ui.painter(), ctx, tex, assets, win_rect, 1.0);
                    let modal_title = match bench.init.scenario {
                        StressScenario::Colony500 => lang::trf("ui.stress.pressure_test_performance_report_super", &[format_args!("{}", bench.init.map_size_xz),
                                format_args!("{}", bench.init.map_size_xz),
                                format_args!("{}", snap.total_citizens)]),
                        StressScenario::Battle500v500 => lang::trf("ui.stress.pressure_test_performance_report_battlefield", &[format_args!("{}", bench.init.map_size_xz),
                                format_args!("{}", bench.init.map_size_xz),
                                format_args!("{}", bench.init.citizens_spawned),
                                format_args!("{}", bench.init.hostiles_spawned)]),
                    };
                    paint_gui_title(
                        ui.painter(),
                        ctx,
                        tex,
                        assets,
                        Rect::from_min_size(win_rect.min, Vec2::new(win_w, 48.0)),
                        &modal_title,
                        20.0,
                        1.0,
                    );

                    //显示四项核心指标。
                    let pad = 18.0;
                    let gap = 12.0;
                    let card_w = (win_w - pad * 2.0 - gap * 3.0) / 4.0;
                    let card_h = 112.0;
                    let row1_y = win_rect.top() + 58.0;
                    let kpis = [
                        (
                            lang::tr("ui.stress.total_pressure_time"),
                            lang::trf("ui.stress.s", &[format_args!("{:.2}", bench.elapsed_secs)]),
                            lang::trf("ui.stress.build_chart_ms_upload_ms", &[format_args!("{:.0}", bench.world_gen_ms), format_args!("{:.0}", bench.mesh_upload_ms)]),
                            lang::trf("ui.stress.general_frame_simulation_step", &[format_args!("{}", bench.frame_count), format_args!("{}", bench.total_sim_ticks)]),
                            Color32::from_rgb(246, 232, 188),
                            false,
                        ),
                        (
                            lang::tr("ui.stress.average_fps"),
                            format!("{:.1}", bench.avg_fps()),
                            format!("1% / 0.1% Low　{fps_low1:.1} / {fps_low01:.1}"),
                            lang::trf("ui.stress.minimum_highest", &[format_args!("{:.1}", fps_min), format_args!("{:.1}", fps_max)]),
                            Color32::from_rgb(0xff, 0xe1, 0x56),
                            true,
                        ),
                        (
                            lang::tr("ui.stress.average_tps"),
                            format!("{:.1}", bench.avg_tps()),
                            lang::trf("ui.stress.minimum_highest", &[format_args!("{:.1}", tps_min), format_args!("{:.1}", tps_max)]),
                            lang::trf("ui.stress.simulation_ms_peaks_ms", &[format_args!("{:.2}", bench.avg_sim_ms()), format_args!("{:.2}", bench.sim_ms_max)]),
                            Color32::from_rgb(112, 232, 118),
                            true,
                        ),
                        (
                            lang::tr("ui.stress.rendering_frame"),
                            format!("{:.2} ms", bench.avg_frame_ms()),
                            lang::trf("ui.stress.draw_call_average", &[format_args!("{:.0}", bench.avg_draw_calls())]),
                            match bench.init.scenario {
                                StressScenario::Colony500 => {
                                    lang::trf("ui.stress.average_same_screen_hearthlings", &[format_args!("{:.0}", bench.avg_visible_citizens())])
                                }
                                StressScenario::Battle500v500 => lang::trf("ui.stress.same_screen_enemy", &[format_args!("{:.0}", bench.avg_visible_citizens()),
                                        format_args!("{:.0}", bench.avg_visible_hostiles())]),
                            },
                            Color32::from_rgb(122, 212, 255),
                            false,
                        ),
                    ];

                    for (i, (title, big, sub1, sub2, val_col, highlight)) in kpis.into_iter().enumerate() {
                        let cr = Rect::from_min_size(
                            Pos2::new(win_rect.left() + pad + i as f32 * (card_w + gap), row1_y),
                            Vec2::new(card_w, card_h),
                        );
                        if let Some(sec) =
                            tex.get_or_load_icon(ctx, assets, "stonehearth/ui/root/css/images/gui/section.png")
                        {
                            paint_nine_slice(ui.painter(), cr, &sec, [6.0, 6.0, 6.0, 8.0], 1.0, Color32::WHITE);
                        } else {
                            ui.painter().rect_filled(cr, 3.0, Color32::from_rgb(62, 54, 42));
                        }
                        if highlight {
                            paint_highlight_corners(ui.painter(), ctx, tex, assets, cr, 0.72);
                        }
                        let cp = ui.painter().with_clip_rect(cr.shrink(6.0));
                        paint_outlined_text(
                            &cp,
                            Pos2::new(cr.center().x, cr.top() + 18.0),
                            Align2::CENTER_CENTER,
                            title,
                            FontId::proportional(14.0),
                            Color32::from_rgb(232, 224, 200),
                            1.0,
                        );
                        paint_outlined_text(
                            &cp,
                            Pos2::new(cr.center().x, cr.top() + 50.0),
                            Align2::CENTER_CENTER,
                            &big,
                            FontId::proportional(28.0),
                            val_col,
                            1.6,
                        );
                        cp.text(
                            Pos2::new(cr.center().x, cr.top() + 78.0),
                            Align2::CENTER_CENTER,
                            sub1,
                            FontId::proportional(12.0),
                            Color32::from_rgb(228, 222, 206),
                        );
                        cp.text(
                            Pos2::new(cr.center().x, cr.top() + 96.0),
                            Align2::CENTER_CENTER,
                            sub2,
                            FontId::proportional(11.5),
                            Color32::from_rgb(192, 186, 170),
                        );
                    }

                    //绘制帧率和模拟速度曲线。
                    let chart_r = Rect::from_min_size(
                        Pos2::new(win_rect.left() + pad, row1_y + card_h + 12.0),
                        Vec2::new(win_w - pad * 2.0, 172.0),
                    );
                    if let Some(w) =
                        tex.get_or_load_icon(ctx, assets, "stonehearth/ui/root/css/images/gui/well.png")
                    {
                        paint_nine_slice(ui.painter(), chart_r, &w, [7.0, 11.0, 7.0, 14.0], 1.0, Color32::WHITE);
                    }
                    draw_fps_tps_chart(ui.painter(), chart_r.shrink(12.0), bench, gpu_name);

                    //汇总采集、农耕和施工产出。
                    let tasks_top = chart_r.bottom() + 12.0;
                    let tasks_r = Rect::from_min_max(
                        Pos2::new(win_rect.left() + pad, tasks_top),
                        Pos2::new(win_rect.right() - pad, win_rect.bottom() - 72.0 - detail_height),
                    );
                    if let Some(w2) =
                        tex.get_or_load_icon(ctx, assets, "stonehearth/ui/root/css/images/gui/well2.png")
                    {
                        paint_nine_slice(ui.painter(), tasks_r, &w2, [7.0, 11.0, 7.0, 14.0], 1.0, Color32::WHITE);
                    }

                    let col_w = (tasks_r.width() - 32.0) / 4.0;
                    let cols = match bench.init.scenario {
                        StressScenario::Colony500 => [
                            (
                                "stonehearth/ui/game/start_menu/images/citizens.png",
                                lang::tr("ui.stress.movement_population"),
                                lang::trf("ui.stress.active_job", &[format_args!("{}", snap.working_total()), format_args!("{}", snap.total_citizens)]),
                                lang::trf("ui.stress.pick_agriculture_construction_move_protect", &[format_args!("{}", snap.active_harvest),
                                        format_args!("{}", snap.active_farm),
                                        format_args!("{}", snap.active_build),
                                        format_args!("{}", snap.active_haul),
                                        format_args!("{}", snap.active_care)]),
                                lang::trf("ui.stress.move_library_material", &[format_args!("{}", bench.items_delivered_events)]),
                            ),
                            (
                                "stonehearth/ui/game/start_menu/images/harvest.png",
                                lang::tr("ui.stress.picking_logging"),
                                lang::trf("ui.stress.collection_complete_location", &[format_args!("{}", bench.harvest_completed_events)]),
                                lang::trf("ui.stress.initial_selection_i_m_woods", &[format_args!("{}", bench.init.harvest_marked_initial)]),
                                lang::trf("ui.stress.remaining_pending_location", &[format_args!("{}", snap.harvest_remaining_marked)]),
                            ),
                            (
                                "stonehearth/ui/game/start_menu/images/zone_farm.png",
                                lang::tr("ui.stress.farming"),
                                lang::trf("ui.stress.zoomed_blocks", &[format_args!("{}", snap.farm_tilled_or_more), format_args!("{}", snap.farm_total)]),
                                lang::trf("ui.stress.growing_total_konda", &[format_args!("{}", snap.farm_planted_or_mature),
                                        format_args!("{}", bench.init.farm_zones_created)]),
                                lang::trf("ui.stress.crops_harvested_stan", &[format_args!("{}", bench.farm_harvested_events)]),
                            ),
                            (
                                "stonehearth/ui/game/start_menu/images/build.png",
                                lang::tr("ui.stress.construction"),
                                lang::trf("ui.stress.built_blocks", &[format_args!("{}", snap.build_voxels_placed), format_args!("{}", snap.build_voxels_total)]),
                                lang::trf("ui.stress.construction_completed_seat", &[format_args!("{}", snap.buildings_completed), format_args!("{}", snap.buildings_total)]),
                                lang::tr("ui.stress.scaffolds_ladders_self_destructive").to_string(),
                            ),
                        ],
                        StressScenario::Battle500v500 => [
                            (
                                "stonehearth/jobs/knight/images/icon.png",
                                lang::tr("ui.stress.front_line"),
                                lang::trf("ui.stress.knights_line_hearthlings", &[format_args!("{}", snap.knights_alive), format_args!("{}", bench.init.knights_spawned)]),
                                lang::trf("ui.stress.infantry_line_hearthlings", &[format_args!("{}", snap.footmen_alive), format_args!("{}", bench.init.footmen_spawned)]),
                                lang::trf("ui.stress.defensive_loud_halo_numbers", &[format_args!("{}", bench.combat_defenses)]),
                            ),
                            (
                                "stonehearth/jobs/archer/images/icon.png",
                                lang::tr("ui.stress.distance_treatment"),
                                lang::trf("ui.stress.archer_hearthlings", &[format_args!("{}", snap.archers_alive), format_args!("{}", bench.init.archers_spawned)]),
                                lang::trf("ui.stress.priest_s_line_hearthlings", &[format_args!("{}", snap.clerics_alive), format_args!("{}", bench.init.clerics_spawned)]),
                                lang::trf("ui.stress.treatment_halo_numbers", &[format_args!("{}", bench.combat_heals)]),
                            ),
                            (
                                "stonehearth/ui/game/start_menu/images/town_defense.png",
                                lang::tr("ui.stress.war_damage_deservation_enemy"),
                                lang::trf("ui.stress.undefeated_down", &[format_args!("{}", snap.standing_citizens()),
                                    format_args!("{}", snap.incapacitated_citizens)]),
                                snap.panic_summary(),
                                lang::trf("ui.stress.enemy_s_surplus_extermination", &[format_args!("{}", snap.alive_hostiles), format_args!("{}", bench.hostiles_defeated_events)]),
                            ),
                            (
                                "stonehearth/jobs/footman/images/icon.png",
                                lang::tr("ui.stress.s_like_war_act"),
                                lang::trf("ui.stress.accumulated_numbers", &[format_args!("{}", bench.combat_attacks)]),
                                lang::trf("ui.stress.hits_skills_numbers", &[format_args!("{}", bench.combat_hits)]),
                                lang::trf("ui.stress.s_now_airballs_quantum", &[format_args!("{}", snap.active_projectiles)]),
                            ),
                        ],
                    };
                    for (i, (icon_p, heading, l1, l2, l3)) in cols.into_iter().enumerate() {
                        let cr = Rect::from_min_size(
                            Pos2::new(tasks_r.left() + 16.0 + i as f32 * col_w, tasks_r.top() + 12.0),
                            Vec2::new(col_w - 8.0, tasks_r.height() - 24.0),
                        );
                        let cp = ui.painter().with_clip_rect(cr);
                        if let Some(ic) = tex.get_or_load_icon(ctx, assets, icon_p) {
                            let ir = Rect::from_min_size(cr.min + Vec2::new(2.0, 2.0), Vec2::splat(36.0));
                            cp.image(ic.id(), ir, full_uv, Color32::WHITE);
                        }
                        paint_outlined_text(
                            &cp,
                            Pos2::new(cr.left() + 44.0, cr.top() + 20.0),
                            Align2::LEFT_CENTER,
                            heading,
                            FontId::proportional(16.0),
                            Color32::from_rgb(0xff, 0xc0, 0x00),
                            1.2,
                        );
                        let body_r = Rect::from_min_max(Pos2::new(cr.left() + 4.0, cr.top() + 46.0), cr.max);
                        sh_clipped_child(ui, body_r, |ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(l1).size(13.5).strong().color(Color32::WHITE));
                                ui.add_space(4.0);
                                ui.label(RichText::new(l2).size(12.5).color(Color32::from_rgb(220, 214, 198)));
                                ui.add_space(4.0);
                                ui.label(RichText::new(l3).size(12.5).color(Color32::from_rgb(164, 224, 148)));
                            });
                        });
                    }

                    if battle {
                        for (index, line) in [bench.cleric_summary(), bench.status_summary()].into_iter().enumerate() {
                            let pos = Pos2::new(tasks_r.center().x, tasks_r.bottom() + 17.0 + index as f32 * 28.0);
                            paint_outlined_text(ui.painter(), pos, Align2::CENTER_CENTER, &line,
                                FontId::proportional(14.0), Color32::from_rgb(164, 224, 148), 1.0);
                        }
                    }
                    if let Some(line) = &medicine {
                        paint_outlined_text(ui.painter(), Pos2::new(tasks_r.center().x, tasks_r.bottom() + detail_height - 11.0),
                            Align2::CENTER_CENTER, line, FontId::proportional(14.0),
                            Color32::from_rgb(164, 224, 148), 1.0);
                    }

                    //底部为复制、重测、继续游览和返回首页按钮。
                    let btn_y = win_rect.bottom() - 56.0;
                    let btn_h = 42.0;
                    let copy_lbl = if bench.copied_feedback_timer > 0.0 {
                        lang::tr("ui.stress.copyed_report")
                    } else {
                        lang::tr("ui.stress.copy_performance_report")
                    };
                    if sh_green_button(
                        ui,
                        ctx,
                        tex,
                        assets,
                        Rect::from_min_size(Pos2::new(win_rect.left() + pad, btn_y), Vec2::new(152.0, btn_h)),
                        copy_lbl,
                        15.0,
                        0.9,
                    )
                    .clicked()
                    {
                        let text = bench.format_report_text(gpu_name);
                        ctx.copy_text(text);
                        bench.copied_feedback_timer = 2.5;
                        actions.small_click = true;
                    }
                    if sh_green_button(
                        ui,
                        ctx,
                        tex,
                        assets,
                        Rect::from_min_size(
                            Pos2::new(win_rect.left() + pad + 164.0, btn_y),
                            Vec2::new(136.0, btn_h),
                        ),
                        lang::tr("ui.stress.repressurization"),
                        15.0,
                        0.9,
                    )
                    .clicked()
                    {
                        actions.start_debug_scene = Some(DebugScene::Stress(bench.init.scenario));
                    }
                    let roam_lbl = match bench.init.scenario {
                        StressScenario::Colony500 => lang::tr("ui.stress.keep_visiting_colonies"),
                        StressScenario::Battle500v500 => lang::tr("ui.stress.keep_watching_battle"),
                    };
                    if sh_green_button(
                        ui,
                        ctx,
                        tex,
                        assets,
                        Rect::from_min_size(
                            Pos2::new(win_rect.right() - pad - 314.0, btn_y),
                            Vec2::new(152.0, btn_h),
                        ),
                        roam_lbl,
                        15.0,
                        0.9,
                    )
                    .clicked()
                    {
                        actions.resume_stress_roam = true;
                        actions.closed_menu = true;
                    }
                    if sh_flat_button(
                        ui,
                        ctx,
                        tex,
                        assets,
                        Rect::from_min_size(
                            Pos2::new(win_rect.right() - pad - 150.0, btn_y),
                            Vec2::new(150.0, btn_h),
                        ),
                        lang::tr("ui.stress.back_home"),
                        15.5,
                        0.9,
                        true,
                    )
                    .clicked()
                    {
                        actions.back_to_menu = true;
                        actions.closed_menu = true;
                    }
                });
        });
    if response.is_top_modal && !response.any_popup_open && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        actions.resume_stress_roam = true;
        actions.closed_menu = true;
    }
}

//在凹槽内绘制 FPS（暖金）与 TPS（翠绿）时间序列折线图
fn draw_fps_tps_chart(painter: &egui::Painter, rect: Rect, bench: &StressBenchState, gpu_name: &str) {
    let p = painter.with_clip_rect(rect);
    let header_y = rect.top() + 10.0;
    paint_outlined_text(
        &p,
        Pos2::new(rect.left() + 4.0, header_y),
        Align2::LEFT_CENTER,
        &lang::trf("ui.stress.real_time_performance_curve_gpu", &[format_args!("{gpu_name}")]),
        FontId::proportional(13.5),
        Color32::from_rgb(240, 232, 210),
        1.0,
    );
    p.text(
        Pos2::new(rect.right() - 4.0, header_y),
        Align2::RIGHT_CENTER,
        lang::tr("ui.stress.fps_kim_tps_green"),
        FontId::proportional(12.5),
        Color32::from_rgb(232, 224, 198),
    );

    let plot = Rect::from_min_max(
        Pos2::new(rect.left() + 38.0, rect.top() + 26.0),
        Pos2::new(rect.right() - 8.0, rect.bottom() - 8.0),
    );
    p.rect_filled(plot, 2.0, Color32::from_rgba_unmultiplied(18, 16, 13, 180));

    let max_val = bench
        .fps_chart
        .iter()
        .chain(bench.tps_chart.iter())
        .copied()
        .fold(60.0_f32, f32::max)
        .max(30.0);
    let y_cap = (max_val / 30.0).ceil() * 30.0;

    for step in 0..=3 {
        let t = step as f32 / 3.0;
        let y = plot.bottom() - t * plot.height();
        p.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(130, 120, 96, 70)),
        );
        p.text(
            Pos2::new(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{:.0}", y_cap * t),
            FontId::proportional(10.5),
            Color32::from_rgb(186, 178, 158),
        );
    }

    let draw_series = |vals: &[f32], col: Color32| {
        if vals.len() < 2 {
            return;
        }
        let n = (vals.len() - 1) as f32;
        let pts: Vec<Pos2> = vals
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let x = plot.left() + (i as f32 / n) * plot.width();
                let y = plot.bottom() - (v / y_cap).clamp(0.0, 1.0) * plot.height();
                Pos2::new(x, y)
            })
            .collect();
        p.add(egui::Shape::line(pts, Stroke::new(2.0_f32, col)));
    };
    draw_series(&bench.tps_chart, Color32::from_rgb(104, 218, 108));
    draw_series(&bench.fps_chart, Color32::from_rgb(255, 225, 86));
}
