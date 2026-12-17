use super::*;

//参数栏跟随当前工具或选中结构，按选项行数保留空间。
pub(super) fn draw(
    layout: &Layout,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    state: &mut UiState,
    tool: ToolMode,
    actions: &mut UiActions,
    portals: Option<(&drawers::FixtureChoices, [usize; 2])>,
) -> f32 {
    let selected = tool == ToolMode::Select;
    let selected_blocks = selected.then(|| state.active_draft.selected_blocks()).flatten();
    if tool == ToolMode::BuildBlocks || selected_blocks.is_some() {
        let bounds = layout.context(118.0);
        super::blocks::draw(layout, ctx, tex, assets, state, selected_blocks, actions, bounds);
        return bounds.bottom();
    }
    let walls = if selected { state.active_draft.selected_heights() } else { None };
    let selected_roof = selected && state.active_draft.selected_roof().is_some();
    if selected_roof || tool == ToolMode::BuildRoof {
        return roof_options::draw(layout, ctx, tex, assets, state, selected_roof, actions);
    }
    let stairs = selected.then(|| state.active_draft.selected_stairs()).flatten();
    let show = walls.is_some() || stairs.is_some() || matches!(
        tool,
        ToolMode::BuildCustomRoom
            | ToolMode::BuildCustomWall
            | ToolMode::BuildStairs
            | ToolMode::BuildPortal
    );
    if !show {
        return layout.tools().bottom();
    }

    let h = if tool == ToolMode::BuildCustomRoom { 76.0 } else { 48.0 };
    let bounds = layout.context(h);
    layout.area(ctx, "building3_tool_context", bounds, 4.0, |ui| {
        if tool == ToolMode::BuildStairs || stairs.is_some() {
            let path = format!("{BD3}/stairs_tool_context/images/tool-context-linework.png");
            skin::picture(ui, tex, assets, &path, ui.max_rect());
        }
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        //上下文栏正文与按钮统一用 14 号字体，避免长文案挤压或截断同排提示。
        ui.style_mut().text_styles.insert(egui::TextStyle::Body, crate::ui_game_skin::blueprint_font(14.0));
        ui.horizontal(|ui| {
            match tool {
                ToolMode::Select if walls.is_some() => {
                    let (lo, hi) = walls.unwrap();
                    let n = state.active_draft.wall_count();
                    let label = if n == 0 { "整圈墙".to_owned() } else { format!("已选 {n} 段") };
                    let height = if hi == lo { lo.to_string() } else { format!("{lo}–{hi}") };
                    ui.colored_label(PAPER_BORDER, format!("{label}  ·  高 {height} 格"));
                    for (label, delta) in [("降低", -1), ("升高", 1)] {
                        //所有选中墙段均已到 1 格最低高度时禁用降低按钮。
                        let button = ui.add_enabled_ui(delta > 0 || hi > 1, |ui| {
                            paper_btn(ui, label, false, Vec2::new(46.0, 24.0))
                        }).inner.on_disabled_hover_text("至少保留一格墙高");
                        if button.clicked() {
                            actions.change_wall_height = delta;
                            actions.sfx.push(crate::audio::SfxKind::BuildDrag);
                        }
                    }
                    ui.add(egui::Label::new(if n > 0 { "拖箭头调高，双击选整圈" } else { "带动上层和屋顶" }).truncate());
                }
                ToolMode::BuildCustomRoom | ToolMode::BuildCustomWall => {
                    ui.colored_label(PAPER_BORDER, "墙高");
                    for h in assets.building.wall_heights {
                        if paper_btn(ui, &format!("{h}格"), state.custom_build.wall_height == h, Vec2::new(38.0, 24.0)).clicked() {
                            state.custom_build.wall_height = h;
                            actions.sfx.push(crate::audio::SfxKind::BuildButton);
                        }
                    }
                }
                ToolMode::Select if stairs.is_some() => {
                    use sh_assets::building_template::stairs::StairStyle;
                    let shape = stairs.unwrap();
                    let mut hollow = shape.style == StairStyle::Free;
                    if crate::ui_game_skin::checkbox(ui, tex, assets, "镂空", &mut hollow).changed() {
                        actions.hollow_stairs = Some(hollow);
                        actions.sfx.push(crate::audio::SfxKind::BuildCheckbox);
                    }
                    ui.separator();
                    let height = shape.depth().min(shape.height + 1);
                    let width = (shape.max - shape.min).element_sum() - shape.depth();
                    ui.colored_label(PAPER_BORDER, format!("宽 {width} 格  ·  深 {} 格  ·  高 {height} 格", shape.depth()));
                    ui.add(egui::Label::new("蓝箭头调高，紫箭头伸缩").truncate());
                }
                ToolMode::BuildStairs => {
                    if crate::ui_game_skin::checkbox(ui, tex, assets, "镂空", &mut state.active_draft.stairs_hollow).changed() {
                        actions.sfx.push(crate::audio::SfxKind::BuildCheckbox);
                    }
                    ui.separator();
                    ui.add(egui::Label::new(format!("墙侧自动定高，{}", layout.settings.rotation_hint())).truncate());
                }
                ToolMode::BuildPortal => {
                    let (choices, indices) = portals.expect("门窗工具需要当前城镇的配件目录");
                    let draft = &state.active_draft;
                    let cur_name = assets.catalog.get(&draft.portal_uri)
                        .map_or(draft.portal_uri.as_str(), |entry| entry.display_name.as_str());
                    let quality = draft.fixture_quality.filter(|q| *q > 1);
                    let title = if let Some(q) = quality {
                        format!("{} · {}", cur_name, sh_sim::storage::ItemQuality::from_u8(q).label())
                    } else { cur_name.to_string() };
                    ui.add_sized(Vec2::new(173.0, 24.0), egui::Label::new(title).selectable(false).truncate());
                    ui.separator();
                    for (i, index) in indices.into_iter().enumerate() {
                        let item = &assets.catalog.entries[index];
                        let choice = choices.portal_choice(item);
                        let selected = state.active_draft.portal_uri == item.uri
                            && choice.is_some_and(|q| q.filter(|v| *v > 1) == quality);
                        let button = ui.add_enabled_ui(choice.is_some(), |ui| {
                            paper_btn(ui, if i == 0 { "常用门" } else { "常用窗" }, selected, Vec2::new(62.0, 24.0))
                        }).inner.on_hover_text(&item.display_name).on_disabled_hover_text(
                            format!("{} · 本城没有成品或能够制作它的工匠", item.display_name));
                        if button.clicked() && let Some(quality) = choice {
                            drawers::pick_portal(state, i as u8, item, quality);
                            actions.sfx.push(crate::audio::SfxKind::BuildButton);
                        }
                    }
                    let tab = state.active_draft.portal_tab;
                    let drawer = BuildDrawer::Fixtures(tab);
                    let open = state.custom_build.drawers.contains(&drawer);
                    let text = if tab == 0 { "门列表" } else { "窗列表" };
                    if paper_btn(ui, text, open, Vec2::new(74.0, 24.0)).clicked() {
                        if open { state.custom_build.close_drawer(drawer); }
                        else { state.custom_build.open_drawer(drawer); }
                        actions.sfx.push(drawer.sound());
                    }
                }
                _ => {}
            }
        });
        if tool == ToolMode::BuildCustomRoom {
            ui.horizontal(|ui| {
                let cfg = &mut state.custom_build;
                for (label, value, tip) in [
                    ("扩建", &mut cfg.fuse_room, "与接触的同层房间合并并去掉隔墙"),
                    ("自动封顶", &mut cfg.with_roof, "在新房间上方生成屋顶"),
                    ("自动开正门", &mut cfg.with_door, "为新房间放置正门"),
                ] {
                    if crate::ui_game_skin::checkbox(ui, tex, assets, label, value).on_hover_text(tip).changed() {
                        actions.sfx.push(crate::audio::SfxKind::BuildCheckbox);
                    }
                }
            });
        }
    });
    bounds.bottom()
}
