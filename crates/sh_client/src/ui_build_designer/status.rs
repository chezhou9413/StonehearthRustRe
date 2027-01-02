use sh_assets::i18n as lang;
use super::*;

mod costs;
mod crew;
mod fixtures;
mod ground;
mod restock;
mod shortages;
pub(crate) use crew::{ground_summary, paused_summary};
pub(crate) use shortages::SiteBill;

//工地从底栏或设计器打开时共用同一个筛选和滚动目标。
fn site_cost_id(owner: u8, id: u32) -> egui::Id {
    egui::Id::new(("building3_site_costs", owner, id))
}

//编辑时保留本地输入，回车或失焦才提交，按 Esc 还原原名。
fn edit_name(ui: &mut egui::Ui, name: Rect, ink: Color32, site: Option<&sh_sim::ConstructionSite>,
             state: &mut UiState, actions: &mut UiActions) {
    let id = site.map(|s| s.id);
    let current = site.map_or_else(|| state.active_draft.template_name.clone(), |s| s.name.clone());
    let mut text = state.custom_build.name_edit.take().filter(|(target, _)| *target == id)
        .map_or_else(|| current.clone(), |(_, text)| text);
    skin::region(ui, name, |ui| {
        ui.visuals_mut().override_text_color = Some(ink);
        let response = ui.add_sized(name.size(), egui::TextEdit::singleline(&mut text)
            .id_salt(("building_name", id)).char_limit(28)
            .font(crate::ui_game_skin::blueprint_font(17.0)).text_color(ink).frame(false).hint_text(lang::tr("ui.build_designer.building_name")));
        if response.has_focus() {
            state.custom_build.name_edit = Some((id, text));
        } else if response.lost_focus() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            let name = text.trim();
            if name.is_empty() || name == current { return; }
            if let Some(site_id) = id {
                actions.player_commands.push(PlayerCommand::RenameBuilding { site_id, name: name.into() });
            } else {
                state.active_draft.rename(name);
            }
        }
    });
}

//只从明细区裁去多余的纸面，保留顶部图案和底边。
fn background(ui: &egui::Ui, tex: &mut UiTextures, assets: &AssetDatabase, r: Rect, expanded: bool) {
    let panel = if expanded { "build_panel_expanded" } else { "build_panel" };
    let path = format!("{BD3}/building_status/images/{panel}.png");
    let Some(image) = tex.get_or_load_icon(ui.ctx(), assets, &path) else { return; };
    let size = image.size_vec2();
    let full = r.width() * size.y / size.x;
    let uv = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    if !expanded || full <= r.height() + 0.5 {
        ui.painter().image(image.id(), r, uv, Color32::WHITE);
        return;
    }
    let cut = r.bottom() - 16.0;
    let top = r.with_max_y(cut);
    ui.painter().image(image.id(), top, uv.with_max_y(top.height() / full), Color32::WHITE);
    ui.painter().image(image.id(), r.with_min_y(cut), uv.with_min_y(1.0 - 16.0 / full), Color32::WHITE);
}

//上半张纸容纳名称、建造动作和当前状态，下半张纸单列剩余费用。
pub(super) fn draw(
    layout: &Layout, panels: &Panels, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    owner: u8, selected_site: Option<&sh_sim::ConstructionSite>, auto_queue: bool, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions,
    materials: &crate::ui_build_templates::MaterialStock,
) {
    //即时放置不执行开工流程。编辑已落地的图纸仍按正常规则开工。
    let remodel = state.site_edit.as_ref().filter(|_| selected_site.is_none() && *tool != ToolMode::PlaceTemplate)
        .and_then(|edit| Some((world.building(edit.id)?, edit.remodel.as_ref()?)));
    let free_build = selected_site.map_or_else(
        || remodel.map_or_else(|| state.dev_god_mode && (state.site_edit.is_none() || *tool == ToolMode::PlaceTemplate), |(s, _)| s.free_build),
        |site| site.free_build,
    );
    let order_tip = if free_build {
        lang::tr("ui.build_designer.don_t_have_prepare_materials")
    } else if auto_queue {
        lang::tr("ui.build_designer.will_informed_when_queue_closed")
    } else {
        lang::tr("ui.build_designer.auto_down_orders_closed_missing")
    };
    let showing = state.draft_preview.as_ref().unwrap_or(&state.active_draft);
    let template = if *tool == ToolMode::PlaceTemplate {
        state.selected_blueprint(assets).map(|(_, _, bp)| bp)
    } else { None };
    let conflicts = template.map_or(&[][..], |bp| bp.meta.fixture_conflicts.as_slice());
    let has_conflicts = !conflicts.is_empty();

    //收起明细时只计件数。展开后按品种合并，零号列是普通或未限定品质的需求。
    let expanded = panels.costs;
    let total_fixtures;
    let mut grouped: BTreeMap<&str, [u32; 5]> = BTreeMap::new();
    let supply = selected_site.map(|site| world.site_materials(site)).unwrap_or_else(|| {
        sh_sim::work_supplies::SiteMaterials::new(vec![0; world.resources.building_materials().len()])
    });
    let mut unpaid = supply.unpaid();
    let mut removed = 0;
    if let Some(site) = selected_site {
        total_fixtures = world.pending_fixtures(site, expanded.then_some(&mut grouped));
    } else {
        let fixtures = if let Some(bp) = template {
            unpaid[..bp.material_voxels.len()].copy_from_slice(&bp.material_voxels);
            &bp.fixtures
        } else {
            for voxel in showing.voxels.values() { unpaid[voxel.mat.slot()] += 1; }
            if let Some((old, _)) = remodel {
                for v in &old.voxels {
                    if showing.voxels.get(&v.world_cell).is_some_and(|new| new.mat == v.mat && new.kind == v.kind) {
                        unpaid[v.mat.slot()] -= 1;
                    } else { removed += 1; }
                }
            }
            &showing.fixtures
        };
        let mut pending = 0;
        for (index, f) in fixtures.iter().enumerate() {
            if state.skip_template_conflicts && conflicts.binary_search(&index).is_ok() { continue; }
            if remodel.is_some_and(|(_, r)| r.installed.get(&f.local_pos) == Some(&f.uri)) { continue; }
            pending += 1;
            if expanded {
                let grade = sh_sim::FixtureSupply::quality_slot(f.quality);
                grouped.entry(world.fixture_group(&f.uri)).or_default()[grade] += 1;
            }
        }
        total_fixtures = pending;
    }
    let remodel_counts = remodel.map(|(s, _)| (s.id, removed, unpaid.iter().sum::<u32>()));
    let fixture_list: Vec<_> = grouped.into_iter().map(|(uri, needs)| (uri.to_owned(), needs)).collect();
    let template_name = template.map(|bp| bp.display_name.clone());
    let template_sunk = template.filter(|bp| !bp.voxels.is_empty())
        .map(|bp| state.template_sunk.unwrap_or(bp.sunk_floor && !state.template_on_floor));
    //先按可用余料抵扣格数，面板和工人使用同一份可领库存。
    let stock_owner = selected_site.map_or(owner, |s| s.owner);
    //同名模板可以来自不同王国或不同的自建文件，造价单跟随实际选中的那一份。
    let cost_target = selected_site.map_or_else(|| egui::Id::new((state.site_edit.as_ref().map(|s| s.id),
        template.map(|bp| (&bp.id, &bp.meta.required_kingdom, &bp.meta.mod_name, bp.meta.is_custom)), stock_owner)),
        |site| site_cost_id(site.owner, site.id));
    let (stock, salvage) = (&materials.units, &materials.salvage);
    let needs = world.resources.building_costs_after(&unpaid, if free_build { &[] } else { salvage });
    let has_cost = |i: usize| unpaid[i] > 0 || supply.remaining[i] > 0;
    let any_material_cost = (0..unpaid.len()).any(has_cost);
    let reset_filter = free_build || (!any_material_cost && total_fixtures == 0 && state.draft_preview.is_none());
    let mut filter = costs::CostFilterState::sync(ctx, cost_target, reset_filter);
    //已被领走的材料仍可在明细中查看，余料只显示本建筑实际能抵扣的部分。
    let detail = |i: usize| {
        let mut tip = String::new();
        if supply.collecting[i] > 0 { tip.push_str(&lang::trf("ui.build_designer.scheduled_pick_up_blocks", &[format_args!("{}", supply.collecting[i])])); }
        if supply.held[i] > 0 { tip.push_str(&lang::trf("ui.build_designer.worker_s_handheld_blocks", &[format_args!("{}", supply.held[i])])); }
        let offset = unpaid[i].min(salvage[i]);
        if offset > 0 { tip.push_str(&lang::trf("ui.build_designer.offset_balance_blocks", &[format_args!("{offset}")])); }
        tip
    };
    let mats: Vec<_> = world.resources.building_materials().map(|mat| {
        let i = mat.slot();
        let resource = world.resources.building_resource(mat);
        (resource.icon.as_str(), resource.name.as_str(), needs[i], stock[i])
    }).collect();
    let issue = if *tool == ToolMode::PlaceTemplate { None } else {
        selected_site.map_or_else(|| state.active_draft.unsupported.first(), |s| s.unreachable_cells.first()).copied()
    };
    let can_edit = selected_site.filter(|s| s.owner == owner && s.editable() && (state.site_edit.is_none() || state.revising_site(s.id)));
    let revising = state.site_edit.is_some() && selected_site.is_none() && *tool != ToolMode::PlaceTemplate;
    let blocked = state.active_draft.has_fixture_conflicts();
    let can_plan = selected_site.is_none() && !revising && !blocked && *tool != ToolMode::PlaceTemplate
        && !state.active_draft.is_empty() && issue.is_none();
    let ink = Color32::from_rgb(47, 55, 57);
    layout.status_area(ctx, panels, |ui| {
        let r = ui.max_rect();
        background(ui, tex, assets, r, expanded);
        let block = |x, y, w, h| Rect::from_min_size(r.min + egui::vec2(x, y), Vec2::new(w, h));
        //蓝图和开工操作并排，左侧两行留给名称和当前施工状态。
        let plan = block(181.0, 11.0, 97.0, 32.0);
        let paired = can_plan || can_edit.is_some() || has_conflicts;
        let name = block(24.0, 5.0, if paired { 152.0 } else { 252.0 }, 27.0);
        if let Some(site) = selected_site.filter(|s| s.owner != owner || s.phase == ConstructionPhase::Demolishing) {
            state.custom_build.name_edit = None;
            super::line(ui, name, &site.name, 17.0, ink);
        } else if let Some(title) = template_name.as_deref() {
            state.custom_build.name_edit = None;
            super::line(ui, name, title, 17.0, ink);
        } else {
            edit_name(ui, name, ink, selected_site, state, actions);
        }
        skin::region(ui, block(283.0, 11.0, 104.0, 32.0), |ui| {
            let size = Vec2::new(104.0, 32.0);
            if let Some(site) = selected_site {
                let (icon, label) = match site.phase {
                    ConstructionPhase::Designing => (ToolIcon::Build, lang::tr("ui.build_designer.start_building")),
                    ConstructionPhase::Demolishing => (ToolIcon::Delete, lang::tr("ui.build_designer.dismantling")),
                    ConstructionPhase::Completed => (ToolIcon::Check, lang::tr("ui.build_designer.completed")),
                    ConstructionPhase::Paused => (ToolIcon::Resume, lang::tr("ui.build_designer.resume_construction")),
                    _ => (ToolIcon::Pause, lang::tr("ui.build_designer.pause_construction")),
                };
                let enabled = site.owner == owner && !matches!(site.phase, ConstructionPhase::Demolishing | ConstructionPhase::Completed);
                let button = ui.add_enabled_ui(enabled, |ui| icon.labeled(ui, tex, label, enabled, size)).inner;
                let button = match site.phase {
                    ConstructionPhase::Designing => button.on_hover_text(order_tip),
                    ConstructionPhase::Paused => button.on_hover_text(crew::resume_tip(site)),
                    ConstructionPhase::Clearing => button.on_hover_text(lang::tr("ui.build_designer.suspended_removal_bulk_cargo_excavation")),
                    _ => button,
                };
                if button.clicked() {
                    if site.phase == ConstructionPhase::Designing {
                        actions.start_blueprint = Some(site.id);
                    } else {
                        actions.sfx.push(crate::audio::SfxKind::BuildButton);
                        actions.toggle_construction(site.id);
                    }
                }
            } else if let Some(sunk) = template_sunk {
                let (icon, label) = if sunk { (ToolIcon::Up, lang::tr("ui.build_designer.raise_foundation")) }
                    else { (ToolIcon::Down, lang::tr("ui.build_designer.lower_foundation")) };
                let button = icon.labeled(ui, tex, label, false, size);
                if layout.triggered(button, BuildKey::Foundation(!sunk)) {
                    state.template_sunk = Some(!sunk);
                    actions.sfx.push(crate::audio::SfxKind::BuildRotate);
                }
            } else {
                let can_build = !blocked && !state.active_draft.is_empty() && *tool != ToolMode::PlaceTemplate;
                let label = if *tool == ToolMode::PlaceTemplate { lang::tr("ui.build_designer.organisation") }
                    else if remodel_counts.is_some() { lang::tr("ui.build_designer.start_remodel") }
                    else { lang::tr("ui.build_designer.start_building") };
                if ui.add_enabled_ui(can_build, |ui| ToolIcon::Build.labeled(ui, tex, label, can_build, size)).inner
                    .on_hover_text(order_tip).clicked() {
                    if let Some((id, removed, added)) = remodel_counts {
                        state.build_confirmation = Some(BuildConfirmation::Remodel {
                            id, revision: state.active_draft.revision, removed, added, fixtures: total_fixtures,
                        });
                    } else {
                        actions.commit_build_draft = true;
                        *tool = ToolMode::Select;
                    }
                }
            }
        });
        let now = ctx.input(|i| i.time);
        let receipt = state.custom_build.restock_notice.as_ref().filter(|(id, until, _)|
            now < *until && selected_site.is_some_and(|s| s.id == *id));
        let notice = state.custom_build.notice.as_ref().filter(|(until, _)| now < *until);
        let team = selected_site.filter(|s| s.owner == owner && issue.is_none())
            .and_then(|site| crew::Team::assigned(world, site, state.custom_build.last_worker));
        let work_help = selected_site.filter(|s| s.owner == owner && issue.is_none() && team.is_none())
            .and_then(|site| crew::work_help(world, site));
        //按草图和牧场的变化重算，避免每帧逐格检查整栋建筑。
        let pasture = if *tool == ToolMode::PlaceTemplate {
            state.template_pasture && state.blueprint_problem.is_none()
        } else if selected_site.is_none() && !world.pasture_zones.is_empty() && state.active_draft.feedback.is_none() {
            let draft = &state.active_draft;
            let key = (draft.revision, draft.voxels.len(), world.pasture_zones.len(), world.pasture_zones.last().map(|p| p.id));
            let id = egui::Id::new(("pasture_overlap", owner));
            ctx.data_mut(|data| {
                let entry = data.get_temp_mut_or_default::<((u64, usize, usize, Option<u32>), bool)>(id);
                if entry.0 != key { *entry = (key, world.building_in_pasture(owner, draft.voxels.keys().copied())); }
                entry.1
            })
        } else { false };
        let info = if let Some((_, message)) = notice {
            message.clone()
        } else if let Some((_, _, message)) = receipt {
            message.clone()
        } else if let Some(site) = selected_site {
            if site.phase == ConstructionPhase::Paused {
                crew::paused_summary(world, site)
            } else if let Some(status) = site.closing_status() {
                let (scaffolds, ladders) = site.active_support_counts();
                if issue.is_some() { lang::trf("ui.build_designer.location", &[format_args!("{status}"), format_args!("{}", site.unreachable_cells.len())]) }
                else if site.debris_settling() { status.to_owned() }
                else if site.phase == ConstructionPhase::Demolishing && scaffolds + ladders == 0 {
                    lang::trf("ui.build_designer.shang_yu_blocks", &[format_args!("{status}"), format_args!("{}", site.voxels.len())])
                }
                else { lang::trf("ui.build_designer.arsenal_blocks_ladder_section", &[format_args!("{status}"), format_args!("{scaffolds}"), format_args!("{ladders}")]) }
            } else if let Some(help) = work_help {
                help.title.to_owned()
            } else if let Some(ref reason) = site.missing_reason {
                reason.clone()
            } else if site.phase == ConstructionPhase::Clearing {
                ground_summary(world, site)
            } else if site.voxels.is_empty() {
                lang::trf("ui.build_designer.spare_parts_2", &[format_args!("{}", site.phase.label()),
                            format_args!("{}", site.placed_fixture_count()),
                            format_args!("{}", site.fixtures.len())])
            } else {
                lang::trf("ui.build_designer.diamonds_spare_parts", &[format_args!("{}", site.phase.label()),
                            format_args!("{}", site.placed_voxel_count()),
                            format_args!("{}", site.voxels.len()),
                            format_args!("{}", site.placed_fixture_count()),
                            format_args!("{}", site.fixtures.len())])
            }
        } else if pasture {
            lang::tr("sim.blueprint_site.pasture_warning").to_owned()
        } else if *tool == ToolMode::PlaceTemplate {
            state.blueprint_problem.clone().unwrap_or_else(|| {
                if state.template_adjusted { return lang::tr("ui.build_designer.blocked_click_preview_location").into(); }
                if template_sunk.is_none() {
                    return lang::trf("ui.build_designer.click_place_fitting", &[format_args!("{}", layout.settings.rotation_hint())]);
                }
                let height = if template_sunk == Some(true) { lang::tr("ui.build_designer.take_down") } else { lang::tr("ui.build_designer.above_surface") };
                format!("{height} · {}", layout.settings.rotation_hint())
            })
        } else if blocked {
            lang::tr("ui.build_designer.resolve_conflicts").into()
        } else {
            state.active_draft.feedback.clone().unwrap_or_else(|| {
                tool.tip().map_or(lang::tr("ui.build_designer.select_template_draw_sketches_bottom"), |(title, _)| title).into()
            })
        };
        let info_width = if revising { 127.0 }
            else if paired { 152.0 }
            else if issue.is_some() || team.is_some() || work_help.is_some() { 174.0 } else { 254.0 };
        let info_rect = block(24.0, 32.0, info_width, 21.0);
        let info_ink = if blocked || pasture || issue.is_some() || work_help.is_some() || revising && state.active_draft.feedback.is_some() {
            Color32::from_rgb(161, 42, 21)
        } else { ink };
        super::list_text(ui, info_rect, &info, 13.0, info_ink);
        let clearing = selected_site.filter(|s| s.owner == owner && s.work_phase() == ConstructionPhase::Clearing);
        let tracking = selected_site.filter(|s| s.owner == owner && s.can_restock()
            && clearing.is_none() && !s.fixtures.is_empty());
        let sense = if tracking.is_some() || clearing.is_some() { Sense::click() } else { Sense::hover() };
        let status = ui.interact(info_rect, ui.id().with("status_tip"), sense).on_hover_ui(|ui| {
            ui.label(&info);
            if let Some(help) = work_help { ui.label(help.tip); }
            if let Some(site) = tracking { fixtures::summary(ui, world, site); }
            if let Some(site) = clearing { ground::hint(ui, world, site); }
            if *tool == ToolMode::BuildFixture || (*tool == ToolMode::Select && selected_site.is_none()
                && state.active_draft.selection_count() > 0) {
                ui.label(layout.settings.rotation_hint());
            }
        });
        let status = if sense.senses_click() { status.on_hover_cursor(egui::CursorIcon::PointingHand) } else { status };
        if status.clicked() && let Some(site) = clearing {
            actions.clicked_ui = true;
            if let Some((pos, text)) = ground::next(ctx, world, site) {
                actions.focus_pos = Some(pos);
                actions.sfx.push(crate::audio::SfxKind::BuildSelect);
                state.custom_build.notice = Some((ctx.input(|i| i.time) + 2.0, text));
            }
        } else if status.clicked() && let Some(site) = tracking {
            actions.clicked_ui = true;
            if let Some(pos) = fixtures::next(ctx, world, site) {
                actions.focus_pos = Some(pos);
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
            } else {
                state.custom_build.notice = Some((ctx.input(|i| i.time) + 2.0, lang::tr("ui.build_designer.spare_parts_fitted_transported").to_owned()));
            }
        }
        if revising {
            skin::region(ui, block(154.0, 32.0, 124.0, 23.0), |ui| {
                ui.horizontal(|ui| {
                    if remodel_counts.is_none() && ui.add_enabled_ui(!state.active_draft.is_empty(), |ui| {
                        paper_btn(ui, lang::tr("ui.build_designer.apply_changes"), true, Vec2::new(72.0, 22.0))
                    }).inner.on_hover_text(lang::tr("ui.build_designer.update_original_site_blueprint_work")).clicked() {
                        actions.site_edit = Some(crate::ui_build::SiteEditAction::Plan);
                    }
                    if paper_btn(ui, lang::tr("ui.build_designer.abandon"), false, Vec2::new(44.0, 22.0)).clicked() {
                        state.build_confirmation = Some(BuildConfirmation::CancelEdit);
                    }
                });
            });
            if let Some(cell) = issue {
                skin::region(ui, block(286.0, 43.0, 92.0, 19.0), |ui| {
                    if paper_btn(ui, lang::tr("ui.build_designer.locate_obstruction"), false, Vec2::new(92.0, 19.0)).clicked() {
                        actions.focus_pos = Some(cell.as_vec3() + glam::Vec3::splat(0.5));
                    }
                });
            }
        } else if has_conflicts {
            skin::region(ui, plan, |ui| {
                let skip = state.skip_template_conflicts;
                let (icon, label) = if skip { (ToolIcon::Undo, lang::tr("ui.build_designer.restore_fixtures")) }
                    else { (ToolIcon::Clear, lang::tr("ui.build_designer.skip_conflicts")) };
                if icon.labeled(ui, tex, label, skip, plan.size()).on_hover_ui(|ui| {
                    if let Some((_, _, bp)) = state.selected_blueprint(assets) { fixtures::conflicts(ui, world, bp); }
                }).clicked() {
                    state.skip_template_conflicts = !skip;
                    actions.clicked_ui = true;
                    actions.sfx.push(crate::audio::SfxKind::BuildButton);
                }
            });
        } else if can_plan {
            skin::region(ui, plan, |ui| {
                if ToolIcon::Templates.labeled(ui, tex, lang::tr("ui.build_designer.place_blueprints"), false, plan.size())
                    .on_hover_text(lang::tr("ui.build_designer.retain_design_original_location_continue")).clicked() {
                    actions.site_edit = Some(crate::ui_build::SiteEditAction::Plan);
                }
            });
        } else if let Some(site) = can_edit {
            skin::region(ui, plan, |ui| {
                let action = if state.site_edit.is_some() { lang::tr("ui.build_designer.back_change") }
                    else if site.phase == ConstructionPhase::Completed { lang::tr("ui.build_designer.remodel") }
                    else { lang::tr("ui.build_designer.edit_blueprint") };
                if ToolIcon::Templates.labeled(ui, tex, action, false, plan.size()).clicked() {
                    actions.site_edit = Some(crate::ui_build::SiteEditAction::Open(site.id));
                }
            });
        } else if let Some(cell) = issue {
            skin::region(ui, block(200.0, 32.0, 76.0, 21.0), |ui| {
                let button = paper_btn(ui, lang::tr("ui.build_designer.locate_obstruction"), false, Vec2::new(76.0, 21.0));
                if let Some(site) = selected_site {
                    if button.on_hover_text(state.custom_build.issue_tip(world, site)).clicked() {
                        state.custom_build.focus_issue(site, actions);
                    }
                } else if button.clicked() {
                    actions.focus_pos = Some(cell.as_vec3() + glam::Vec3::splat(0.5));
                    actions.sfx.push(crate::audio::SfxKind::BuildSelect);
                }
            });
        } else if let Some(team) = team {
            skin::region(ui, block(200.0, 32.0, 76.0, 21.0), |ui| {
                team.draw(ui, world, state, actions);
            });
        } else if let Some(help) = work_help {
            skin::region(ui, block(200.0, 32.0, 76.0, 21.0), |ui| help.draw(ui, state, tool, actions));
        }
        skin::picture(ui, tex, assets, ICON_COST, block(8.0, 62.0, 32.0, 32.0));
        let mut x = 43.0;
        //标题最多排四个建材，更多品种在悬停提示和展开的造价单中逐项显示。
        let compact = (BuildMaterial::CORE.len()..mats.len()).any(has_cost);
        let visible: Vec<_> = mats.iter().copied().enumerate().filter(|&(i, _)| {
            has_cost(i) || (!compact && i < BuildMaterial::CORE.len() && i != BuildMaterial::Clay.slot())
        }).collect();
        let step = if visible.len() >= 4 { 56.0 } else { 69.0 };
        let items = (mats.len(), (ICON_ITEMS, lang::tr("ui.build_designer.spare_parts"), total_fixtures, 0));
        for (row, &(i, (icon, label, n, count))) in visible.iter().chain([&items]).enumerate() {
            if visible.len() > 4 && i != mats.len() && row >= 3 {
                if row == 3 {
                    let badge = block(x, 63.0, 56.0, 31.0);
                    let tip = visible[3..].iter().map(|(_, (_, name, n, have))| {
                        lang::trf("ui.build_designer.yes_inventory_2", &[format_args!("{name}"), format_args!("{n}"), format_args!("{have}")])
                    }).collect::<Vec<_>>().join("\n");
                    let color = if !free_build && visible[3..].iter().any(|(_, (_, _, n, have))| have < n) {
                        Color32::from_rgb(161, 42, 21)
                    } else { ink };
                    super::line(ui, badge, &lang::trf("ui.build_designer.plant", &[format_args!("{}", visible.len() - 3)]), 14.0, color);
                    ui.interact(badge, ui.id().with("extra_cost"), Sense::hover()).on_hover_text(tip);
                    x += step;
                }
                continue;
            }
            let badge = block(x, 63.0, 56.0, 31.0);
            skin::picture(ui, tex, assets, icon, block(x, 67.0, 22.0, 22.0));
            let color = if !free_build && count < n && icon != ICON_ITEMS { Color32::from_rgb(161, 42, 21) } else { ink };
            let tip = if free_build { lang::trf("ui.build_designer.chart_usage_items", &[format_args!("{label}"), format_args!("{n}"), format_args!("{order_tip}")]) }
                else if icon == ICON_ITEMS { lang::trf("ui.build_designer.spare_parts_required_items", &[format_args!("{n}")]) }
                else { lang::trf("ui.build_designer.yes_inventory", &[format_args!("{label}"),
                    format_args!("{n}"),
                    format_args!("{count}"),
                    format_args!("{}", detail(i))]) };
            ui.painter().with_clip_rect(badge.intersect(ui.clip_rect())).text(badge.left_center() + egui::vec2(23.0, 0.0),
                Align2::LEFT_CENTER, n.to_string(), egui::FontId::proportional(if n > 999 { 11.0 } else { 14.0 }), color);
            ui.interact(badge, ui.id().with(("material_cost", i)), Sense::hover()).on_hover_text(tip);
            x += step;
        }
        let arrow = block(327.0, 61.0, 34.0, 35.0);
        let response = ui.interact(arrow, ui.id().with("cost"), Sense::click());
        let toggle = if expanded { ToolIcon::Up } else { ToolIcon::Down };
        toggle.paint_button(ui, tex, &response, expanded, true);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(lang::tr("ui.build_designer.expand_close_price_details")).clicked() {
            state.custom_build.toggle_drawer(BuildDrawer::Costs, tool);
            actions.sfx.push(BuildDrawer::Costs.sound());
        }
        if !expanded { return; }
        //造价明细和标题共用展开纸张，预留右侧纸边，避免文字覆盖地图。
        let list = block(10.0, 107.0, 346.0, r.height() - 107.0 - 16.0);
        let mut costs = costs::Costs {
            world, site: selected_site, owner: stock_owner, local: stock_owner == owner, free_build,
            preview: selected_site.is_none_or(|s| s.phase == ConstructionPhase::Designing && !s.free_build).then_some(auto_queue),
            material_units: world.resources.building_costs(&unpaid),
            scrolled: false,
        };
        //单个工地的明细需排除自身需求，草图与模板可共用城镇库存。
        let check_stock = !free_build && !fixture_list.is_empty();
        let site_stock = selected_site.filter(|_| check_stock)
            .map(|site| world.fixture_supply(stock_owner, Some(site.id)));
        let inventory = check_stock.then(|| site_stock.as_ref().unwrap_or_else(|| materials.fixtures()));
        let mut all_rows = Vec::new();
        for mat in world.resources.building_materials().filter(|mat| has_cost(mat.slot())) {
            all_rows.push(costs::CostEntry::Material(mat));
        }
        for (uri, needs) in &fixture_list {
            for grade_index in [1, 2, 3, 4, 0] {
                if needs[grade_index] == 0 { continue; }
                let (item, grade, stock, tip) = costs::Costs::fixture_stock(
                    world, inventory, uri, needs, grade_index, costs.preview.is_some(),
                );
                all_rows.push(costs::CostEntry::Fixture { uri, needs, grade_index, grade, item, stock, tip });
            }
        }
        if all_rows.is_empty() {
            skin::region(ui, list, |ui| {
                ui.visuals_mut().override_text_color = Some(ink);
                ui.label(lang::tr("ui.build_designer.additional_materials_accessories_required_time"));
            });
            return;
        }
        let total_rows = all_rows.len();
        let missing_count = all_rows.iter().filter(|entry| entry.is_missing(&mats, free_build)).count();
        let mut header = Rect::from_min_size(list.min, Vec2::new(list.width(), 24.0));
        if let Some(site) = selected_site.filter(|s| s.owner == owner && s.can_restock())
            && (missing_count > 0 || world.buildings.iter().any(|s| s.owner == owner && s.id != site.id
                && s.phase != ConstructionPhase::Paused && s.can_restock())) {
            let button = Rect::from_min_size(header.min + egui::vec2(0.0, 1.0), Vec2::new(72.0, 22.0));
            restock::draw(ui, button, world, site, state, actions);
            let supply = Rect::from_min_size(button.right_top() + egui::vec2(4.0, 0.0), Vec2::new(48.0, 22.0));
            restock::supply(ui, supply, world, site, state, actions);
            header = header.with_min_x(supply.right() + 5.0);
        }
        costs::draw_filter_bar(ui, ctx, header, ink, free_build, total_rows, missing_count, &mut filter, actions);
        let sep_y = header.bottom() + 2.5;
        ui.painter().line_segment(
            [egui::pos2(list.left(), sep_y), egui::pos2(list.right(), sep_y)],
            egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(47, 55, 57, 64)),
        );
        let visible_rows: Vec<_> = if filter.only_missing && !free_build {
            all_rows.iter().filter(|entry| entry.is_missing(&mats, free_build)).collect()
        } else {
            all_rows.iter().collect()
        };
        let body = list.with_min_y(header.bottom() + 5.0);
        skin::region(ui, body, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.visuals_mut().override_text_color = Some(ink);
            if visible_rows.is_empty() {
                costs::draw_empty_missing(ui, ctx, ink, total_rows, &mut filter, actions);
                return;
            }
            let rows = visible_rows.len();
            let h = costs::ROW_HEIGHT;
            let positions = visible_rows.iter().enumerate().map(|(i, entry)| entry.list_item(i));
            super::item_scroll(ui, "building3_costs", filter.list_id(), rows as f32 * h, h, positions, None)
                .show_viewport(ui, |ui, view| {
                    costs.scrolled = super::scrolled_since_press(ui, view.top());
                    ui.set_height(rows as f32 * h);
                    let first = (view.top() / h).floor() as usize;
                    let end = (view.bottom() / h).ceil() as usize;
                    ui.add_space(first as f32 * h);
                    for row in first..end.min(rows) {
                        let target = match visible_rows[row] {
                            costs::CostEntry::Material(mat) => {
                                let mat = *mat;
                                let (icon, label, need, stock) = mats[mat.slot()];
                                let item = world.resources.building_resource(mat).id;
                                costs.row(ui, tex, assets, Some(icon), label, None, stock, need, &detail(mat.slot()), Some(item), Some(mat))
                            }
                            costs::CostEntry::Fixture { uri, needs, grade_index, grade, item, stock, tip } => {
                                costs.fixture_row(ui, tex, assets, uri, *grade, *stock, needs[*grade_index], tip, *item)
                            }
                        };
                        match (target, selected_site) {
                            (Some(costs::CostAction::Workshop(target)), _) => {
                                state.inspect_cost(target);
                                actions.sfx.push(crate::audio::SfxKind::WorkshopHighlight);
                            }
                            (Some(costs::CostAction::Gather(mat)), Some(site)) => {
                                match world.nearest_building_harvest(site, mat) {
                                    Ok(node) => state.focus_harvest(node, tool, actions),
                                    Err(sh_sim::HarvestBlock::NoSource) => {
                                        crate::ui_menu::activate(crate::ui_menu::Command::Menu(crate::ui::StartSubMenu::Harvest), state, tool, actions);
                                        actions.clicked_ui = true;
                                    }
                                    Err(reason) => {
                                        let message = crate::ui_hud::harvest_issue(reason);
                                        state.custom_build.notice = Some((ctx.input(|i| i.time) + 4.0, message.into()));
                                        actions.sfx.push(crate::audio::SfxKind::BuildError);
                                        actions.clicked_ui = true;
                                    }
                                }
                            }
                            (Some(costs::CostAction::HarvestMenu), _) => {
                                crate::ui_menu::activate(crate::ui_menu::Command::Menu(crate::ui::StartSubMenu::Harvest), state, tool, actions);
                                actions.clicked_ui = true;
                            }
                            _ => {}
                        }
                    }
                });
        });
    });
}
