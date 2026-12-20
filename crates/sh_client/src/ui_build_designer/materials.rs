use sh_assets::i18n as lang;
use super::*;
use egui::{Ui, vec2};
use MaterialStructureTab as Tab;
use crate::ui_build_templates::MaterialStock;

mod grid;
mod palette;
mod resource_bar;

const HEADER: f32 = 52.0;
const GAP: f32 = 2.0;
const INSET: f32 = 10.0;
const COLUMNS: usize = 8;
const SWATCH: f32 = 36.0;
const STEP: f32 = SWATCH + 4.0;
const MAX_ROWS: usize = 5;
const SELECT: &str = "stonehearth/ui/root/css/images/input/paper/select.png";
const COLOR_BORDER: &str = "stonehearth/ui/game/modes/build_mode/building_designer_2/images/brushes/color_border.png";

//绘图工具只展示能直接作用于当前构件的页签，吸管沿用之前的工具。
pub(super) fn tabs(state: &UiState, tool: ToolMode) -> &'static [Tab] {
    match tool {
        ToolMode::Select => state.active_draft.selected_material_tabs(),
        ToolMode::BuildCustomRoom if state.custom_build.with_roof => &[Tab::Wall, Tab::Column, Tab::Floor, Tab::Roof],
        ToolMode::BuildCustomRoom => &[Tab::Wall, Tab::Column, Tab::Floor],
        ToolMode::BuildCustomWall => &[Tab::Wall, Tab::Column],
        ToolMode::BuildSplitWall => &[Tab::Column],
        ToolMode::BuildRoof => &[Tab::Roof, Tab::Wall, Tab::Column],
        ToolMode::BuildCustomFloor | ToolMode::BuildRoad => &[Tab::Floor],
        ToolMode::BuildStairs => &[Tab::Stairs],
        ToolMode::BuildBlocks | ToolMode::BuildPaint => &[Tab::Voxel],
        _ => &Tab::ALL,
    }
}

//读取选中房间、墙或屋顶各自的画刷，未选中结构时沿用本次设计的选择。
fn select_tab(state: &mut UiState, tool: ToolMode, tab: Tab, assets: &AssetDatabase) {
    state.custom_build.mixed_brush = false;
    if tool == ToolMode::Select {
        if let Some(uri) = state.active_draft.selected_brush(tab) {
            state.custom_build.set_brush_for_tab(tab, uri.to_owned());
        } else {
            state.custom_build.mixed_brush = state.active_draft.material_target_count() > 0;
        }
    }
    state.custom_build.select_material_tab(assets, tab);
}

//左侧只列出该构件有画刷的原料。吸管取到的单色保留在所属原料内。
fn resources(assets: &AssetDatabase, tab: Tab, sampled: Option<BuildMaterial>)
    -> impl Iterator<Item = BuildMaterial> + '_ {
    [BuildMaterial::Wood, BuildMaterial::ClayBrick, BuildMaterial::Stone, BuildMaterial::Clay]
        .into_iter().chain(assets.brushes.materials().skip(BuildMaterial::CORE.len()))
        .filter(move |mat| sampled == Some(*mat) || !assets.brushes.palette(tab.kind(), *mat).is_empty())
}

//同一原料下，吸管附带原料后缀的色号也与色板中对应的纯色匹配。
fn palette_match(brushes: &[BrushDef], active: &str) -> Option<usize> {
    brushes.iter().position(|b| b.uri.eq_ignore_ascii_case(active)).or_else(|| {
        let rgb = sh_assets::building_template::parse_hex_srgb(active)?;
        brushes.iter().position(|b| b.color_srgb == Some(rgb))
    })
}

//只有当前原料下的额外纯色需要在首格补画。
fn sample_color(assets: &AssetDatabase, active: &str, tab: Tab, current: BuildMaterial, mixed: bool) -> Option<[u8; 3]> {
    if mixed || tab == Tab::Roof { return None; }
    let rgb = sh_assets::building_template::parse_hex_srgb(active)?;
    palette_match(assets.brushes.palette(tab.kind(), current), active).is_none().then_some(rgb)
}

//生成吸管取色在色板与提示中的显示名。
fn sampled_name(active: &str) -> String {
    lang::trf("ui.build_designer.colours_drawn", &[format_args!("{}", active.split('@').next().unwrap())])
}

//按当前画刷所属原料解析实际画刷名称，混色时不展示旧画刷。
fn active_brush_name(assets: &AssetDatabase, tab: Tab, current: BuildMaterial,
                     active: &str, sampled: bool, mixed: bool) -> Option<String> {
    if mixed || active.is_empty() { return None; }
    if sampled { return Some(sampled_name(active)); }
    let brushes = assets.brushes.palette(tab.kind(), current);
    palette_match(brushes, active).map(|idx| brushes[idx].display_name.clone())
}

//计算当前画刷在所属建材色板中的位置，混色、缺失或无可选项时返回空。
fn active_swatch_index(assets: &AssetDatabase, tab: Tab, current: BuildMaterial,
                       active: &str, sampled: Option<BuildMaterial>, mixed: bool) -> Option<usize> {
    if mixed || active.is_empty() || !resources(assets, tab, sampled).any(|mat| mat == current) {
        return None;
    }
    if sampled == Some(current) { return Some(0); }
    palette_match(assets.brushes.palette(tab.kind(), current), active)
}

//同一工具的各个部位共用面板高度，切换原料时让页签和吸管留在原位。
pub(super) fn panel(layout: &Layout, state: &mut UiState, tool: &mut ToolMode, assets: &AssetDatabase) -> Option<Rect> {
    if !state.custom_build.drawers.contains(&BuildDrawer::Materials) { return None; }
    let previous = if *tool == ToolMode::BuildEyedropper { state.custom_build.before_eyedropper } else { *tool };
    let available = tabs(state, previous);
    if available == Tab::ALL || available.is_empty() {
        *tool = previous;
        state.custom_build.close_drawer(BuildDrawer::Materials);
        return None;
    }
    if !available.contains(&state.custom_build.material_tab) {
        *tool = previous;
        let tab = state.custom_build.preferred_tab(available);
        select_tab(state, previous, tab, assets);
    }
    let mixed = previous == ToolMode::Select
        && state.active_draft.material_target_count() > 0
        && state.custom_build.mixed_brush;
    let build = &mut state.custom_build;
    let mut rows = 1;
    for &tab in available {
        let current = build.brush_material(assets, tab);
        let sampled = sample_color(assets, build.brush_for_tab(tab), tab, current,
            mixed && tab == build.material_tab).map(|_| current);
        if tab == build.material_tab && sampled != Some(build.material_filter)
            && assets.brushes.palette(tab.kind(), build.material_filter).is_empty()
            && let Some(first) = resources(assets, tab, sampled).next()
        {
            build.material_filter = first;
        }
        let mut kinds = 0usize;
        for mat in resources(assets, tab, sampled) {
            let brushes = assets.brushes.palette(tab.kind(), mat);
            let count = brushes.len() + usize::from(sampled == Some(mat));
            kinds += 1;
            rows = rows.max(count.div_ceil(COLUMNS));
        }
        rows = rows.max(kinds);
    }
    let height = HEADER + GAP + 2.0 * INSET + rows.min(MAX_ROWS) as f32 * STEP - 4.0;
    Some(layout.materials(height, STEP, build.drawers.contains(&BuildDrawer::Templates)))
}

//构件页签与吸管独占一行，绘制、点选和禁用都使用同一块区域。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase,
             state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions, stock: &MaterialStock) {
    let previous = if *tool == ToolMode::BuildEyedropper { state.custom_build.before_eyedropper } else { *tool };
    let available = tabs(state, previous);
    //整帧沿用测量高度时的部位和原料，下一帧一起更新页签、色板与命中位置。
    let displayed = state.custom_build.material_tab;
    let selected_count = if previous == ToolMode::Select { state.active_draft.material_target_count() } else { 0 };
    let mixed = selected_count > 0 && state.custom_build.mixed_brush;
    let mut filter = state.custom_build.material_filter;
    let panel = ui.available_rect_before_wrap();
    let header = panel.with_max_y(panel.top() + HEADER);
    let content = panel.with_min_y(header.bottom() + GAP);
    super::layout::paper_frame(ui, header, crate::ui_build_templates::PAPER_BLUE);
    super::layout::paper_frame(ui, content, crate::ui_build_templates::PAPER_BLUE);
    let expanded = state.custom_build.expanded_drawer == Some(BuildDrawer::Materials);
    let start = header.min + vec2(6.0, 6.0);
    let tab_step = if !expanded && available.len() > 3 { 48.0 } else { 58.0 };
    let mut locate_now = false;
    //构件类型决定可见范围，页签始终按界面的顺序排布。
    for (n, tab) in Tab::ALL.into_iter().filter(|tab| available.contains(tab)).enumerate() {
        let rect = Rect::from_min_size(start + vec2(n as f32 * tab_step, 0.0), vec2(tab_step - 2.0, 40.0));
        let response = ui.interact(rect, ui.id().with(("structure", tab)), Sense::click());
        let selected = displayed == tab;
        let color = if selected { Color32::WHITE } else if response.hovered() { PAPER_GOLD } else { Color32::from_rgb(180, 205, 218) };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, tab.label(), crate::ui_game_skin::blueprint_font(16.0), color);
        if selected {
            ui.painter().hline(rect.shrink(7.0).x_range(), rect.bottom() - 3.0, (2.0, Color32::WHITE));
        }
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *tool = previous;
            if selected_count <= 1 { state.custom_build.remember_tab(available, tab); }
            select_tab(state, previous, tab, assets);
            actions.sfx.push(crate::audio::SfxKind::BuildButton);
        }
    }
    let picking = *tool == ToolMode::BuildEyedropper;
    let tab = displayed;
    let kind = tab.kind();
    let current = state.custom_build.brush_material(assets, tab);
    let active = state.custom_build.brush_for_tab(tab).to_owned();
    let color = sample_color(assets, &active, tab, current, mixed);
    let sampled = color.map(|_| current);
    let can_locate = active_swatch_index(assets, tab, current, &active, sampled, mixed).is_some();
    let browsing_other = can_locate && filter != current;
    let can_pick = tab != Tab::Roof;
    let tip = if can_pick { lang::tr("ui.build_designer.draws_colour_sketch_current_component") } else { lang::tr("ui.build_designer.roof_only_painted_floor") };
    let pipette = Rect::from_min_size(header.right_top() + vec2(-46.0, 6.0), Vec2::splat(40.0));
    let rect = Rect::from_min_max(start + vec2(available.len() as f32 * tab_step + 6.0, 0.0), pipette.left_bottom() - vec2(if expanded { 6.0 } else { 50.0 }, 0.0));
    if rect.width() > 0.0 {
        let filter_rule = assets.resources.building_resource(filter);
        let current_rule = assets.resources.building_resource(current);
        let unit = if tab == Tab::Voxel { lang::tr("ui.build_designer.blocks_2") } else { lang::tr("ui.build_designer.items") };
        let selection = (selected_count > 1 || mixed).then(|| {
            if selected_count == 1 { lang::tr("ui.build_designer.multiple_materials_2").to_owned() }
            else if mixed { lang::trf("ui.build_designer.multiple_materials", &[format_args!("{selected_count}"), format_args!("{unit}")]) }
            else { lang::trf("ui.build_designer.selected_2", &[format_args!("{selected_count}"), format_args!("{unit}")]) }
        });
        let back_label = browsing_other.then(|| lang::trf("ui.build_designer.back_2", &[format_args!("{}", filter_rule.name), format_args!("{}", current_rule.name)]));
        let label = back_label.as_deref().or(selection.as_deref()).unwrap_or(&filter_rule.name);
        //状态区支持单击返回当前画刷所属建材并定位色块，混色或无法定位时禁用。
        let sense = if can_locate { Sense::click() } else { Sense::hover() };
        let mut response = ui.interact(rect, ui.id().with("material_status"), sense);
        if can_locate {
            response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.hovered() {
                ui.painter().rect_stroke(rect.shrink(1.0), 2.0, (1.0, PAPER_GOLD), egui::StrokeKind::Inside);
            }
        }
        let text_color = if can_locate && response.hovered() { Color32::WHITE } else { PAPER_GOLD };
        let capacity = resource_bar::capacity(stock, filter, filter_rule.stacks);
        let pair = rect.top() + 22.0;
        super::list_text(ui, rect.with_max_y(pair), label, 15.0, text_color);
        super::list_text(ui, rect.with_min_y(pair), &lang::trf("ui.build_designer.buildable_blocks", &[format_args!("{capacity}")]), 12.0, Color32::WHITE);
        let clicked = response.on_hover_ui(|ui| {
            if can_locate && filter == current {
                ui.strong(lang::trf("ui.build_designer.browsing_current_use", &[format_args!("{}", filter_rule.name)]));
            } else {
                ui.strong(lang::trf("ui.build_designer.browsing_2", &[format_args!("{}", filter_rule.name)]));
            }
            ui.label(resource_bar::stock_text(stock, filter, filter_rule.stacks));
            if let Some(name) = active_brush_name(assets, tab, current, &active, color.is_some(), mixed) {
                ui.label(lang::trf("ui.build_designer.selected_draws", &[format_args!("{name}")]));
            }
            if browsing_other {
                ui.label(lang::trf("ui.build_designer.current_painting_belongs_replacement_building", &[format_args!("{}", current_rule.name)]));
                ui.weak(lang::trf("ui.build_designer.click_back_locate_selected_colour", &[format_args!("{}", current_rule.name)]));
            } else if can_locate {
                ui.weak(lang::tr("ui.build_designer.click_locate_currently_selected_colour"));
            } else if !mixed && filter != current {
                ui.weak(lang::trf("ui.build_designer.current_painting_belongs_replacement_building", &[format_args!("{}", current_rule.name)]));
            }
            if let Some(scope) = &selection { ui.label(scope); }
        }).clicked();
        if can_locate && clicked {
            *tool = previous;
            state.custom_build.material_filter = current;
            filter = current;
            locate_now = true;
            actions.sfx.push(crate::audio::SfxKind::BuildButton);
        }
    }
    if !expanded {
        let button = Rect::from_min_size(pipette.left_top() - vec2(44.0, 0.0), vec2(40.0, 40.0));
        skin::region(ui, button, |ui| {
            if paper_btn(ui, lang::tr("ui.build_designer.zoom"), false, button.size()).on_hover_text(lang::tr("ui.build_designer.magnifying_materials_selector_search_brushes")).clicked() {
                state.custom_build.expanded_drawer = Some(BuildDrawer::Materials);
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
                actions.clicked_ui = true;
            }
        });
    }
    skin::region(ui, pipette, |ui| {
        if paper_icon_btn(ui, tex, assets, ICON_EYEDROPPER, pipette.size(), picking, can_pick, tip).clicked() {
            state.custom_build.before_eyedropper = previous;
            *tool = if picking { previous } else { ToolMode::BuildEyedropper };
            state.custom_build.expanded_drawer = None;
            actions.sfx.push(crate::audio::SfxKind::BuildButton);
        }
    });
    let body = content.shrink(INSET);
    let bar_w = if expanded { 140.0 } else { SWATCH };
    let bar = body.with_max_x(body.left() + bar_w);
    let sample = color.map(|rgb| BrushDef {
        display_name: sampled_name(&active),
        uri: active.clone(), color_srgb: Some(rgb), icon_path: None,
    });
    let mut palette = Rect::from_min_max(body.min + vec2(bar_w + 12.0, 0.0), body.max);
    let query = &mut state.custom_build.material_search;
    let (results, step) = if expanded {
        palette::search(ui, tex, assets, &mut palette, query, locate_now, tab, current, sample.as_ref(), filter)
    } else { (None, None) };
    if let Some(material) = resource_bar::draw(ui, tex, assets, stock, bar, expanded, tab, sampled, filter,
        current, can_locate, results.as_deref()) {
        state.custom_build.material_filter = material;
        actions.sfx.push(crate::audio::SfxKind::BuildButton);
    }

    let brushes = assets.brushes.palette(kind, filter);
    let sample = sample.filter(|_| current == filter);
    let offset = usize::from(sample.is_some());
    let original = |i: usize| if i < offset { sample.as_ref().unwrap() } else { &brushes[i - offset] };
    let hits = results.as_ref().map(|r| r.rows(filter));
    let count = hits.map_or(brushes.len() + offset, |rows| rows.len());
    let search_id = if hits.is_some() { egui::Id::new(query.trim()) } else { egui::Id::NULL };
    let grid = grid::Grid::new(palette.width() - ui.spacing().scroll.allocated_width(), expanded, count);
    let brush = |i: usize| original(hits.map_or(i, |rows| rows[i]));
    let cursor = if expanded {
        let field = search::id(BuildDrawer::Materials);
        let scope = egui::Id::new((tab, filter, search_id));
        search::results::navigate(ui.ctx(), field, scope, (0..count).map(|i| egui::Id::new(&brush(i).uri)),
            step, grid.page_len(palette.height()))
    } else { search::results::Cursor::default() };
    skin::region(ui, palette, |ui| {
        if count == 0 {
            let msg = if hits.is_some() { lang::tr("ui.build_designer.brush_found_search_switch_raw") } else { lang::tr("ui.build_designer.colour_panels_available_part_please") };
            super::line(ui, palette.with_max_y(palette.top() + SWATCH), msg, 15.0, PAPER_GOLD);
            return;
        }
        let selected = if mixed || filter != current { None } else if sample.is_some() { Some(0) }
            else { palette_match(brushes, &active) };
        //按原始色板索引回查选中项，筛选掉当前颜色时不将高亮移到另一种颜色上。
        let selected = selected.and_then(|index| match hits {
            None => Some(index),
            Some(rows) => rows.binary_search(&index).ok(),
        });
        let positions = (0..count).map(|i| {
            let (top, bottom) = grid.row(i);
            ListItem::new(&brush(i).uri, top, bottom, selected == Some(i))
                .browsing(cursor.index.map(|at| at == i), cursor.moved)
        });
        let locate = selected.filter(|_| locate_now).map(|idx| grid.locate(idx, palette.height()));
        let scroll = super::list_scroll(ui, ("building3_brushes", tab, filter, hits.is_some()), search_id,
            grid.height, grid.step, positions, locate);
        scroll.show_viewport(ui, |ui, view| {
            let scrolled = super::scrolled_since_press(ui, view.top());
            ui.set_height(grid.height);
            for idx in grid.visible(view) {
                let b = brush(idx);
                let cell = grid.cell(ui.max_rect().min, idx);
                let clicked = palette::card(ui, tex, assets, stock, tab, filter, b, cell, selected == Some(idx), scrolled);
                let focused = cursor.index == Some(idx);
                if focused { search::results::outline(ui, cell.0); }
                if clicked || (focused && cursor.accept) {
                    actions.clicked_ui = true;
                    *tool = previous;
                    state.custom_build.expanded_drawer = None;
                    actions.building_brush = Some(match b.color_srgb {
                        Some(rgb) if tab != Tab::Roof && assets.brushes.material_for_brush(&b.uri, kind) != filter =>
                            crate::build_editor::color_brush(assets, kind, filter, rgb),
                        _ => b.uri.clone(),
                    });
                }
            }
        });
    });
}
