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

const CATEGORIES: [&str; 9] = ["all", "mods", "native", "sim", "net", "render", "audio", "dev", "core"];
const ICON_ERR: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/city_tier_dialog/images/redXSmaller.png";
const ICON_WARN: &str = "stonehearth/ui/game/bulletin/bulletin_notification/images/alert_icon.png";
const ICON_INFO: &str = "stonehearth/ui/game/bulletin/bulletin_notification/images/info_icon.png";
const ICON_SEARCH: &str = "stonehearth/ui/game/modes/build_mode/building_templates/images/search_icon.png";

// 石炉原版画风实时开发者日志控制台（四级过滤、模块页签、搜索、重复折叠计数、详情区、复制与导出）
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
        &format!("实时日志控制台 · 错误 {errs} · 警告 {warns} · 共 {total}"),
        Vec2::new(1020.0, 640.0),
        WindowPosition::TitleDrag(egui::pos2(120.0, 58.0)),
        &mut open,
        |ui, tex| {
            let entries = logger::snapshot_logs();

            // 顶部石炉原版过滤按钮、复选框、搜索框与导出操作
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                if skin_button_variant(
                    ui,
                    tex,
                    assets,
                    &format!("错误 {errs}"),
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
                    &format!("警告 {warns}"),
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
                    "信息",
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
                    "调试",
                    Vec2::new(66.0, 32.0),
                    if state.log_show_debug { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal },
                )
                .clicked()
                {
                    state.log_show_debug = !state.log_show_debug;
                    actions.small_click = true;
                }

                checkbox(ui, tex, assets, "自动滚底", &mut state.log_auto_scroll);

                let (sr, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                if let Some(ic) = tex.get_or_load_icon(ctx, assets, ICON_SEARCH) {
                    skin::icon(ui, &ic, sr, Color32::WHITE);
                }
                ui.add(
                    egui::TextEdit::singleline(&mut state.log_search)
                        .hint_text("过滤关键词...")
                        .desired_width(154.0),
                );

                if skin_button_variant(ui, tex, assets, "清空", Vec2::new(66.0, 32.0), SkinButtonStyle::Red).clicked() {
                    logger::clear_logs();
                    state.log_selected_id = None;
                    actions.small_click = true;
                }
                if skin_button_variant(ui, tex, assets, "复制全部", Vec2::new(88.0, 32.0), SkinButtonStyle::Metal).clicked() {
                    ctx.copy_text(logger::export_all_text());
                    actions.small_click = true;
                }
                if skin_button_variant(ui, tex, assets, "打开 logs/", Vec2::new(98.0, 32.0), SkinButtonStyle::Metal).clicked() {
                    actions.open_logs_folder = true;
                    actions.small_click = true;
                }
            });

            // 石炉原版页签式模块分类条
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for cat in CATEGORIES {
                    let active = state.log_category_filter == cat;
                    let lbl = match cat {
                        "all" => "全部",
                        "mods" => "模组",
                        "native" => "DLL",
                        "sim" => "模拟",
                        "net" => "联机",
                        "render" => "渲染",
                        "audio" => "音频",
                        "dev" => "开发",
                        _ => "核心",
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
                ScrollArea::vertical()
                    .id_salt("dev_log_scroll")
                    .stick_to_bottom(state.log_auto_scroll)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if filtered.is_empty() {
                            ui.label(
                                RichText::new("当前筛选条件下暂无日志记录。")
                                    .size(13.0)
                                    .color(Color32::from_rgb(186, 178, 160)),
                            );
                        }
                        for (row_i, e) in filtered.iter().enumerate() {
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
                            let line = format!("[{}] [{}] {preview}{repeat}", e.timestamp, e.category);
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
                            format!("[{}] [{}] 模块={} · 重复 {} 次", e.timestamp, e.level.tag(), e.target, e.repeat_count),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if skin_button_variant(ui, tex, assets, "复制该条", Vec2::new(92.0, 28.0), SkinButtonStyle::Gold).clicked() {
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
                    skin_section_bar(ui, tex, assets, "日志详情 · 自动落盘 logs/latest.log");
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("点击上方任意日志行可查看完整正文、模块来源并一键复制。")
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
