use egui::{Align2, Color32, Context, Order, Pos2, Rect, RichText, Sense, Vec2};
use sh_assets::AssetDatabase;
use sh_assets::mod_manager::{
    DiscoveredMod, ModIssueSeverity, auto_sort_active_order, reconcile_config, validate_load_order,
};
use sh_mods::ModRuntime;

use crate::ui::{SelectedTarget, StartSubMenu, ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{
    SkinButtonStyle, WindowPosition, border_image, control_font, game_modal, paint_skin_row,
    skin_button_variant, skin_icon_button, skin_section_bar, skin_tab,
};
use crate::ui_hud::skin;

const ICON_OK: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/city_tier_dialog/images/greenCheckSmaller.png";
const ICON_ERR: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/city_tier_dialog/images/redXSmaller.png";
const ICON_WARN: &str = "stonehearth/ui/game/bulletin/bulletin_notification/images/alert_icon.png";
const ICON_MOD: &str = "stonehearth/ui/shell/mods/images/edit_template_mod.png";
const ICON_SEARCH: &str = "stonehearth/ui/game/modes/build_mode/building_templates/images/search_icon.png";
const ICON_UP: &str = "stonehearth/ui/shell/mods/images/up_arrow.png";
const ICON_DOWN: &str = "stonehearth/ui/shell/mods/images/down_arrow.png";
const ICON_LEFT: &str = "stonehearth/ui/shell/mods/images/left_arrow.png";
const ICON_RIGHT: &str = "stonehearth/ui/shell/mods/images/right_arrow.png";
const ICON_PARCHMENT: &str = "stonehearth/ui/shell/mods/images/parchment.png";

//原生代码通告与建筑警报共用可用位置，点击可查看公告列表。
pub fn draw_mod_toasts(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    scripts: &ModRuntime,
    state: &mut UiState,
    tool: &mut ToolMode,
    notices: Option<&mut crate::ui_build_designer::Notices>,
    actions: &mut UiActions,
) {
    let toasts = scripts.toasts_snapshot();
    let Some(toast) = toasts.last() else {
        return;
    };
    if state.open_submenu == Some(StartSubMenu::Bulletins) {
        return;
    }
    if let Some(rows) = notices {
        let icon = "stonehearth/ui/game/bulletin/bulletin_notification/images/info_icon.png";
        let response = rows.row(ctx, tex, assets, egui::Id::new("mod_notification"), icon,
            &toast.title, &toast.body, false, 1.0, 1.0);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            state.toggle_command_menu(StartSubMenu::Bulletins, tool);
            actions.opened_menu = true;
        }
        return;
    }
    let screen = ctx.available_rect();
    let width = (screen.width() - 20.0).clamp(1.0, 587.0);
    let pos = egui::pos2(
        (screen.right() - 598.0).max(screen.left() + 5.0),
        screen.top() + 220.0_f32.min(screen.height() * 0.32) - 25.0,
    );
    egui::Area::new("mod_notification".into())
        .order(Order::Background)
        .movable(false)
        .default_size(Vec2::new(width, 114.0))
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_width(width);
            let body = ui.painter().layout(
                toast.body.clone(),
                egui::FontId::proportional(14.0),
                Color32::WHITE,
                (width - 40.0).max(1.0),
            );
            let title = ui.painter().layout(
                toast.title.clone(),
                control_font(24.0),
                Color32::from_rgb(179, 155, 91),
                (width - 40.0).max(1.0),
            );
            let (rect, response) = ui.allocate_exact_size(
                Vec2::new(width, 25.0 + 62.0 + title.size().y + body.size().y),
                Sense::click(),
            );
            let bg = Rect::from_min_max(rect.min + egui::vec2(0.0, 25.0), rect.max);
            if let Some(img) = tex.get_or_load_icon(
                ctx,
                assets,
                "stonehearth/ui/game/bulletin/bulletin_notification/images/alert_bg.png",
            ) {
                border_image(
                    ui.painter(),
                    bg,
                    &img,
                    [10.0, 10.0, 10.0, 14.0],
                    [10.0, 10.0, 10.0, 14.0],
                    10.0,
                    Color32::WHITE,
                );
            }
            ui.painter()
                .rect_filled(bg.shrink2(egui::vec2(10.0, 14.0)), 0.0, Color32::from_rgb(49, 47, 47));
            let top = bg.top() + 36.0;
            let height = title.size().y;
            ui.painter().galley(
                egui::pos2(bg.center().x - title.size().x * 0.5, top),
                title,
                Color32::WHITE,
            );
            ui.painter().galley(
                egui::pos2(bg.center().x - body.size().x * 0.5, top + height + 3.0),
                body,
                Color32::WHITE,
            );
            if let Some(img) = tex.get_or_load_icon(
                ctx,
                assets,
                "stonehearth/ui/game/bulletin/bulletin_notification/images/info_icon.png",
            ) {
                let icon = Align2::CENTER_TOP.anchor_size(rect.center_top(), Vec2::splat(45.0));
                ui.painter().image(
                    img.id(),
                    icon,
                    Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                state.toggle_command_menu(StartSubMenu::Bulletins, tool);
                actions.opened_menu = true;
            }
        });
}

// 石炉原版画风三栏模组管理器（左：未启用 Mod，中：启用与加载顺序，右：羊皮纸详情/依赖诊断/原生 DLL）
pub fn draw_mods_panel(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    scripts: &ModRuntime,
    ui_state: &mut UiState,
    actions: &mut UiActions,
) {
    if !ui_state.show_mods_panel {
        return;
    }

    //扫描结果只覆盖管理器的目录，运行中的模型、规则和原生代码仍使用已挂载版本。
    let discovered = ui_state.scanned_mods.as_deref().unwrap_or(&assets.discovered_mods);
    if ui_state.mod_draft_config.is_none() {
        ui_state.mod_draft_config = Some(reconcile_config(discovered, &assets.mod_config));
        ui_state.mod_selected_ns = assets.mod_config.active_order.first().cloned();
    }

    let mut open = true;
    game_modal(
        ctx,
        tex,
        assets,
        "mods_panel",
        &sh_assets::i18n::t("ui.mods.title"),
        Vec2::new(1140.0, 710.0),
        WindowPosition::Centered,
        &mut open,
        |ui, tex| {
            let by_name: std::collections::HashMap<_, _> = discovered.iter()
                .map(|m| (m.namespace.as_str(), m)).collect();
            let find_mod = |ns: &str| -> Option<&DiscoveredMod> { by_name.get(ns).copied() };

            let draft = ui_state.mod_draft_config.as_mut().expect("模组草稿已初始化");
            let mut issues = if ui_state.scanned_mods.is_none() && draft.active_order == assets.mod_config.active_order {
                assets.mod_issues.clone()
            } else {
                validate_load_order(discovered, &draft.active_order)
            };
            if let Some(message) = &ui_state.mod_reload_error {
                issues.push(sh_assets::mod_manager::ModIssue {
                    severity: ModIssueSeverity::Error, mod_ns: "模组管理".into(), message: message.clone(),
                });
            }
            let err_cnt = issues.iter().filter(|i| i.severity == ModIssueSeverity::Error).count();
            let warn_cnt = issues.iter().filter(|i| i.severity == ModIssueSeverity::Warning).count();
            let dirty = draft.active_order != assets.mod_config.active_order
                || draft.disabled != assets.mod_config.disabled || draft.trusted_native != assets.mod_config.trusted_native;

            // 顶部石炉凹槽状态与搜索条
            let top_r = Rect::from_min_size(
                ui.available_rect_before_wrap().min,
                Vec2::new(ui.available_width(), 38.0),
            );
            ui.allocate_rect(top_r, Sense::hover());
            skin::border(
                ui,
                tex,
                assets,
                "stonehearth/ui/root/css/images/gui/well2.png",
                top_r,
                [7.0, 7.0, 7.0, 7.0],
            );
            skin::region(ui, top_r.shrink2(Vec2::new(10.0, 5.0)), |ui| {
                ui.horizontal(|ui| {
                    let st_icon = if err_cnt > 0 {
                        ICON_ERR
                    } else if warn_cnt > 0 {
                        ICON_WARN
                    } else {
                        ICON_OK
                    };
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                    if let Some(ic) = tex.get_or_load_icon(ctx, assets, st_icon) {
                        skin::icon(ui, &ic, ir, Color32::WHITE);
                    }
                    let summary_col = if err_cnt > 0 {
                        Color32::from_rgb(255, 134, 122)
                    } else if warn_cnt > 0 {
                        Color32::from_rgb(255, 214, 96)
                    } else {
                        Color32::from_rgb(168, 236, 174)
                    };
                    let summary = if ui_state.mod_reload_error.is_some() {
                        "操作失败，已保留原配置。请查看诊断。".to_string()
                    } else if ui_state.scanned_mods.is_some() || dirty {
                        format!("草稿启用 {} / {} · 错误 {err_cnt} · 警告 {warn_cnt} · 保存后生效",
                            draft.active_order.len(), discovered.len())
                    } else {
                        format!("已启用 {} / 共 {} 个模组 · 错误 {err_cnt} · 警告 {warn_cnt} · 后加载覆盖先加载",
                            draft.active_order.len(), discovered.len())
                    };
                    ui.label(RichText::new(summary).font(control_font(14.5)).color(summary_col));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut ui_state.mod_search)
                                .hint_text("搜索模组名称 / 命名空间 / 作者...")
                                .desired_width(230.0),
                        );
                        let (sr, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                        if let Some(ic) = tex.get_or_load_icon(ctx, assets, ICON_SEARCH) {
                            skin::icon(ui, &ic, sr, Color32::WHITE);
                        }
                    });
                });
            });
            ui.add_space(6.0);

            // 主体三栏区域（预留底部石炉操作栏 50px）
            let avail = ui.available_rect_before_wrap();
            let body_h = (avail.height() - 52.0).max(200.0);
            let body = Rect::from_min_size(avail.min, Vec2::new(avail.width(), body_h));
            let col1_w = (body.width() * 0.26).clamp(220.0, 300.0);
            let col2_w = (body.width() * 0.35).clamp(280.0, 410.0);
            let r_inactive = Rect::from_min_size(body.min, Vec2::new(col1_w, body_h));
            let r_active = Rect::from_min_size(
                egui::pos2(r_inactive.right() + 8.0, body.top()),
                Vec2::new(col2_w, body_h),
            );
            let r_detail = Rect::from_min_max(
                egui::pos2(r_active.right() + 8.0, body.top()),
                body.max,
            );
            ui.allocate_rect(body, Sense::hover());

            skin::well(ui, tex, assets, r_inactive);
            skin::well(ui, tex, assets, r_active);
            skin::well(ui, tex, assets, r_detail);

            let query = ui_state.mod_search.trim().to_ascii_lowercase();
            let matches_query = |ns: &str| -> bool {
                if query.is_empty() {
                    return true;
                }
                if ns.contains(&query) {
                    return true;
                }
                find_mod(ns).is_some_and(|m| {
                    m.display_name.to_ascii_lowercase().contains(&query)
                        || m.author.to_ascii_lowercase().contains(&query)
                })
            };

            // 左栏：未启用模组
            let mut to_enable: Option<String> = None;
            skin::region(ui, r_inactive.shrink(8.0), |ui| {
                skin_section_bar(ui, tex, assets, &format!("未启用模组 ({})", draft.disabled.len()));
                ui.add_space(4.0);
                egui::ScrollArea::vertical().id_salt("mods_inactive_list").show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if draft.disabled.is_empty() {
                        ui.label(
                            RichText::new("暂无未启用模组。\n可将 .smod 或模组文件夹放入 mods/ 后点击「重新扫描」，或点击下方「生成枪手示例」体验。")
                                .size(12.5)
                                .color(Color32::from_rgb(186, 178, 160)),
                        );
                    }
                    let mut row_i = 0usize;
                    for ns in &draft.disabled {
                        if !matches_query(ns) {
                            continue;
                        }
                        let (row_r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::hover());
                        if !ui.is_rect_visible(row_r) {
                            row_i += 1;
                            continue;
                        }
                        let m = find_mod(ns);
                        let name = m.map(|x| x.display_name.as_str()).unwrap_or(ns.as_str());
                        let broken = m.is_some_and(|x| x.parse_error.is_some());
                        let selected = ui_state.mod_selected_ns.as_deref() == Some(ns.as_str());
                        let click_r = Rect::from_min_max(row_r.min, egui::pos2(row_r.right() - 34.0, row_r.bottom()));
                        let resp = ui.interact(click_r, ui.id().with(("inactive", ns)), Sense::click());
                        paint_skin_row(ui, row_r, selected, resp.hovered(), row_i.is_multiple_of(2));
                        row_i += 1;

                        let icon_r = Rect::from_min_size(row_r.min + Vec2::new(6.0, 6.0), Vec2::splat(22.0));
                        if let Some(ic) = tex.get_or_load_icon(ctx, assets, if broken { ICON_ERR } else { ICON_MOD }) {
                            skin::icon(ui, &ic, icon_r, Color32::WHITE);
                        }
                        let text_r = Rect::from_min_max(
                            egui::pos2(icon_r.right() + 6.0, row_r.top()),
                            egui::pos2(click_r.right() - 4.0, row_r.bottom()),
                        );
                        skin::caption(
                            ui,
                            text_r,
                            Align2::LEFT_CENTER,
                            name,
                            14.0,
                            if broken { Color32::from_rgb(255, 128, 118) } else { Color32::WHITE },
                        );

                        let btn_r = Rect::from_min_size(egui::pos2(row_r.right() - 32.0, row_r.top() + 3.0), Vec2::splat(28.0));
                        skin::region(ui, btn_r, |ui| {
                            if skin_icon_button(
                                ui,
                                tex,
                                assets,
                                ICON_RIGHT,
                                Vec2::splat(28.0),
                                SkinButtonStyle::Green,
                                !broken,
                                if broken { "Manifest 损坏，无法启用" } else { "启用此模组" },
                            )
                            .clicked()
                            {
                                to_enable = Some(ns.clone());
                            }
                        });

                        if resp.clicked() {
                            ui_state.mod_selected_ns = Some(ns.clone());
                            actions.small_click = true;
                        }
                        if resp.double_clicked() && !broken {
                            to_enable = Some(ns.clone());
                        }
                    }
                });
            });
            if let Some(ns) = to_enable {
                draft.disabled.retain(|x| x != &ns);
                if !draft.active_order.contains(&ns) {
                    draft.active_order.push(ns.clone());
                }
                ui_state.mod_selected_ns = Some(ns);
                actions.small_click = true;
            }

            // 中栏：已启用与加载顺序（原版石炉上下左右箭头按钮）
            let mut move_op: Option<(usize, isize)> = None;
            let mut to_disable: Option<String> = None;
            skin::region(ui, r_active.shrink(8.0), |ui| {
                skin_section_bar(
                    ui,
                    tex,
                    assets,
                    &format!("已启用与加载顺序 ({})", draft.active_order.len()),
                );
                ui.add_space(4.0);
                let len = draft.active_order.len();
                egui::ScrollArea::vertical().id_salt("mods_active_list").show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let mut row_i = 0usize;
                    for (idx, ns) in draft.active_order.iter().enumerate() {
                        if !matches_query(ns) {
                            continue;
                        }
                        let (row_r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::hover());
                        if !ui.is_rect_visible(row_r) {
                            row_i += 1;
                            continue;
                        }
                        let m = find_mod(ns);
                        let is_core = m.is_some_and(|x| x.is_core);
                        let name = m.map(|x| x.display_name.as_str()).unwrap_or(ns.as_str());
                        let has_err = issues.iter().any(|i| i.mod_ns == *ns && i.severity == ModIssueSeverity::Error);
                        let has_warn = issues.iter().any(|i| i.mod_ns == *ns && i.severity == ModIssueSeverity::Warning);
                        let selected = ui_state.mod_selected_ns.as_deref() == Some(ns.as_str());
                        let controls_w = if is_core { 0.0 } else { 94.0 };
                        let click_r = Rect::from_min_max(row_r.min, egui::pos2(row_r.right() - controls_w, row_r.bottom()));
                        let resp = ui.interact(click_r, ui.id().with(("active", idx, ns)), Sense::click());
                        paint_skin_row(ui, row_r, selected, resp.hovered(), row_i.is_multiple_of(2));
                        row_i += 1;

                        let order_r = Rect::from_min_size(row_r.min + Vec2::new(6.0, 0.0), Vec2::new(30.0, row_r.height()));
                        skin::caption(
                            ui,
                            order_r,
                            Align2::LEFT_CENTER,
                            &format!("#{}", idx + 1),
                            14.0,
                            Color32::from_rgb(255, 204, 58),
                        );

                        let icon_path = if has_err {
                            ICON_ERR
                        } else if has_warn {
                            ICON_WARN
                        } else {
                            ICON_OK
                        };
                        let icon_r = Rect::from_min_size(egui::pos2(order_r.right(), row_r.top() + 8.0), Vec2::splat(20.0));
                        if let Some(ic) = tex.get_or_load_icon(ctx, assets, icon_path) {
                            skin::icon(ui, &ic, icon_r, Color32::WHITE);
                        }

                        let text_col = if has_err {
                            Color32::from_rgb(255, 134, 122)
                        } else if has_warn {
                            Color32::from_rgb(255, 222, 114)
                        } else if is_core {
                            Color32::from_rgb(190, 224, 255)
                        } else {
                            Color32::WHITE
                        };
                        let text_r = Rect::from_min_max(
                            egui::pos2(icon_r.right() + 6.0, row_r.top()),
                            egui::pos2(if is_core { row_r.right() - 58.0 } else { click_r.right() - 4.0 }, row_r.bottom()),
                        );
                        skin::caption(ui, text_r, Align2::LEFT_CENTER, name, 14.5, text_col);

                        if is_core {
                            let badge_r = Rect::from_min_size(egui::pos2(row_r.right() - 54.0, row_r.top()), Vec2::new(50.0, row_r.height()));
                            skin::caption(ui, badge_r, Align2::CENTER_CENTER, "核心", 13.0, Color32::from_rgb(172, 212, 248));
                        } else {
                            let bx = row_r.right() - 90.0;
                            let by = row_r.top() + 4.0;
                            skin::region(ui, Rect::from_min_size(egui::pos2(bx, by), Vec2::splat(28.0)), |ui| {
                                if skin_icon_button(ui, tex, assets, ICON_UP, Vec2::splat(28.0), SkinButtonStyle::Metal, idx > sh_assets::mod_manager::CORE_ORDER.len(), "上移（更早加载）").clicked() {
                                    move_op = Some((idx, -1));
                                }
                            });
                            skin::region(ui, Rect::from_min_size(egui::pos2(bx + 30.0, by), Vec2::splat(28.0)), |ui| {
                                if skin_icon_button(ui, tex, assets, ICON_DOWN, Vec2::splat(28.0), SkinButtonStyle::Metal, idx + 1 < len, "下移（更晚加载，优先级更高）").clicked() {
                                    move_op = Some((idx, 1));
                                }
                            });
                            skin::region(ui, Rect::from_min_size(egui::pos2(bx + 60.0, by), Vec2::splat(28.0)), |ui| {
                                if skin_icon_button(ui, tex, assets, ICON_LEFT, Vec2::splat(28.0), SkinButtonStyle::Red, true, "禁用此模组").clicked() {
                                    to_disable = Some(ns.clone());
                                }
                            });
                        }

                        if resp.clicked() {
                            ui_state.mod_selected_ns = Some(ns.clone());
                            actions.small_click = true;
                        }
                    }
                });
            });
            if let Some((idx, delta)) = move_op {
                let target = (idx as isize + delta) as usize;
                if target >= sh_assets::mod_manager::CORE_ORDER.len() && target < draft.active_order.len() {
                    draft.active_order.swap(idx, target);
                    actions.small_click = true;
                }
            }
            if let Some(ns) = to_disable {
                draft.active_order.retain(|x| x != &ns);
                draft.trusted_native.retain(|x| x != &ns);
                if !draft.disabled.contains(&ns) {
                    draft.disabled.push(ns);
                }
                actions.small_click = true;
            }

            // 右栏：石炉原版页签（羊皮纸详情 / 依赖诊断 / 原生 DLL）
            skin::region(ui, r_detail.shrink(8.0), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let tw = ((ui.available_width() - 6.0) / 3.0).clamp(80.0, 148.0);
                    let diag_lbl = format!("诊断 ({})", issues.len());
                    for (tab, lbl) in [(0u8, "模组详情"), (1, diag_lbl.as_str()), (2, "规则与补丁")] {
                        if skin_tab(ui, tex, assets, lbl, Vec2::new(tw, 34.0), ui_state.mod_detail_tab == tab).clicked() {
                            ui_state.mod_detail_tab = tab;
                            actions.small_click = true;
                        }
                    }
                });
                ui.add_space(4.0);
                let tab_body = ui.available_rect_before_wrap();
                ui.allocate_rect(tab_body, Sense::hover());

                match ui_state.mod_detail_tab {
                    0 => {
                        // 原版石炉模组页的羊皮纸卷轴详情卡
                        if let Some(tile) = tex.get_or_load_repeat_icon(ctx, assets, ICON_PARCHMENT) {
                            let rep = tab_body.size() / tile.size_vec2();
                            ui.painter().image(tile.id(), tab_body, Rect::from_min_size(Pos2::ZERO, rep), Color32::WHITE);
                        } else {
                            ui.painter().rect_filled(tab_body, 0.0, Color32::from_rgb(228, 210, 170));
                        }
                        ui.painter().rect_stroke(
                            tab_body,
                            0.0,
                            egui::Stroke::new(2.0_f32, Color32::from_rgb(104, 78, 46)),
                            egui::StrokeKind::Inside,
                        );
                        let ink = Color32::from_rgb(46, 32, 18);
                        let ink_sub = Color32::from_rgb(92, 68, 42);
                        skin::region(ui, tab_body.shrink(12.0), |ui| {
                            egui::ScrollArea::vertical().id_salt("mod_detail_parchment").show(ui, |ui| {
                                if let Some(sel) = ui_state.mod_selected_ns.as_deref().and_then(find_mod) {
                                    ui.label(RichText::new(&sel.display_name).font(control_font(20.0)).color(Color32::from_rgb(110, 44, 18)));
                                    let fmt = match (sel.is_core, sel.is_smod) {
                                        (true, true) => "本体资源包 · 只读",
                                        (true, false) => "项目核心",
                                        (false, true) => ".smod 归档",
                                        (false, false) => "本地文件夹",
                                    };
                                    ui.label(RichText::new(format!("命名空间: {}  ·  版本: v{}  ·  类型: {fmt}", sel.namespace, sel.version)).size(13.0).color(ink_sub));
                                    ui.label(RichText::new(format!("作者: {}", sel.author)).size(13.0).color(ink_sub));
                                    ui.label(RichText::new(format!("来源　{}", sel.source_path.display())).size(11.5).color(ink_sub));
                                    if sel.is_smod && let Some(count) = assets.vfs.mounted_packs().iter()
                                        .find(|pack| pack.source_path == sel.source_path)
                                        .and_then(|pack| pack.archive_len())
                                    {
                                        ui.label(RichText::new(format!("已挂载 · {count} 个文件按需读取")).size(12.5).color(ink));
                                    }
                                    ui.add_space(6.0);
                                    ui.label(RichText::new(&sel.description).size(13.5).color(ink));
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new(format!(
                                            "内容统计：别名 {} · mixintos {} · overrides {} · 原生 DLL {}",
                                            sel.alias_count, sel.mixinto_count, sel.override_count, usize::from(sel.native.is_some())
                                        ))
                                        .size(12.5)
                                        .strong()
                                        .color(ink),
                                    );
                                    if let Some(spec) = &sel.native {
                                        ui.label(RichText::new(format!("加载库  {}", spec.library)).strong().color(ink));
                                    }
                                    if sel.source_patches {
                                        let status = match sh_assets::native::source::BUILD {
                                            Some(stamp) if assets.mod_config.active_order.contains(&sel.namespace) => format!("已编入定制版  {stamp}"),
                                            _ => "源码补丁需保存顺序后用 ModSDK 里的 sh_patch 编译".to_owned(),
                                        };
                                        ui.label(RichText::new(status).strong().color(ink));
                                    }
                                    if !sel.is_core && (sel.native.is_some() || sel.source_patches) {
                                            ui.label(RichText::new("原生代码与游戏权限相同。只启用可信作者的模组，替换 DLL 后需重启游戏。").color(ink));
                                        let mut trusted = draft.trusted_native.contains(&sel.namespace);
                                        if ui.checkbox(&mut trusted, RichText::new("信任此模组的原生代码").color(ink)).changed() {
                                            draft.trusted_native.retain(|s| s != &sel.namespace);
                                            if trusted { draft.trusted_native.push(sel.namespace.clone()); }
                                        }
                                    }
                                    if !sel.dependencies.is_empty() {
                                        ui.add_space(6.0);
                                        ui.label(RichText::new("前置依赖：").strong().color(ink));
                                        for dep in &sel.dependencies {
                                            let ok = draft.active_order.iter().any(|x| x == dep);
                                            ui.horizontal(|ui| {
                                                let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                                if let Some(ic) = tex.get_or_load_icon(ctx, assets, if ok { ICON_OK } else { ICON_ERR }) {
                                                    skin::icon(ui, &ic, ir, Color32::WHITE);
                                                }
                                                ui.label(
                                                    RichText::new(if ok { format!("{dep}（已启用）") } else { format!("{dep}（缺失或未启用）") })
                                                        .size(13.0)
                                                        .color(if ok { Color32::from_rgb(36, 108, 42) } else { Color32::from_rgb(168, 28, 24) }),
                                                );
                                            });
                                        }
                                    }
                                    if !sel.incompatible_with.is_empty() {
                                        ui.add_space(4.0);
                                        ui.label(RichText::new("声明互斥：").strong().color(Color32::from_rgb(154, 42, 22)));
                                        for inc in &sel.incompatible_with {
                                            ui.label(RichText::new(format!("  • {inc}")).color(Color32::from_rgb(154, 42, 22)));
                                        }
                                    }
                                    if let Some(err) = &sel.parse_error {
                                        ui.add_space(6.0);
                                        ui.label(RichText::new(format!("解析失败：{err}")).strong().color(Color32::from_rgb(174, 24, 20)));
                                    }
                                } else {
                                    ui.label(RichText::new("点击左侧任意模组查看详细信息、依赖与覆盖说明。").color(ink_sub));
                                }
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new(format!(
                                        "当前已挂载世界资产：建筑模板 {} · 作物 {} · 资源 {} · 目录物品 {}",
                                        assets.building_templates.len(),
                                        assets.crops.len(),
                                        assets.resources.len(),
                                        assets.catalog.entries.len(),
                                    ))
                                    .size(12.0)
                                    .color(ink_sub),
                                );
                            });
                        });
                    }
                    1 => {
                        skin::region(ui, tab_body.shrink(4.0), |ui| {
                            egui::ScrollArea::vertical().id_salt("mod_diag_scroll").show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                if issues.is_empty() {
                                    ui.horizontal(|ui| {
                                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                                        if let Some(ic) = tex.get_or_load_icon(ctx, assets, ICON_OK) {
                                            skin::icon(ui, &ic, ir, Color32::WHITE);
                                        }
                                        ui.label(
                                            RichText::new("依赖、加载顺序与覆盖检查全部通过，未发现冲突！")
                                                .strong()
                                                .color(Color32::from_rgb(158, 236, 168)),
                                        );
                                    });
                                } else {
                                    for (i, iss) in issues.iter().enumerate() {
                                        let is_err = iss.severity == ModIssueSeverity::Error;
                                        let bg = if is_err {
                                            Color32::from_rgb(76, 36, 34)
                                        } else if i.is_multiple_of(2) {
                                            Color32::from_rgb(66, 56, 34)
                                        } else {
                                            Color32::from_rgb(56, 48, 30)
                                        };
                                        egui::Frame::NONE
                                            .fill(bg)
                                            .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(28, 22, 16)))
                                            .inner_margin(egui::Margin::same(6))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                                                    if let Some(ic) = tex.get_or_load_icon(ctx, assets, if is_err { ICON_ERR } else { ICON_WARN }) {
                                                        skin::icon(ui, &ic, ir, Color32::WHITE);
                                                    }
                                                    ui.colored_label(
                                                        if is_err { Color32::from_rgb(255, 142, 134) } else { Color32::from_rgb(255, 224, 118) },
                                                        &iss.message,
                                                    );
                                                });
                                            });
                                    }
                                }
                            });
                        });
                    }
                    _ => {
                        skin::region(ui, tab_body.shrink(4.0), |ui| {
                            egui::ScrollArea::vertical().id_salt("mod_native_scroll").show(ui, |ui| {
                                skin_section_bar(
                                    ui,
                                    tex,
                                    assets,
                                    &format!("Rust 规则 {} 条 · DLL {:.1} µs · 回调 {} 次",
                                        assets.resources.event_rules.values().map(Vec::len).sum::<usize>(),
                                        scripts.last_dispatch_us, scripts.total_calls),
                                );
                                ui.add_space(6.0);
                                for summary in assets.mod_summaries() {
                                    if let Some(path) = &summary.event_rules {
                                        ui.label(RichText::new(format!("事件规则  {path}")).color(Color32::LIGHT_GRAY));
                                    }
                                }
                                let mod_actions = scripts.native.hooks(sh_assets::native::Point::Action);
                                if !mod_actions.is_empty() {
                                    ui.label(RichText::new("模组自定义指令：").strong().color(Color32::from_rgb(255, 204, 58)));
                                    ui.horizontal_wrapped(|ui| {
                                        for hook in mod_actions {
                                            let act = &hook.def;
                                            if skin_button_variant(
                                                ui,
                                                tex,
                                                assets,
                                                &act.label,
                                                Vec2::new(168.0, 34.0),
                                                SkinButtonStyle::Blue,
                                            )
                                            .on_hover_text(format!("[{}] {}", hook.namespace, act.description))
                                            .clicked()
                                            {
                                                actions.trigger_mod_action = Some(act.id.clone());
                                                actions.clicked_ui = true;
                                            }
                                        }
                                    });
                                    ui.add_space(6.0);
                                }
                                ui.heading("原生补丁执行顺序");
                                for (ns, file, hash) in &scripts.native.packages {
                                    ui.label(format!("[{ns}] {file} · {hash:016x}"));
                                }
                                for (i, hook) in scripts.native.bindings().enumerate() {
                                    let d = &hook.def;
                                    ui.label(format!("{}  {:?} · {:?} · 优先级 {}", i + 1, d.target, d.phase, d.priority));
                                    ui.label(format!("{} → {}", d.id, d.method));
                                    if !d.subject.is_empty() { ui.weak(format!("限定  {}", d.subject)); }
                                    ui.separator();
                                }
                                ui.add_space(10.0);
                                if skin_button_variant(
                                    ui,
                                    tex,
                                    assets,
                                    "查看日志 [F11]",
                                    Vec2::new(220.0, 36.0),
                                    SkinButtonStyle::Gold,
                                )
                                .clicked()
                                {
                                    ui_state.show_dev_log = true;
                                    actions.small_click = true;
                                }
                            });
                        });
                    }
                }
            });

            // 底部石炉原版九宫格按钮条
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if skin_button_variant(ui, tex, assets, "自动排序", Vec2::new(112.0, 38.0), SkinButtonStyle::Warn)
                    .on_hover_text("按核心优先与 dependencies / load_after / load_before 执行拓扑自动排序")
                    .clicked()
                {
                    let (sorted, warns) = auto_sort_active_order(discovered, &draft.active_order);
                    draft.active_order = sorted;
                    for w in warns {
                        log::warn!("{w}");
                    }
                    actions.small_click = true;
                }
                if skin_button_variant(ui, tex, assets, "重新扫描", Vec2::new(104.0, 38.0), SkinButtonStyle::Metal)
                    .on_hover_text("只刷新磁盘清单。新发现的模组会列在左侧，保存前不执行原生代码。").clicked() {
                    actions.rescan_mods = true;
                    actions.small_click = true;
                }
                if skin_button_variant(ui, tex, assets, "打开 mods/", Vec2::new(118.0, 38.0), SkinButtonStyle::Metal).clicked() {
                    actions.open_mods_folder = true;
                    actions.small_click = true;
                }
                if skin_button_variant(ui, tex, assets, "生成枪手示例", Vec2::new(136.0, 38.0), SkinButtonStyle::Blue)
                    .on_hover_text("将枪手职业、专属装备、铁匠配方、射击特效和战术面板复制到 mods/gunner/")
                    .clicked()
                {
                    actions.create_sample_mod = true;
                    actions.clicked_ui = true;
                }
                if skin_button_variant(ui, tex, assets, "仅保留核心", Vec2::new(114.0, 38.0), SkinButtonStyle::Metal).clicked() {
                    let rest: Vec<String> = draft.active_order.drain(sh_assets::mod_manager::CORE_ORDER.len()..).collect();
                    for ns in rest {
                        if !draft.disabled.contains(&ns) {
                            draft.disabled.push(ns);
                        }
                    }
                    actions.small_click = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let apply_lbl = if dirty { "保存并热重载应用 *" } else { "保存并热重载" };
                    let style = if dirty { SkinButtonStyle::Green } else { SkinButtonStyle::Gold };
                    if skin_button_variant(ui, tex, assets, apply_lbl, Vec2::new(186.0, 38.0), style).clicked() {
                        let (sorted, issues) = auto_sort_active_order(discovered, &draft.active_order);
                        if !issues.is_empty() {
                            ui_state.mod_reload_error = Some(issues.join("，"));
                        } else if let Some(ns) = sorted.iter().find(|ns| find_mod(ns).is_some_and(|m| !m.is_core && m.native.is_some())
                            && !draft.trusted_native.contains(ns)) {
                            ui_state.mod_selected_ns = Some(ns.clone());
                            ui_state.mod_detail_tab = 0;
                            ui_state.mod_reload_error = Some(format!("请在 {ns} 的详情中确认信任原生 DLL。"));
                        } else {
                            draft.active_order = sorted;
                            actions.reload_mods = Some(draft.clone());
                        }
                        actions.clicked_ui = true;
                    }
                });
            });
        },
    );

    if !open {
        ui_state.show_mods_panel = false;
        ui_state.mod_draft_config = None;
        ui_state.mod_reload_error = None;
        actions.closed_menu = true;
    }
}

mod widgets;
pub(crate) mod map;

//窗口位置和开关留在客户端，世界操作通过玩家指令提交给房主或独立服务端。
pub fn draw_native_panel(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, runtime: &ModRuntime,
    world: &sh_sim::GameWorld, owner: u8, selected: Option<SelectedTarget>, state: &mut UiState, actions: &mut UiActions) {
    use sh_assets::native::Point;
    let hooks = runtime.native.hooks(Point::Action);
    let windows = runtime.native.hooks(Point::Ui);
    if windows.is_empty() && hooks.is_empty() { return; }
    let visible = |h: &sh_assets::native::Hook| !h.def.panel.is_empty() && (owner == 0 || h.def.remote);
    let mut changes = Vec::new();
    if hooks.iter().any(visible) || windows.iter().any(|h| matches!(h.def.panel.as_str(), "window" | "panel")) {
        egui::Area::new("sh_native_launcher".into()).anchor(Align2::RIGHT_BOTTOM, [-16.0, -136.0])
            .movable(false).show(ctx, |ui| {
                if ui.selectable_label(state.mod_panel_open, "模组面板").clicked() {
                    state.mod_panel_open = !state.mod_panel_open;
                    actions.small_click = true;
                }
            });
    }
    if state.mod_panel_open {
        egui::Window::new("模组面板").id("sh_native_panel".into()).open(&mut state.mod_panel_open)
            .default_size([380.0, 320.0]).vscroll(true).show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for h in windows.iter().filter(|h| h.def.panel == "window") {
                        let active = state.mod_windows.contains(&h.def.id);
                        if ui.push_id(&h.def.id, |ui| ui.selectable_label(active, &h.def.label)).inner.clicked() {
                            changes.push((h.def.id.clone(), !active));
                        }
                    }
                });
                for h in windows.iter().filter(|h| h.def.panel == "panel") {
                    egui::CollapsingHeader::new(&h.def.label).id_salt(&h.def.id).default_open(true).show(ui, |ui| {
                        widgets::render(ui, tex, assets, world, owner, 0, "", h, actions, &mut changes);
                    });
                }
                for (i, h) in hooks.iter().enumerate() {
                    let panel = &h.def.panel;
                    if !visible(h) || hooks[..i].iter().any(|p| visible(p) && p.namespace == h.namespace && p.def.panel == *panel) { continue; }
                    egui::CollapsingHeader::new(panel).id_salt((&h.namespace, panel)).default_open(true).show(ui, |ui| {
                        ui.weak(&h.namespace);
                        for row in hooks.iter().filter(|r| visible(r) && r.namespace == h.namespace && r.def.panel == *panel) {
                            let d = &row.def;
                            ui.push_id(&d.id, |ui| {
                                if let Some(text) = world.mod_state.text.get(&d.id) { ui.label(text); }
                                ui.horizontal_wrapped(|ui| {
                                    if ui.button(&d.label).clicked() {
                                        actions.player_commands.push(sh_sim::PlayerCommand::ModAction {
                                            id: d.id.clone(), text: d.subject.clone(), value: 0,
                                        });
                                        actions.clicked_ui = true;
                                    }
                                    if let Some(n) = world.mod_counters.get(&d.id) { ui.monospace(n.to_string()); }
                                });
                                if !d.description.is_empty() { ui.weak(&d.description); }
                            });
                        }
                    });
                }
            });
    }
    //只有注册了实体面板时才查询选中对象，同一帧的多个窗口共享结果。
    let furniture = std::cell::LazyCell::new(|| {
        let SelectedTarget::Furniture(id) = selected? else { return None };
        world.furniture.iter().find(|f| f.id == id && f.built && f.owner == owner)
    });
    let object = std::cell::LazyCell::new(|| match selected? {
        SelectedTarget::DroppedItem(id) => {
            let d = world.dropped_items.iter().find(|d| d.id == id)?;
            (world.drop_owner(d) == owner).then(|| (d.component_id.map_or(id, |n| n.get()), world.resources.get(d.kind).uri.as_str()))
        }
        SelectedTarget::Furniture(_) => {
            let f = (*furniture)?;
            Some((f.component_id?.get(), f.uri.as_str()))
        }
        _ => None,
    });
    let mut hud_y = 120.0;
    for h in windows {
        let d = &h.def;
        let (actor, subject) = match d.panel.as_str() {
            "window" if state.mod_windows.contains(&d.id) => (0, ""),
            "workshop" if state.show_workshop_panel => (0, state.workshop_job.alias(&world.resources)),
            "citizen" => {
                let Some(c) = state.character_sheet_citizen_id.and_then(|id| world.citizens.iter().find(|c| c.id == id)) else { continue };
                (c.id, c.job.alias(&world.resources))
            }
            "hostile" => {
                let Some(SelectedTarget::Hostile(id)) = selected else { continue };
                if !world.hostiles.iter().any(|m| m.id == id && world.mod_enemy_visible(owner, m)) { continue; }
                (id, "")
            }
            "building" => {
                let Some(SelectedTarget::Building(id)) = selected else { continue };
                if !world.buildings.iter().any(|b| b.id == id && b.owner == owner) { continue; }
                (id, "")
            }
            "furniture" => {
                let Some(f) = *furniture else { continue };
                (f.id, f.uri.as_str())
            }
            "object" => {
                let Some(target) = *object else { continue };
                target
            }
            "hud" => {
                let area = egui::Area::new(egui::Id::new(("mod_hud", &d.id)))
                    .default_pos(egui::pos2(16.0, hud_y)).movable(true).show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.set_max_width(ctx.screen_rect().width().min(360.0));
                            widgets::render(ui, tex, assets, world, owner, 0, "", h, actions, &mut changes);
                        });
                    });
                hud_y += area.response.rect.height() + 5.0;
                continue;
            }
            _ => continue,
        };
        if !d.subject.is_empty() && d.subject != subject { continue; }
        let mut open = true;
        let mut window = egui::Window::new(&d.label).id(egui::Id::new(("mod_window", &d.id)))
            .vscroll(true).default_width(360.0).max_size(ctx.screen_rect().size() * 0.9);
        if d.panel == "window" { window = window.open(&mut open); }
        window.show(ctx, |ui| {
            widgets::render(ui, tex, assets, world, owner, actor, subject, h, actions, &mut changes);
        });
        if !open { changes.push((d.id.clone(), false)); }
    }
    for (id, open) in changes {
        if open { state.mod_windows.insert(id); } else { state.mod_windows.remove(&id); }
    }
}
