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
        line(ui, at(84.0, 36.0, Vec2::new(154.0, 32.0)), title, 16.0, Color32::WHITE);
        skin::region(ui, at(246.0, 25.0, Vec2::new(171.0, 55.0)), |ui| ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            //移除工具只针对红框内的构件，整张草图的清空由下方拆除按钮确认。
            let removing = *tool == ToolMode::BuildRemove;
            let remove = paper_icon_btn(ui, tex, assets, ICON_CLEAR, icon, removing, has_draft || removing,
                "移除一件配件或构件。点击房间墙面会移除该房间，按住 Shift 连同支撑的上层一起移除");
            if (has_draft || removing) && layout.triggered(remove, BuildKey::Remove) {
                *tool = if removing { ToolMode::Select } else { ToolMode::BuildRemove };
                state.custom_build.close_drawer(BuildDrawer::Materials);
                state.active_draft.feedback = None;
                actions.clear_selection = true;
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
            }
            if paper_icon_btn(ui, tex, assets, ICON_UNDO, icon, false, editable && state.active_draft.can_undo(), "撤销上一步 (Ctrl+Z)").clicked() {
                state.active_draft.undo();
                actions.sfx.push(crate::audio::SfxKind::BuildHistory);
            }
            if paper_icon_btn(ui, tex, assets, ICON_REDO, icon, false, editable && state.active_draft.can_redo(), "重做下一步 (Ctrl+Y)").clicked() {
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
            let tip = if resume { "返回尚未提交的设计" } else if revising { "结束改图并返回原草图" }
                else { "新建空白建筑并切到房间工具" };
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
            if paper_icon_btn(ui, tex, assets, ICON_SAVE, icon, false, can_save, "保存当前设计为自定义建筑模板").clicked() {
                let name = site.map_or(&state.active_draft.template_name, |s| &s.name).clone();
                state.build_confirmation = Some(BuildConfirmation::Save { site: sel_building_id, name });
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
            }
            let tpl_open = state.custom_build.drawers.contains(&BuildDrawer::Templates);
            let templates = paper_icon_btn(ui, tex, assets, ICON_TEMPLATES, icon, tpl_open, true, "打开/收起派系建筑模板库");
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
                if sel_building_id.is_some() { "取消或拆除选中的建筑" } else { "清空当前草图" },
            )
            .clicked()
            {
                state.build_confirmation = Some(sel_building_id.map_or(BuildConfirmation::Clear, BuildConfirmation::Remove));
            }
        });
        let exit = Rect::from_center_size(r.center() + egui::vec2(58.0, 0.0), Vec2::new(46.0, 30.0));
        skin::region(ui, exit, |ui| {
            if paper_btn(ui, "退出", false, Vec2::new(46.0, 30.0))
                .on_hover_text("关闭建筑蓝图设计界面")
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
        ToolMode::BuildCustomRoom => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/room.png", "房间工具"),
        ToolMode::BuildCustomWall => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/wall.png", "独立墙体"),
        ToolMode::BuildCustomFloor => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/floor.png", "地板工具"),
        ToolMode::BuildRoof => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/roof.png", "参数化屋顶"),
        ToolMode::BuildBlocks => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/voxels.png", "自由方块"),
        ToolMode::BuildPaint => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/paint.png", "油漆桶"),
        ToolMode::BuildRemove => (ICON_CLEAR, "移除构件"),
        ToolMode::BuildEraser => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/holes.png", "挖孔工具"),
        ToolMode::BuildStairs => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/stair.png", "楼梯工具"),
        ToolMode::BuildRoad => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/road.png", "道路工具"),
        ToolMode::BuildSplitWall => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/split_wall.png", "分割墙体"),
        ToolMode::BuildPortal => (ICON_DOOR, "门窗开洞"),
        ToolMode::BuildFixture => (ICON_FURNITURE, "预放家具"),
        ToolMode::BuildEyedropper => (ICON_EYEDROPPER, "材质吸管"),
        ToolMode::PlaceTemplate => (ICON_TEMPLATES, "放置模板"),
        _ => ("stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/pointer.png", "蓝图设计模式"),
    }
}
