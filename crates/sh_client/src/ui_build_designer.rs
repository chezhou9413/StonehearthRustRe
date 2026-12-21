use sh_assets::i18n as lang;
use std::collections::BTreeMap;

use egui::{Align2, Color32, Context, Rect, Sense, Vec2};
use sh_assets::AssetDatabase;
use sh_assets::building_template::{BrushDef, BuildMaterial};
use sh_sim::{ConstructionPhase, GameWorld, PlayerCommand};

mod context;
mod blocks;
mod confirmation;
pub(crate) use confirmation::{BuildConfirmation, confirm_action};
mod drawers;
mod expanded;
mod layout;
mod list;
pub(crate) use list::{ListItem, card_clicked, clicked as list_clicked, item_scroll, list_scroll, scrolled_since_press};
mod materials;
mod notices;
pub(crate) use notices::Notices;
mod roof_options;
pub(crate) mod search;
mod status;
pub(crate) use status::{SiteBill, ground_summary, paused_summary};
mod toolbar;
use layout::{Layout, Panels};
use crate::settings::hotkeys::BuildKey;
use crate::ui::{SelectedTarget, ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_build::{BuildDrawer, MaterialStructureTab};
use crate::ui_build_templates::{
    PAPER_BORDER, PAPER_DARK, PAPER_DARK_BORDER, PAPER_GOLD, paper_btn,
    paper_icon_btn,
};
use crate::ui_hud::skin;

const BD3: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3";
const ICON_COST: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/building_status/images/cost_icon.png";
const ICON_ITEMS: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/building_status/images/item_count_icon.png";
const ICON_DOWN: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/building_status/images/down.png";
const ICON_CLEAR: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/tool_status/images/clear.png";
const ICON_UNDO: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/tool_status/images/undo.png";
const ICON_REDO: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/tool_status/images/redo.png";
const ICON_NEW: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/system_menu/images/new_icon.png";
const ICON_SAVE: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/system_menu/images/save_icon.png";
const ICON_TEMPLATES: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/system_menu/images/template_icon.png";
const ICON_DESTROY: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/system_menu/images/delete_icon.png";
const ICON_LEVEL_UP: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/height_menu/images/levelup.png";
const ICON_LEVEL_DOWN: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/height_menu/images/leveldown.png";
const ICON_ROOF_SHOW: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/height_menu/images/roof_show.png";
const ICON_ROOF_HIDE: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/height_menu/images/roof_hide.png";
const ICON_EYEDROPPER: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/material_list/images/eyedropper.png";
const ICON_DOOR: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/fixture_list/images/door.png";
const ICON_WINDOW: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/fixture_list/images/windows.png";
const ICON_FURNITURE: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/fixture_list/images/furniture.png";
const ICON_DECOR: &str = "stonehearth/ui/game/modes/build_mode/building_designer_3/fixture_list/images/decor.png";

//状态卡、楼层按钮与各份清单共用本帧的排布，避免点击收起时两栏短暂重叠。
#[allow(clippy::too_many_arguments)]
pub fn draw_building_designer_hud(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    owner: u8,
    selected: Option<SelectedTarget>,
    settings: &crate::settings::GameSettings,
    top: f32,
    state: &mut UiState,
    tool: &mut ToolMode,
    actions: &mut UiActions,
) -> Option<Notices> {
    let shortcut = state.custom_build.shortcut.take();
    let layout = Layout::new(ctx, top, settings, shortcut)?;
    if let Some(drawer) = state.custom_build.expanded_drawer {
        //沿用侧栏按工具、选区和可用色板校正页签的逻辑。
        if drawer == BuildDrawer::Materials && materials::panel(&layout, state, tool, assets).is_none() {
            state.custom_build.expanded_drawer = None;
            return None;
        }
        if state.build_confirmation.is_none() {
            if shortcut == Some(BuildKey::Search) {
                search::focus(ctx, state, drawer);
            }
            expanded::draw(ctx, tex, assets, world, owner, state, tool, actions, drawer);
        }
        return None;
    }
    let site = match (*tool, selected) {
        (ToolMode::Select, Some(SelectedTarget::Building(id))) => world.buildings.iter().find(|b| b.id == id),
        _ => None,
    };
    let editable = state.editing_draft(*tool, selected);
    let removable = site.filter(|b| b.owner == owner && b.phase != ConstructionPhase::Demolishing);
    toolbar::draw(&layout, ctx, tex, assets, editable, removable, state, tool, actions);
    if !matches!(*tool, ToolMode::Select | ToolMode::BuildEyedropper) || site.is_some() {
        state.active_draft.select_part(None);
    }
    if !state.designing(*tool) { return None; }
    draw_tool_palette(&layout, ctx, tex, assets, state, tool, actions);
    let stock = crate::ui_build_templates::MaterialStock::for_town(world, owner);
    let portals = (*tool == ToolMode::BuildPortal)
        .then(|| drawers::FixtureChoices::new(world, owner, state.dev_god_mode, stock.fixtures()));
    let shortcuts = portals.as_ref().map(|choices| {
        let style = crate::ui_build::CustomBuildConfig::style(world.player_kingdom(owner), assets);
        (choices, style.portal_indices)
    });
    let context_bottom = context::draw(&layout, ctx, tex, assets, state, *tool, actions, shortcuts);
    drawers::tabs(&layout, ctx, tex, assets, state, tool, actions);
    let materials = materials::panel(&layout, state, tool, assets);
    let panels = layout.panels(&state.custom_build.drawers, materials);
    //查看邻城工地不会改变本城模板和配件列表使用的库存。
    let neighbor = site.filter(|s| s.owner != owner)
        .map(|s| crate::ui_build_templates::MaterialStock::for_town(world, s.owner));
    status::draw(&layout, &panels, ctx, tex, assets, world, owner, site, settings.building_auto_queue_crafters,
        state, tool, actions, neighbor.as_ref().unwrap_or(&stock));
    if editable { draw_height_menu(&layout, &panels, ctx, tex, assets, state, actions); }
    drawers::draw(&layout, &panels, ctx, tex, assets, world, owner, state, tool, actions, portals.as_ref(), &stock);
    Some(Notices::new(layout.notices(&panels, editable, context_bottom)))
}

//卡片内单行文本直接绘制并按宽截断，避免子标签拦截整卡悬停或叠出重复提示。
pub(crate) fn list_text(ui: &egui::Ui, rect: Rect, text: &str, size: f32, color: Color32) {
    if !ui.is_rect_visible(rect) { return; }
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat::simple(crate::ui_game_skin::blueprint_font(size), color),
    );
    job.wrap.max_width = rect.width();
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    let galley = ui.painter().layout_job(job);
    let pos = egui::pos2(rect.left(), rect.center().y - galley.size().y * 0.5);
    ui.painter().with_clip_rect(ui.clip_rect().intersect(rect)).galley(pos, galley, color);
}

//长名称限制在分配给它的单行内，悬停时由标签展示完整文本。
pub(crate) fn line(ui: &mut egui::Ui, rect: Rect, text: &str, size: f32, color: Color32) {
    skin::region(ui, rect, |ui| {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let label = egui::RichText::new(text).font(crate::ui_game_skin::blueprint_font(size)).color(color);
            ui.add(egui::Label::new(label).selectable(false).truncate());
        });
    });
}

//独立的楼层升降与屋顶显隐按钮。
fn draw_height_menu(
    layout: &Layout,
    panels: &Panels,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    state: &mut UiState,
    actions: &mut UiActions,
) {
    let height = state.custom_build.wall_height;
    let level = state.active_draft.floor_level_number(height);
    let roof_hidden = state.active_draft.hide_roof;

    layout.area(ctx, "building3_height_menu", layout.floors(panels), 4.0, |ui| {
        //三排按钮各占 43 像素，楼层号单独占一行。图标的透明边不参与命中。
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.vertical_centered(|ui| {
            let button = Vec2::new(55.0, 43.0);
            let roof = if roof_hidden { ICON_ROOF_HIDE } else { ICON_ROOF_SHOW };
            let tip = if roof_hidden { lang::tr("ui.build_designer.show_sketch_roof") } else { lang::tr("ui.build_designer.hide_roof_upper_room_make") };
            if paper_icon_btn(ui, tex, assets, roof, button, false, true, tip).clicked() {
                let count = state.active_draft.selected_fixtures.len();
                state.active_draft.toggle_hide_roof();
                if count != state.active_draft.selected_fixtures.len() {
                    state.custom_build.selection_materials(&state.active_draft, assets);
                }
                actions.sfx.push(crate::audio::SfxKind::BuildCheckbox);
            }
            let up = paper_icon_btn(ui, tex, assets, ICON_LEVEL_UP, button, false, true, lang::tr("ui.build_designer.switch_first_floor"));
            if layout.triggered(up, BuildKey::Level(true)) {
                state.active_draft.step_floor(1, height);
                actions.sfx.push(crate::audio::SfxKind::BuildLevel);
            }
            let (r, _) = ui.allocate_exact_size(Vec2::new(55.0, 20.0), Sense::hover());
            ui.painter().text(r.center(), Align2::CENTER_CENTER, level.to_string(),
                crate::ui_game_skin::drawing_font(16.0), Color32::WHITE);
            let down = paper_icon_btn(ui, tex, assets, ICON_LEVEL_DOWN, button, false, true, lang::tr("ui.build_designer.switch_next_floor"));
            if layout.triggered(down, BuildKey::Level(false)) {
                state.active_draft.step_floor(-1, height);
                actions.sfx.push(crate::audio::SfxKind::BuildLevel);
            }
        });
    });
}

//底部工具的数量同时决定右栏是否要为工具让出一整行。
const TOOLS: &[(ToolMode, &str, &str)] = &[
    (ToolMode::Select, "pointer.png", "ui.build_designer.shift_adds_subtracts_components_walls"),
    (ToolMode::BuildCustomRoom, "room.png", "ui.build_designer.tow_out_room_two_diagonal"),
    (ToolMode::BuildCustomWall, "wall.png", "ui.build_designer.independent_wall_drags_out_walls"),
    (ToolMode::BuildSplitWall, "split_wall.png", "ui.build_designer.split_wall_select_surface_between"),
    (ToolMode::BuildRoof, "roof.png", "ui.build_designer.rooftop_tools_tow_produce_four"),
    (ToolMode::BuildBlocks, "voxels.png", "ui.build_designer.free_diamonds_tools_any_stacking"),
    (ToolMode::BuildPaint, "paint.png", "ui.build_designer.hold_left_brush_sketch_surface"),
    (ToolMode::BuildEraser, "holes.png", "ui.build_designer.click_dig_out_rectangle_opening"),
    (ToolMode::BuildStairs, "stair.png", "ui.build_designer.points_ground_side_wall_solid"),
    (ToolMode::BuildRoad, "road.png", "ui.build_designer.road_tools_construction_moving_speed"),
    (ToolMode::BuildCustomFloor, "floor.png", "ui.build_designer.laying_separate_floors_courtyard_squares"),
];

//独立地板工具置于末尾。
fn draw_tool_palette(
    layout: &Layout,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    state: &mut UiState,
    tool: &mut ToolMode,
    actions: &mut UiActions,
) {


    layout.area(ctx, "building3_tool_palette", layout.palette(TOOLS.len()), 4.0, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for &(mode, file, tip) in TOOLS {
                let tip = lang::tr(tip);
                let path = format!("{BD3}/tool_palette/images/{file}");
                let hint;
                let tip = if matches!(mode, ToolMode::Select | ToolMode::BuildStairs) {
                    hint = format!("{tip}\n{}", layout.settings.rotation_hint());
                    hint.as_str()
                } else { tip };
                let response = paper_icon_btn(ui, tex, assets, &path, Vec2::splat(66.0), *tool == mode, true, tip);
                if layout.triggered(response, BuildKey::Tool(mode)) {
                    *tool = mode;
                    if mode != ToolMode::Select {
                        actions.clear_selection = true;
                    }
                    let tabs = materials::tabs(state, mode);
                    if mode != ToolMode::Select && tabs != MaterialStructureTab::ALL {
                        let tab = state.custom_build.preferred_tab(tabs);
                        state.custom_build.select_material_tab(assets, tab);
                        state.custom_build.open_drawer(BuildDrawer::Materials);
                    } else if mode != ToolMode::Select || state.active_draft.selected_structure.is_none() {
                        state.custom_build.close_drawer(BuildDrawer::Materials);
                    }
                    actions.sfx.push(crate::audio::SfxKind::BuildButton);
                }
            }
        });
    });
}
