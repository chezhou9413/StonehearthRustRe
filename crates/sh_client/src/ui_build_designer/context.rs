use sh_assets::i18n::{self as lang, ExpectText as _};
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

    let facing = if tool == ToolMode::BuildCustomWall { Some(state.active_draft.wall_facing) }
        else if walls.is_some() { state.active_draft.wall_facing_selection() } else { None };
    let h = if tool == ToolMode::BuildCustomRoom || facing.is_some() { 76.0 } else { 48.0 };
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
                    let label = if n == 0 { lang::tr("ui.build_designer.whole_wall").to_owned() } else { lang::trf("ui.build_designer.selected_paragraph", &[format_args!("{n}")]) };
                    let height = if hi == lo { lo.to_string() } else { format!("{lo}–{hi}") };
                    ui.colored_label(PAPER_BORDER, lang::trf("ui.build_designer.high_blocks", &[format_args!("{label}"), format_args!("{height}")]));
                    for (label, delta) in [(lang::tr("ui.build_designer.lower"), -1), (lang::tr("ui.build_designer.raise"), 1)] {
                        //所有选中墙段均已到 1 格最低高度时禁用降低按钮。
                        let button = ui.add_enabled_ui(delta > 0 || hi > 1, |ui| {
                            paper_btn(ui, label, false, Vec2::new(46.0, 24.0))
                        }).inner.on_disabled_hover_text(lang::tr("ui.build_designer.keep_least_one_wall_high"));
                        if button.clicked() {
                            actions.change_wall_height = delta;
                            actions.sfx.push(crate::audio::SfxKind::BuildDrag);
                        }
                    }
                    ui.add(egui::Label::new(if n > 0 { lang::tr("ui.build_designer.pull_arrow_up_double_click") } else { lang::tr("ui.build_designer.push_top_floor_roof") }).truncate());
                }
                ToolMode::BuildCustomRoom | ToolMode::BuildCustomWall => {
                    ui.colored_label(PAPER_BORDER, lang::tr("ui.build_designer.wall_high"));
                    for h in assets.building.wall_heights {
                        if paper_btn(ui, &lang::trf("ui.build_designer.blocks", &[format_args!("{h}")]), state.custom_build.wall_height == h, Vec2::new(38.0, 24.0)).clicked() {
                            state.custom_build.wall_height = h;
                            actions.sfx.push(crate::audio::SfxKind::BuildButton);
                        }
                    }
                }
                ToolMode::Select if stairs.is_some() => {
                    use sh_assets::building_template::stairs::StairStyle;
                    let shape = stairs.unwrap();
                    let mut hollow = shape.style == StairStyle::Free;
                    if crate::ui_game_skin::checkbox(ui, tex, assets, lang::tr("ui.build_designer.quizumi"), &mut hollow).changed() {
                        actions.hollow_stairs = Some(hollow);
                        actions.sfx.push(crate::audio::SfxKind::BuildCheckbox);
                    }
                    ui.separator();
                    let height = shape.depth().min(shape.height + 1);
                    let width = (shape.max - shape.min).element_sum() - shape.depth();
                    ui.colored_label(PAPER_BORDER, lang::trf("ui.build_designer.kwang_blocks_deep_blocks_high", &[format_args!("{width}"), format_args!("{}", shape.depth()), format_args!("{height}")]));
                    ui.add(egui::Label::new(lang::tr("ui.build_designer.blue_arrows_up_purple_arrows")).truncate());
                }
                ToolMode::BuildStairs => {
                    if crate::ui_game_skin::checkbox(ui, tex, assets, lang::tr("ui.build_designer.quizumi"), &mut state.active_draft.stairs_hollow).changed() {
                        actions.sfx.push(crate::audio::SfxKind::BuildCheckbox);
                    }
                    ui.separator();
                    ui.add(egui::Label::new(lang::trf("ui.build_designer.wall_will_raised_automatically", &[format_args!("{}", layout.settings.rotation_hint())])).truncate());
                }
                ToolMode::BuildPortal => {
                    let (choices, indices) = portals.expect_text("ui.build_designer.door_window_tools_require_catalogue");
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
                            paper_btn(ui, if i == 0 { lang::tr("ui.build_designer.common_door") } else { lang::tr("ui.build_designer.common_windows") }, selected, Vec2::new(62.0, 24.0))
                        }).inner.on_hover_text(&item.display_name).on_disabled_hover_text(
                            lang::trf("ui.build_designer.finished_products_craftsmen_town_who", &[format_args!("{}", item.display_name)]));
                        if button.clicked() && let Some(quality) = choice {
                            drawers::pick_portal(state, i as u8, item, quality);
                            actions.sfx.push(crate::audio::SfxKind::BuildButton);
                        }
                    }
                    let tab = state.active_draft.portal_tab;
                    let drawer = BuildDrawer::Fixtures(tab);
                    let open = state.custom_build.drawers.contains(&drawer);
                    let text = if tab == 0 { lang::tr("ui.build_designer.door_list") } else { lang::tr("ui.build_designer.window_list") };
                    if paper_btn(ui, text, open, Vec2::new(74.0, 24.0)).clicked() {
                        if open { state.custom_build.close_drawer(drawer); }
                        else { state.custom_build.open_drawer(drawer); }
                        actions.sfx.push(drawer.sound());
                    }
                }
                _ => {}
            }
        });
        if let Some(current) = facing {
            use glam::IVec3;
            ui.horizontal(|ui| {
                ui.colored_label(PAPER_BORDER, lang::tr("ui.build_designer.wall_facing"));
                let directions = [(None, "ui.build_designer.wall_auto"), (Some(IVec3::NEG_Z), "ui.build_designer.north"),
                    (Some(IVec3::NEG_X), "ui.build_designer.east"), (Some(IVec3::Z), "ui.build_designer.south"),
                    (Some(IVec3::X), "ui.build_designer.west")];
                let next = current.map_or(IVec3::NEG_Z, |n| IVec3::new(n.z, 0, -n.x));
                for (value, key) in directions {
                    let button = paper_btn(ui, lang::tr(key), current == value, Vec2::new(53.0, 24.0))
                        .on_hover_text(lang::tr("ui.build_designer.determine_which_side_wall_hide"));
                    let clicked = if value == Some(next) { layout.triggered(button, BuildKey::CycleWall) } else { button.clicked() };
                    if clicked {
                        if selected { state.active_draft.set_wall_facing(value); }
                        else { state.active_draft.wall_facing = value; }
                        actions.sfx.push(crate::audio::SfxKind::BuildButton);
                    }
                }
            });
        }
        if tool == ToolMode::BuildCustomRoom {
            ui.horizontal(|ui| {
                let cfg = &mut state.custom_build;
                for (label, value, tip) in [
                    (lang::tr("ui.build_designer.extension"), &mut cfg.fuse_room, lang::tr("ui.build_designer.combining_contact_room_removing_wall")),
                    (lang::tr("ui.build_designer.autocap"), &mut cfg.with_roof, lang::tr("ui.build_designer.roof_above_new_room")),
                    (lang::tr("ui.build_designer.open_main_door_automatically"), &mut cfg.with_door, lang::tr("ui.build_designer.place_front_door_new_room")),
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
