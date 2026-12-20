use sh_assets::i18n as lang;
use egui::{Align2, Color32, Context, Rect, RichText, ScrollArea, Sense, Vec2};
use sh_assets::AssetDatabase;
use sh_assets::logger::{self, LogLevel};

use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{
    SkinButtonStyle, WindowPosition, checkbox, game_window, paint_skin_row, skin_button_variant,
    skin_section_bar, skin_tab,
};
use crate::ui_hud::skin;

const CATEGORIES: [&str; 11] = ["all", "mods", "native", "sim", "net", "render", "audio", "dev", "assets", "panic", "core"];
const ICON_ERR: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/city_tier_dialog/images/redXSmaller.png";
const ICON_WARN: &str = "stonehearth/ui/game/bulletin/bulletin_notification/images/alert_icon.png";
const ICON_INFO: &str = "stonehearth/ui/game/bulletin/bulletin_notification/images/info_icon.png";

//筛选和查看日志，支持复制与导出。
pub fn draw_dev_log_window(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    state: &mut UiState,
    actions: &mut UiActions,
) {
    if !state.show_dev_log {
        return;
    }

    let mut open = true;
    let (errs, warns, total) = logger::counts();
    game_window(
        ctx,
        tex,
        assets,
        "sh_dev_log_window",
        &lang::trf("ui.dev_log.log_error_warning_total_article", &[format_args!("{errs}"), format_args!("{warns}"), format_args!("{total}")]),
        Vec2::new(1020.0, 640.0),
        WindowPosition::TitleDrag(egui::pos2(120.0, 58.0)),
        &mut open,
        |ui, tex| {
            let entries = logger::snapshot_logs();

            //日志筛选、搜索和导出控件。
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if skin_button_variant(
                    ui,
                    tex,
                    assets,
                    &lang::trf("ui.dev_log.error", &[format_args!("{errs}")]),
                    Vec2::new(88.0, 32.0),
                    if state.log_show_error { SkinButtonStyle::Red } else { SkinButtonStyle::Metal },
                )
                .clicked()
                {
                    state.log_show_error = !state.log_show_error;
                    actions.small_click = true;
                }
                if skin_button_variant(
                    ui,
                    tex,
                    assets,
                    &lang::trf("ui.dev_log.warning", &[format_args!("{warns}")]),
                    Vec2::new(88.0, 32.0),
                    if state.log_show_warn { SkinButtonStyle::Warn } else { SkinButtonStyle::Metal },
                )
                .clicked()
                {
                    state.log_show_warn = !state.log_show_warn;
                    actions.small_click = true;
                }
                if skin_button_variant(
                    ui,
                    tex,
                    assets,
                    lang::tr("ui.dev_log.information"),
                    Vec2::new(66.0, 32.0),
                    if state.log_show_info { SkinButtonStyle::Blue } else { SkinButtonStyle::Metal },
                )
                .clicked()
                {
                    state.log_show_info = !state.log_show_info;
                    actions.small_click = true;
                }
                if skin_button_variant(
                    ui,
                    tex,
                    assets,
                    lang::tr("ui.dev_log.debug"),
                    Vec2::new(66.0, 32.0),
                    if state.log_show_debug { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal },
                )
                .clicked()
                {
                    state.log_show_debug = !state.log_show_debug;
                    actions.small_click = true;
                }

                checkbox(ui, tex, assets, lang::tr("ui.dev_log.automatically_scroll_bottom"), &mut state.log_auto_scroll);

                skin::search(ui, tex, assets, &mut state.log_search, lang::tr("ui.dev_log.filter_keywords"), 184.0);

                if skin_button_variant(ui, tex, assets, lang::tr("ui.dev_log.clear"), Vec2::new(66.0, 32.0), SkinButtonStyle::Red).clicked() {
                    logger::clear_logs();
                    state.log_selected_id = None;
                    actions.small_click = true;
                }
                if skin_button_variant(ui, tex, assets, lang::tr("ui.dev_log.copy_all"), Vec2::new(88.0, 32.0), SkinButtonStyle::Metal).clicked() {
                    ctx.copy_text(logger::export_all_text());
                    actions.small_click = true;
                }
                if skin_button_variant(ui, tex, assets, "Player.log", Vec2::new(108.0, 32.0), SkinButtonStyle::Metal).clicked() {
                    actions.open_player_log = true;
                    actions.small_click = true;
                }
                if skin_button_variant(ui, tex, assets, lang::tr("ui.dev_log.log_directory"), Vec2::new(98.0, 32.0), SkinButtonStyle::Metal).clicked() {
                    actions.open_logs_folder = true;
                    actions.small_click = true;
                }
            });

            //按模块切换日志。
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for cat in CATEGORIES {
                    let active = state.log_category_filter == cat;
                    let lbl = match cat {
                        "all" => lang::tr("ui.dev_log.all"),
                        "mods" => lang::tr("ui.dev_log.mods"),
                        "native" => "DLL",
                        "sim" => lang::tr("ui.dev_log.simulation"),
                        "net" => lang::tr("ui.dev_log.multiplayer"),
                        "render" => lang::tr("ui.dev_log.render"),
                        "audio" => lang::tr("ui.dev_log.audio"),
                        "dev" => lang::tr("ui.dev_log.development"),
                        "assets" => lang::tr("ui.dev_log.resources"),
                        "panic" => lang::tr("ui.dev_log.unusual"),
                        _ => lang::tr("ui.dev_log.core"),
                    };
                    if skin_tab(ui, tex, assets, lbl, Vec2::new(72.0, 30.0), active).clicked() {
                        state.log_category_filter = cat.to_string();
                        actions.small_click = true;
                    }
                }
            });
            ui.add_space(4.0);

            let q = state.log_search.trim().to_ascii_lowercase();
            let filtered: Vec<_> = entries
                .iter()
                .filter(|e| {
                    let lvl_ok = match e.level {
                        LogLevel::Error => state.log_show_error,
                        LogLevel::Warn => state.log_show_warn,
                        LogLevel::Info => state.log_show_info,
                        LogLevel::Debug => state.log_show_debug,
                    };
                    let cat_ok = state.log_category_filter == "all" || e.category == state.log_category_filter;
                    let q_ok = q.is_empty()
                        || e.message.to_ascii_lowercase().contains(&q)
                        || e.category.to_ascii_lowercase().contains(&q)
                        || e.target.to_ascii_lowercase().contains(&q);
                    lvl_ok && cat_ok && q_ok
                })
                .collect();

            // 上部石炉凹陷日志表 + 底部选中日志详情框
            let avail = ui.available_rect_before_wrap();
            let detail_h = 128.0;
            let list_r = Rect::from_min_max(
                avail.min,
                egui::pos2(avail.right(), (avail.bottom() - detail_h - 8.0).max(avail.top() + 120.0)),
            );
            let detail_r = Rect::from_min_max(
                egui::pos2(avail.left(), list_r.bottom() + 8.0),
                avail.max,
            );
            ui.allocate_rect(avail, Sense::hover());
            skin::well(ui, tex, assets, list_r);
            skin::well(ui, tex, assets, detail_r);

            skin::region(ui, list_r.shrink(8.0), |ui| {
                if filtered.is_empty() {
                    ui.label(RichText::new(lang::tr("ui.dev_log.log_log_available_under_current"))
                        .size(13.0).color(Color32::from_rgb(186, 178, 160)));
                    return;
                }
                ui.spacing_mut().item_spacing.y = 2.0;
                ScrollArea::vertical()
                    .id_salt("dev_log_scroll")
                    .stick_to_bottom(state.log_auto_scroll)
                    .show_rows(ui, 26.0, filtered.len(), |ui, range| {
                        for row_i in range {
                            let e = filtered[row_i];
                            let col = level_color(e.level);
                            let selected = state.log_selected_id == Some(e.id);
                            let (row_r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
                            paint_skin_row(ui, row_r, selected, resp.hovered(), row_i.is_multiple_of(2));

                            let icon_path = match e.level {
                                LogLevel::Error => ICON_ERR,
                                LogLevel::Warn => ICON_WARN,
                                _ => ICON_INFO,
                            };
                            let ir = Rect::from_min_size(row_r.min + Vec2::new(6.0, 4.0), Vec2::splat(18.0));
                            if let Some(ic) = tex.get_or_load_icon(ctx, assets, icon_path) {
                                skin::icon(ui, &ic, ir, Color32::WHITE);
                            }

                            let repeat = if e.repeat_count > 1 {
                                format!(" (×{})", e.repeat_count)
                            } else {
                                String::new()
                            };
                            let preview = e.message.lines().next().unwrap_or("");
                            let source = if e.category == "native" { &e.target } else { &e.category };
                            let line = format!("[{}] [{source}] {preview}{repeat}", e.timestamp);
                            let tr = Rect::from_min_max(
                                egui::pos2(ir.right() + 6.0, row_r.top()),
                                egui::pos2(row_r.right() - 6.0, row_r.bottom()),
                            );
                            ui.painter().with_clip_rect(tr.intersect(ui.clip_rect())).text(
                                Align2::LEFT_CENTER.pos_in_rect(&tr),
                                Align2::LEFT_CENTER,
                                line,
                                egui::FontId::proportional(13.0),
                                col,
                            );

                            if resp.clicked() {
                                state.log_selected_id = Some(e.id);
                                actions.small_click = true;
                            }
                        }
                    });
            });

            skin::region(ui, detail_r.shrink(8.0), |ui| {
                if let Some(sel_id) = state.log_selected_id
                    && let Some(e) = entries.iter().find(|x| x.id == sel_id)
                {
                    ui.horizontal(|ui| {
                        ui.colored_label(
                            level_color(e.level),
                            lang::trf("ui.dev_log.modules_repeat_numbers", &[format_args!("{}", e.timestamp),
                                format_args!("{}", e.level.tag()),
                                format_args!("{}", e.target),
                                format_args!("{}", e.repeat_count)]),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if skin_button_variant(ui, tex, assets, lang::tr("ui.dev_log.copy_article"), Vec2::new(92.0, 28.0), SkinButtonStyle::Gold).clicked() {
                                ctx.copy_text(format!("[{}] [{}] [{}] {}", e.timestamp, e.level.tag(), e.target, e.message));
                                actions.small_click = true;
                            }
                        });
                    });
                    ui.add_space(2.0);
                    ScrollArea::vertical().id_salt("dev_log_detail").show(ui, |ui| {
                        ui.label(RichText::new(&e.message).size(13.0).color(Color32::from_rgb(240, 234, 222)));
                    });
                } else {
                    skin_section_bar(ui, tex, assets, logger::file_error().unwrap_or(lang::tr("ui.dev_log.log_details_logs_player_log")));
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(lang::tr("ui.dev_log.click_any_log_line_above"))
                            .size(13.0)
                            .color(Color32::from_rgb(198, 190, 172)),
                    );
                }
            });
        },
    );
    if !open {
        state.show_dev_log = false;
        actions.closed_menu = true;
    }
}

fn level_color(level: LogLevel) -> Color32 {
    match level {
        LogLevel::Error => Color32::from_rgb(255, 126, 118),
        LogLevel::Warn => Color32::from_rgb(255, 220, 102),
        LogLevel::Info => Color32::from_rgb(238, 234, 224),
        LogLevel::Debug => Color32::from_rgb(168, 178, 192),
    }
}
