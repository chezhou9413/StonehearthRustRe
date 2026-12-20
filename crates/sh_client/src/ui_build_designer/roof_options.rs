use sh_assets::i18n as lang;
use egui::{Color32, Context, Id, Rect, Sense, Ui, Vec2, vec2};
use sh_assets::AssetDatabase;

use super::{BD3, BuildKey, Layout, PAPER_BORDER, UiActions, UiState, UiTextures, line, paper_btn, skin};
use crate::{audio::SfxKind, build_editor::RoofStyle};

//纸面勾选框为二十五像素，文字和图标共用同一个点击范围。
fn option(layout: &Layout, key: BuildKey, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect,
          label: &str, value: &mut bool, enabled: bool) -> bool {
    let mut response = ui.interact(rect, ui.id().with(label), if enabled { Sense::click() } else { Sense::hover() });
    if enabled {
        response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    let hovered = response.hovered();
    let changed = enabled && layout.triggered(response, key);
    if changed { *value = !*value; }
    let path = if *value { "stonehearth/ui/root/css/images/input/paper/checkbox_checked.png" }
        else { "stonehearth/ui/root/css/images/input/paper/checkbox.png" };
    if enabled && hovered {
        ui.painter().rect_filled(rect, 2.0, Color32::from_white_alpha(45));
    }
    let ink = if enabled { PAPER_BORDER } else { PAPER_BORDER.gamma_multiply(0.55) };
    //禁用时同步降低勾选框图标不透明度，避免与可用项混淆。
    if let Some(handle) = tex.get_or_load_icon(ui.ctx(), assets, path) {
        let tint = Color32::from_white_alpha(if enabled { 255 } else { 115 });
        skin::icon(ui, &handle, Rect::from_min_size(rect.min, Vec2::splat(25.0)), tint);
    }
    line(ui, Rect::from_min_max(rect.min + vec2(29.0, 0.0), rect.max), label, 16.0, ink);
    changed
}

//先显示山墙和四向坡面，额外的数值控制展开后在下方独占两行。
pub(super) fn draw(layout: &Layout, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
                   state: &mut UiState, editing: bool, actions: &mut UiActions) -> f32 {
    let draft = &mut state.active_draft;
    let (mut cfg, tile, limit) = if editing {
        let (cfg, tile, limit) = draft.selected_roof().unwrap();
        (cfg.clone(), tile, limit.min(17))
    } else {
        (draft.roof_cfg.clone(), state.custom_build.roof_brush.as_str(), 17)
    };
    let flat = assets.brushes.is_flat_roof(tile);
    let before = cfg.clone();
    let key = Id::new("building3_roof_more");
    let extra = ctx.data(|d| d.get_temp::<bool>(key).unwrap_or(false));
    let mut cue = SfxKind::BuildButton;
    let bounds = layout.context(if extra { 148.0 } else { 81.0 });
    layout.area(ctx, "building3_roof", bounds, 4.0, |ui| {
        let origin = ui.max_rect().min;
        let rect = |x, y, w, h| Rect::from_min_size(origin + vec2(x, y), vec2(w, h));
        skin::picture(ui, tex, assets, &format!("{BD3}/roof_tool_context/images/tool-context-linework.png"),
            rect(0.0, 0.0, 430.0, 73.0));
        if option(layout, BuildKey::DropWalls, ui, tex, assets, rect(8.0, 7.0, 122.0, 25.0), lang::tr("ui.build_designer.create_gable"), &mut cfg.drop_walls,
            !flat && cfg.max_height > 0) {
            cue = SfxKind::BuildCheckbox;
        }
        let hint = if flat { lang::tr("ui.build_designer.flattop_brush") } else if editing { lang::tr("ui.build_designer.selected_roof") } else { lang::tr("ui.build_designer.draw_roof") };
        line(ui, rect(224.0, 7.0, 90.0, 25.0), hint, 14.0, PAPER_BORDER);
        skin::region(ui, rect(325.0, 5.0, 98.0, 29.0), |ui| {
            if paper_btn(ui, if extra { lang::tr("ui.build_designer.collapse_parameters") } else { lang::tr("ui.build_designer.more_arguments") }, extra, vec2(96.0, 27.0)).clicked() {
                ctx.data_mut(|d| d.insert_temp(key, !extra));
                actions.sfx.push(SfxKind::BuildButton);
            }
        });
        line(ui, rect(14.0, 42.0, 50.0, 25.0), lang::tr("ui.build_designer.slope"), 16.0, PAPER_BORDER);
        let mut changed = false;
        for (i, (label, value)) in [(lang::tr("ui.build_designer.front"), &mut cfg.slope_front), (lang::tr("ui.build_designer.back_3"), &mut cfg.slope_back),
            (lang::tr("ui.build_designer.left"), &mut cfg.slope_left), (lang::tr("ui.build_designer.right"), &mut cfg.slope_right)].into_iter().enumerate() {
            changed |= option(layout, BuildKey::Slope(i), ui, tex, assets,
                rect(70.0 + i as f32 * 89.0, 42.0, 74.0, 25.0), label, value, !flat);
        }
        if changed {
            let x = cfg.slope_left && cfg.slope_right && !cfg.slope_front && !cfg.slope_back;
            let z = cfg.slope_front && cfg.slope_back && !cfg.slope_left && !cfg.slope_right;
            cfg.style = if x || z { RoofStyle::Gable } else { RoofStyle::Peaked };
            if cfg.max_height == 0 { cfg.max_height = 4.min(limit); cfg.drop_walls = true; }
            cue = SfxKind::BuildCheckbox;
        }
        if !extra { return; }
        //展开区标签与按钮统一用 14 号字体，贴合两行 27-28 像素高度。
        ui.style_mut().text_styles.insert(egui::TextStyle::Body, crate::ui_game_skin::blueprint_font(14.0));
        skin::region(ui, rect(8.0, 79.0, 416.0, 28.0), |ui| {
            ui.horizontal(|ui| {
                for style in RoofStyle::ALL {
                    let active = if flat { style == RoofStyle::Flat } else { cfg.style == style };
                    if ui.add_enabled_ui(!flat, |ui| paper_btn(ui, style.label(), active, vec2(54.0, 23.0)))
                        .inner.clicked() {
                        cfg.apply_style(style);
                        //切换样式恢复坡高时同样受当前屋顶限高约束。
                        cfg.max_height = cfg.max_height.min(limit);
                    }
                }
                ui.separator();
                ui.colored_label(PAPER_BORDER, lang::tr("ui.build_designer.stench"));
                for over in 0..=2 {
                    if paper_btn(ui, &over.to_string(), cfg.overhang == [over; 4], Vec2::splat(22.0)).clicked() {
                        cfg.overhang = [over; 4];
                    }
                }
            });
        });
        skin::region(ui, rect(8.0, 111.0, 416.0, 27.0), |ui| {
            ui.horizontal(|ui| {
                let active = !flat && (cfg.slope_front || cfg.slope_back || cfg.slope_left || cfg.slope_right);
                if adjust(ui, lang::tr("ui.build_designer.high_limit"), &mut cfg.max_height, 0, limit, active)
                    | adjust(ui, lang::tr("ui.build_designer.rise"), &mut cfg.y_offset, 0, 10, active && cfg.drop_walls)
                    | adjust(ui, lang::tr("ui.build_designer.slope_long"), &mut cfg.slope, 1, 3, active)
                {
                    cue = SfxKind::BuildDrag;
                }
            });
        });
    });
    if cfg == before { return bounds.bottom(); }
    cfg.normalize();
    if cfg != before {
        if editing { actions.change_roof = Some(cfg); } else { draft.roof_cfg = cfg; }
        actions.sfx.push(cue);
    }
    bounds.bottom()
}

//一次点击只变化一格，避免连续拖动造成大量撤销步骤。
fn adjust(ui: &mut Ui, label: &str, value: &mut i32, min: i32, max: i32, enabled: bool) -> bool {
    let previous = *value;
    let label_col = if enabled { PAPER_BORDER } else { PAPER_BORDER.gamma_multiply(0.55) };
    let value_col = if enabled { Color32::WHITE } else { Color32::WHITE.gamma_multiply(0.55) };
    ui.colored_label(label_col, label);
    for (symbol, change) in [("−", -1), ("+", 1)] {
        if change > 0 { ui.colored_label(value_col, format!("{:2}", if enabled { *value } else { 0 })); }
        let allow = enabled && if change < 0 { *value > min } else { *value < max };
        if ui.add_enabled_ui(allow, |ui| paper_btn(ui, symbol, false, Vec2::splat(21.0))).inner.clicked() {
            *value = (*value + change).clamp(min, max);
        }
    }
    *value != previous
}
