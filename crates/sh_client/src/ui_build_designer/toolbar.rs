use sh_assets::i18n as lang;
use super::*;

//当前工具与撤销、重做在中央，管理模板与整栋建筑的操作在右侧。
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    layout: &Layout, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, editable: bool,
    site: Option<&sh_sim::ConstructionSite>, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions,
) {
    let sel_building_id = site.map(|s| s.id);
    let (tool_icon, title) = active_tool_meta(*tool);
    let has_draft = editable && !state.active_draft.is_empty();
    let icon = Vec2::splat(60.0);
    layout.area(ctx, "building3_tool_status", layout.tools(), 4.0, |ui| {
        let r = ui.max_rect();
        skin::picture(ui, tex, assets, &format!("{BD3}/tool_status/images/tool-status-linework.png"), r);
        let at = |x: f32, y: f32, size| Rect::from_min_size(r.min + egui::vec2(x, y), size);
        let preview = at(8.0, 3.0, icon);
        match tool_icon {
            ToolImage::Asset(path) => skin::picture(ui, tex, assets, path, preview),
            ToolImage::Action(action) => action.paint(ui, tex, preview, Color32::WHITE),
        }
        if editable && let Some(size) = &state.custom_build.dimensions {
            line(ui, at(74.0, 7.0, Vec2::new(155.0, 26.0)), title, 16.0, Color32::WHITE);
            skin::fitted_caption(ui, at(74.0, 33.0, Vec2::new(155.0, 26.0)), egui::Align2::LEFT_CENTER,
                size, 14.0, 10.0, Color32::from_rgb(255, 226, 152));
        } else {
            line(ui, at(74.0, 17.0, Vec2::new(155.0, 32.0)), title, 16.0, Color32::WHITE);
        }
        skin::region(ui, at(237.0, 3.0, Vec2::new(186.0, 60.0)), |ui| ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            //移除工具只针对红框内的构件，整张草图的清空由下方拆除按钮确认。
            let removing = *tool == ToolMode::BuildRemove;
            let remove = ToolIcon::Erase.button(ui, tex, icon, removing, has_draft || removing,
                lang::tr("ui.build_designer.remove_widget_component_click_wall"));
            if (has_draft || removing) && layout.triggered(remove, BuildKey::Remove) {
                *tool = if removing { ToolMode::Select } else { ToolMode::BuildRemove };
                state.custom_build.close_drawer(BuildDrawer::Materials);
                state.active_draft.feedback = None;
                actions.clear_selection = true;
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
            }
            let undo = ToolIcon::Undo.button(ui, tex, icon, false, editable && state.active_draft.can_undo(), lang::tr("ui.settings.keys.undo"));
            if layout.triggered(undo, BuildKey::Undo) {
                state.active_draft.undo();
                actions.sfx.push(crate::audio::SfxKind::BuildHistory);
            }
            let redo = ToolIcon::Redo.button(ui, tex, icon, false, editable && state.active_draft.can_redo(), lang::tr("ui.settings.keys.redo"));
            if layout.triggered(redo, BuildKey::Redo) {
                state.active_draft.redo();
                actions.sfx.push(crate::audio::SfxKind::BuildHistory);
            }
        }).inner);
    });

    layout.area(ctx, "building3_system_menu", layout.system(), 4.0, |ui| {
        let r = ui.max_rect().shrink(3.0);
        skin::region(ui, r, |ui| ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = (r.width() - 6.0 * icon.x) / 5.0;
            let revising = state.site_edit.is_some();
            let resume = !editable && (revising || !state.active_draft.is_empty());
            let tip = if resume { lang::tr("ui.build_designer.return_unsubmitted_design") } else if revising { lang::tr("ui.build_designer.end_drawings_return_original_sketches") }
                else { lang::tr("ui.build_designer.new_blank_building_access_room") };
            if ToolIcon::New.button(ui, tex, icon, false, true, tip).clicked() {
                if resume {
                    confirmation::enter_room_tool(assets, state, tool, actions);
                } else if revising {
                    state.build_confirmation = Some(BuildConfirmation::CancelEdit);
                } else {
                    state.build_confirmation = Some(BuildConfirmation::New);
                    actions.sfx.push(crate::audio::SfxKind::BuildButton);
                }
            }
            let has_building = has_draft || sel_building_id.is_some();
            if ToolIcon::Save.button(ui, tex, icon, false, has_building, lang::tr("ui.build_designer.saves_currently_designed_custom_building")).clicked() {
                let name = site.map_or(&state.active_draft.template_name, |s| &s.name).clone();
                state.build_confirmation = Some(BuildConfirmation::Save { site: sel_building_id, name });
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
            }
            let tpl_open = state.custom_build.drawers.contains(&BuildDrawer::Templates);
            let templates = ToolIcon::Templates.button(ui, tex, icon, tpl_open, true, lang::tr("ui.build_designer.open_receipt_party_building_template"));
            if layout.triggered(templates, BuildKey::Templates) {
                state.custom_build.toggle_drawer(BuildDrawer::Templates, tool);
                if !tpl_open {
                    actions.refresh_saved_templates = true;
                }
                actions.sfx.push(BuildDrawer::Templates.sound());
            }
            if ToolIcon::Grid.button(ui, tex, icon, layout.settings.building_grid, true,
                lang::tr("ui.build_designer.grid_tip")).clicked() {
                actions.toggle_building_grid = true;
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
            }
            if ToolIcon::Exit.button(ui, tex, icon, false, true,
                lang::tr("ui.build_designer.close_architectural_blueprint_design_interface")).clicked() {
                state.show_build_panel = false;
                state.custom_build.drawers.clear();
                if tool.is_building_draft_tool() || *tool == ToolMode::PlaceTemplate {
                    *tool = ToolMode::Select;
                }
                actions.closed_menu = true;
            }
            let tip = if sel_building_id.is_some() { lang::tr("ui.build_designer.cancel_remove_selected_buildings") }
                else { lang::tr("ui.build_designer.empty_current_sketch") };
            if ToolIcon::Delete.button(ui, tex, icon, false, has_building, tip).clicked() {
                state.build_confirmation = Some(sel_building_id.map_or(BuildConfirmation::Clear, BuildConfirmation::Remove));
            }
        }).inner);
    });
}

//工具预览沿用对应按钮的图源。
enum ToolImage {
    Asset(&'static str),
    Action(ToolIcon),
}

//当前工具在顶栏显示自己的图标与名称。
fn active_tool_meta(tool: ToolMode) -> (ToolImage, &'static str) {
    use ToolImage::{Action, Asset};
    match tool {
        ToolMode::BuildCustomRoom => (Asset("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/room.png"), lang::tr("ui.build_designer.room_tool")),
        ToolMode::BuildCustomWall => (Asset("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/wall.png"), lang::tr("ui.build_designer.freestanding_wall")),
        ToolMode::BuildCustomFloor => (Asset("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/floor.png"), lang::tr("ui.build_designer.floor_tool")),
        ToolMode::BuildRoof => (Asset("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/roof.png"), lang::tr("ui.build_designer.parametric_roof")),
        ToolMode::BuildBlocks => (Asset("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/voxels.png"), lang::tr("ui.build_designer.free_blocks")),
        ToolMode::BuildPaint => (Asset("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/paint.png"), lang::tr("ui.build_designer.paint_drums")),
        ToolMode::BuildRemove => (Action(ToolIcon::Erase), lang::tr("ui.build_designer.remove_part")),
        ToolMode::BuildEraser => (Asset("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/holes.png"), lang::tr("ui.build_designer.hole_duging_tools")),
        ToolMode::BuildStairs => (Asset("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/stair.png"), lang::tr("ui.build_designer.stairs_tool")),
        ToolMode::BuildRoad => (Asset("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/road.png"), lang::tr("ui.build_designer.road_tools")),
        ToolMode::BuildSplitWall => (Asset("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/split_wall.png"), lang::tr("ui.build_designer.split_wall")),
        ToolMode::BuildPortal => (Asset(ICON_DOOR), lang::tr("ui.build_designer.open_doors_windows")),
        ToolMode::BuildFixture => (Asset(ICON_FURNITURE), lang::tr("ui.build_designer.pre_positioned_furniture")),
        ToolMode::BuildEyedropper => (Asset(ICON_EYEDROPPER), lang::tr("ui.build_designer.material_straw")),
        ToolMode::PlaceTemplate => (Action(ToolIcon::Templates), lang::tr("ui.build_designer.place_templates")),
        _ => (Asset("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/pointer.png"), lang::tr("ui.build_designer.blueprint_design_mode")),
    }
}
