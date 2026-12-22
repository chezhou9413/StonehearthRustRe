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
    let icon = Vec2::splat(55.0);
    layout.area(ctx, "building3_tool_status", layout.tools(), 4.0, |ui| {
        let r = ui.max_rect();
        skin::picture(ui, tex, assets, &format!("{BD3}/tool_status/images/tool-status-linework.png"), r);
        let at = |x: f32, y: f32, size| Rect::from_min_size(r.min + egui::vec2(x, y), size);
        skin::picture(ui, tex, assets, tool_icon, at(17.0, 25.0, icon));
        if editable && let Some(size) = &state.custom_build.dimensions {
            line(ui, at(84.0, 26.0, Vec2::new(154.0, 26.0)), title, 16.0, Color32::WHITE);
            skin::fitted_caption(ui, at(84.0, 52.0, Vec2::new(154.0, 26.0)), egui::Align2::LEFT_CENTER,
                size, 14.0, 10.0, Color32::from_rgb(255, 226, 152));
        } else {
            line(ui, at(84.0, 36.0, Vec2::new(154.0, 32.0)), title, 16.0, Color32::WHITE);
        }
        skin::region(ui, at(246.0, 25.0, Vec2::new(171.0, 55.0)), |ui| ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            //移除工具只针对红框内的构件，整张草图的清空由下方拆除按钮确认。
            let removing = *tool == ToolMode::BuildRemove;
            let remove = paper_icon_btn(ui, tex, assets, ICON_CLEAR, icon, removing, has_draft || removing,
                lang::tr("ui.build_designer.remove_widget_component_click_wall"));
            if (has_draft || removing) && layout.triggered(remove, BuildKey::Remove) {
                *tool = if removing { ToolMode::Select } else { ToolMode::BuildRemove };
                state.custom_build.close_drawer(BuildDrawer::Materials);
                state.active_draft.feedback = None;
                actions.clear_selection = true;
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
            }
            let undo = paper_icon_btn(ui, tex, assets, ICON_UNDO, icon, false, editable && state.active_draft.can_undo(), lang::tr("ui.settings.keys.undo"));
            if layout.triggered(undo, BuildKey::Undo) {
                state.active_draft.undo();
                actions.sfx.push(crate::audio::SfxKind::BuildHistory);
            }
            let redo = paper_icon_btn(ui, tex, assets, ICON_REDO, icon, false, editable && state.active_draft.can_redo(), lang::tr("ui.settings.keys.redo"));
            if layout.triggered(redo, BuildKey::Redo) {
                state.active_draft.redo();
                actions.sfx.push(crate::audio::SfxKind::BuildHistory);
            }
        }).inner);
    });

    layout.area(ctx, "building3_system_menu", layout.system(), 4.0, |ui| {
        let r = ui.max_rect().shrink(5.0);
        skin::region(ui, r, |ui| ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let revising = state.site_edit.is_some();
            let resume = !editable && (revising || !state.active_draft.is_empty());
            let tip = if resume { lang::tr("ui.build_designer.return_unsubmitted_design") } else if revising { lang::tr("ui.build_designer.end_drawings_return_original_sketches") }
                else { lang::tr("ui.build_designer.new_blank_building_access_room") };
            if paper_icon_btn(ui, tex, assets, ICON_NEW, icon, false, true, tip).clicked() {
                if resume {
                    confirmation::enter_room_tool(assets, state, tool, actions);
                } else if revising {
                    state.build_confirmation = Some(BuildConfirmation::CancelEdit);
                } else {
                    state.build_confirmation = Some(BuildConfirmation::New);
                    actions.sfx.push(crate::audio::SfxKind::BuildButton);
                }
            }
            let can_save = has_draft || sel_building_id.is_some();
            if paper_icon_btn(ui, tex, assets, ICON_SAVE, icon, false, can_save, lang::tr("ui.build_designer.saves_currently_designed_custom_building")).clicked() {
                let name = site.map_or(&state.active_draft.template_name, |s| &s.name).clone();
                state.build_confirmation = Some(BuildConfirmation::Save { site: sel_building_id, name });
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
            }
            let tpl_open = state.custom_build.drawers.contains(&BuildDrawer::Templates);
            let templates = paper_icon_btn(ui, tex, assets, ICON_TEMPLATES, icon, tpl_open, true, lang::tr("ui.build_designer.open_receipt_party_building_template"));
            if layout.triggered(templates, BuildKey::Templates) {
                state.custom_build.toggle_drawer(BuildDrawer::Templates, tool);
                if !tpl_open {
                    actions.refresh_saved_templates = true;
                }
                actions.sfx.push(BuildDrawer::Templates.sound());
            }
        }).inner);
        let delete = Rect::from_min_size(r.right_top() - egui::vec2(55.0, 0.0), icon);
        skin::region(ui, delete, |ui| {
            let can_destroy = has_draft || sel_building_id.is_some();
            if paper_icon_btn(
                ui,
                tex,
                assets,
                ICON_DESTROY,
                icon,
                false,
                can_destroy,
                if sel_building_id.is_some() { lang::tr("ui.build_designer.cancel_remove_selected_buildings") } else { lang::tr("ui.build_designer.empty_current_sketch") },
            )
            .clicked()
            {
                state.build_confirmation = Some(sel_building_id.map_or(BuildConfirmation::Clear, BuildConfirmation::Remove));
            }
        });
        //网格和退出并排放在模板与拆除之间，放置预制蓝图时也能切换。
        let grid = Rect::from_center_size(r.center() + egui::vec2(31.0, 0.0), Vec2::new(48.0, 32.0));
        skin::region(ui, grid, |ui| {
            if paper_btn(ui, lang::tr("ui.build_designer.grid"), layout.settings.building_grid, grid.size())
                .on_hover_text(lang::tr("ui.build_designer.grid_tip")).clicked()
            {
                actions.toggle_building_grid = true;
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
            }
        });
        let exit = grid.translate(egui::vec2(53.0, 0.0));
        skin::region(ui, exit, |ui| {
            if paper_btn(ui, lang::tr("ui.build_designer.quit"), false, exit.size())
                .on_hover_text(lang::tr("ui.build_designer.close_architectural_blueprint_design_interface"))
                .clicked()
            {
                state.show_build_panel = false;
                state.custom_build.drawers.clear();
                if tool.is_building_draft_tool() || *tool == ToolMode::PlaceTemplate {
                    *tool = ToolMode::Select;
                }
                actions.closed_menu = true;
            }
        });
    });
}

//当前工具在顶栏显示自己的图标与名称。
fn active_tool_meta(tool: ToolMode) -> (&'static str, &'static str) {
    match tool {
        ToolMode::BuildCustomRoom => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/room.png", lang::tr("ui.build_designer.room_tool")),
        ToolMode::BuildCustomWall => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/wall.png", lang::tr("ui.build_designer.freestanding_wall")),
        ToolMode::BuildCustomFloor => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/floor.png", lang::tr("ui.build_designer.floor_tool")),
        ToolMode::BuildRoof => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/roof.png", lang::tr("ui.build_designer.parametric_roof")),
        ToolMode::BuildBlocks => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/voxels.png", lang::tr("ui.build_designer.free_blocks")),
        ToolMode::BuildPaint => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/paint.png", lang::tr("ui.build_designer.paint_drums")),
        ToolMode::BuildRemove => (ICON_CLEAR, lang::tr("ui.build_designer.remove_part")),
        ToolMode::BuildEraser => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/holes.png", lang::tr("ui.build_designer.hole_duging_tools")),
        ToolMode::BuildStairs => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/stair.png", lang::tr("ui.build_designer.stairs_tool")),
        ToolMode::BuildRoad => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/road.png", lang::tr("ui.build_designer.road_tools")),
        ToolMode::BuildSplitWall => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/split_wall.png", lang::tr("ui.build_designer.split_wall")),
        ToolMode::BuildPortal => (ICON_DOOR, lang::tr("ui.build_designer.open_doors_windows")),
        ToolMode::BuildFixture => (ICON_FURNITURE, lang::tr("ui.build_designer.pre_positioned_furniture")),
        ToolMode::BuildEyedropper => (ICON_EYEDROPPER, lang::tr("ui.build_designer.material_straw")),
        ToolMode::PlaceTemplate => (ICON_TEMPLATES, lang::tr("ui.build_designer.place_templates")),
        _ => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/pointer.png", lang::tr("ui.build_designer.blueprint_design_mode")),
    }
}
