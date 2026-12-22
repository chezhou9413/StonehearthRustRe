use sh_assets::i18n::{self as lang, ExpectText as _};
use super::*;
use crate::ui_build_designer::search::results;
use sh_sim::JobId;

//按城镇当前的职业与等级计算，查看其他王国的模板时也保留原要求。
fn restriction(bp: &CompiledBlueprint, world: &GameWorld, owner: u8, tier: u8, same_kingdom: bool) -> Option<String> {
    if !same_kingdom { return Some(lang::trf("ui.build_templates.limit_use", &[format_args!("{}", bp.meta.mod_name)])); }
    let needs_tier = tier < bp.meta.required_city_tier;
    let missing = bp.meta.required_job.as_deref().and_then(|uri| {
        let Some(job) = JobId::by_alias(&world.resources, uri) else {
            return Some(lang::trf("ui.build_templates.unregistered_occupation", &[format_args!("{uri}")]));
        };
        (!world.citizens.iter().any(|c| c.owner == owner && c.job == job)).then(|| job.label().to_owned())
    });
    let level = bp.meta.required_city_tier;
    match (needs_tier, missing) {
        (true, Some(job)) => Some(lang::trf("ui.build_templates.yes_level_town_level", &[format_args!("{level}"), format_args!("{job}")])),
        (true, None) => Some(lang::trf("ui.build_templates.yes_level_towns", &[format_args!("{level}")])),
        (false, Some(job)) => Some(lang::trf("ui.build_templates.yes", &[format_args!("{job}")])),
        (false, None) => None,
    }
}

//允许用空格组合建筑名、派系、文件编号、配件名和要求的品质。
fn matches_query(bp: &CompiledBlueprint, req: &Requirements, query: &str) -> bool {
    if query.is_empty() { return true; }
    let name = bp.display_name.to_lowercase();
    let source = bp.meta.mod_name.to_lowercase();
    let id = bp.id.to_lowercase();
    query.split_whitespace().all(|word| name.contains(word) || source.contains(word)
        || id.contains(word) || req.matches(word))
}

//先按来源与解锁条件选取候选，再用同一份库存独立估算每张模板。
fn templates<'a>(assets: &'a AssetDatabase, world: &GameWorld, owner: u8, state: &'a UiState,
                 kingdom: &str, tier: u8, query: &str, stock: &MaterialStock) -> Vec<TemplateRow<'a>> {
    let mut rows = Vec::new();
    let mut add = |preset, bp: &'a CompiledBlueprint, req: &'a Requirements, locked| {
        if !matches_query(bp, req, query) { return; }
        let material_missing = stock.missing(assets, bp);
        if state.custom_build.template_materials_ready && material_missing > 0 { return; }
        let fixture_missing = if req.lines.is_empty() { 0 } else { req.missing(stock.fixtures()) };
        if state.custom_build.template_fixtures_ready && fixture_missing > 0 { return; }
        rows.push(TemplateRow { preset, bp, req, locked, material_missing, fixture_missing });
    };
    if state.template_kingdom_filter != 2 {
        let saved = state.template_index.entries(assets, Some(&state.saved_templates));
        for (bp, req) in state.saved_templates.iter().zip(saved) {
            add(None, bp, req, None);
        }
    }
    if state.template_kingdom_filter != 1 {
        let presets = state.template_index.entries(assets, None);
        for (idx, (bp, req)) in assets.building_templates.iter().zip(presets).enumerate() {
            let same = bp.meta.required_kingdom.as_deref().is_none_or(|k| k == kingdom);
            if !same && state.template_kingdom_filter == 0 { continue; }
            let locked = if state.dev_god_mode { None } else { restriction(bp, world, owner, tier, same) };
            if locked.is_some() && state.template_kingdom_filter == 0 && !state.custom_build.show_locked_templates { continue; }
            add(Some(idx), bp, req, locked);
        }
    }
    let recent = &state.custom_build.recent_templates;
    let sort = state.custom_build.template_sort;
    rows.sort_by_cached_key(|r| {
        //排序键只按当前模式计算一次，避免比较时重复统计。
        let order = match sort {
            TemplateSortMode::Recent if !recent.is_empty() => {
                let key = template_key(r.bp);
                recent.iter().position(|k| *k == key).unwrap_or(usize::MAX)
            }
            TemplateSortMode::SmallFirst => (r.bp.size.x as usize).saturating_mul(r.bp.size.z as usize),
            TemplateSortMode::MaterialsFirst => assets
                .resources
                .building_costs(&r.bp.material_voxels)
                .into_iter()
                .map(|n| n as usize)
                .sum(),
            TemplateSortMode::ShortageFirst => r.material_missing as usize + r.fixture_missing as usize,
            _ => 0,
        };
        (order, r.bp.display_name.to_lowercase())
    });
    if sort == TemplateSortMode::AlphaDesc { rows.reverse(); }
    rows
}

//先安排行高固定的检索栏，只为滚动区域里可见的行绘制图标与交互。
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_template_list_panel(
    ui: &mut Ui, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
    world: &GameWorld, owner: u8, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions,
    stock: &MaterialStock,
) {
    let active_kingdom = world.player_kingdom(owner);
    let kingdom = world.kingdom_id(owner).expect_text("ui.build_templates.towns_established_royal_numbers");
    let city_tier = world.city_tier(owner);
    let panel = ui.available_rect_before_wrap();
    let header = panel.with_max_y(panel.top() + 26.0);
    let expanded = matches!(state.custom_build.expanded_drawer, Some(crate::ui_build::BuildDrawer::Templates));
    //标题、放大、排序和关闭各自使用精确矩形，放大态省略放大和关闭按钮。
    let close_rect = Rect::from_min_size(egui::pos2(header.right() - 26.0, header.top()), Vec2::splat(26.0));
    let sort_right = if expanded { header.right() } else { close_rect.left() - 4.0 };
    let sort_rect = Rect::from_min_size(egui::pos2(sort_right - 82.0, header.top()), Vec2::new(82.0, 26.0));
    let expand_rect = Rect::from_min_size(egui::pos2(sort_rect.left() - 4.0 - 54.0, header.top()), Vec2::new(54.0, 26.0));
    let title_rect = header.with_max_x(((if expanded { sort_rect } else { expand_rect }).left() - 6.0).max(header.left()));
    let mut sort_changed = false;
    skin::region(ui, sort_rect, |ui| {
        let sort = state.custom_build.template_sort;
        let mut tip = lang::trf("ui.build_templates.current_press_sort_click_switch", &[format_args!("{}", sort.label()), format_args!("{}", sort.next().label())]);
        if sort == TemplateSortMode::ShortageFirst || sort.next() == TemplateSortMode::ShortageFirst {
            tip.push_str(lang::tr("ui.build_templates.shortfall_based_total_number_pieces"));
        }
        if paper_btn(ui, sort.label(), false, sort_rect.size()).on_hover_text(tip).clicked() {
            state.custom_build.template_sort = sort.next();
            sort_changed = true;
            actions.sfx.push(crate::audio::SfxKind::BuildButton);
        }
    });
    if !expanded {
        skin::region(ui, expand_rect, |ui| {
            if paper_btn(ui, lang::tr("ui.build_templates.zoom"), false, expand_rect.size()).on_hover_text(lang::tr("ui.build_templates.multiple_columns_large_panels_view")).clicked() {
                state.custom_build.expanded_drawer = Some(crate::ui_build::BuildDrawer::Templates);
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
                actions.clicked_ui = true;
            }
        });
        skin::region(ui, close_rect, |ui| {
            if paper_btn(ui, "×", false, close_rect.size()).on_hover_text(lang::tr("ui.build_templates.close_template_list")).clicked() {
                state.custom_build.close_drawer(crate::ui_build::BuildDrawer::Templates);
                actions.sfx.push(crate::ui_build::BuildDrawer::Templates.sound());
            }
        });
    }
    let search = Rect::from_min_size(header.left_bottom() + egui::vec2(0.0, 4.0), Vec2::new(panel.width(), 28.0));
    let import = search.with_min_x(search.right() - 92.0);
    skin::region(ui, import, |ui| {
        if paper_btn(ui, lang::tr("ui.build_templates.import"), false, import.size())
            .on_hover_text(lang::tr("ui.build_templates.import_title")).clicked() {
            ctx.memory_mut(|m| m.stop_text_input());
            actions.import_templates = Some(crate::build_editor::import::ImportAction::Open);
            actions.clicked_ui = true;
            actions.sfx.push(crate::audio::SfxKind::BuildButton);
        }
    });
    let (search_id, step) = paper_search(ui, tex, assets, search.with_max_x(import.left() - 4.0), &mut state.template_search,
        lang::tr("ui.build_templates.search_templates_factions_accessories_quality"), ICON_SEARCH, crate::ui_build::BuildDrawer::Templates);
    let filters = Rect::from_min_size(search.left_bottom() + egui::vec2(0.0, 4.0), header.size());
    filters::draw(ui, filters, state, actions);
    let query = state.template_search.trim().to_lowercase();
    let rows = templates(assets, world, owner, state, kingdom, city_tier, &query, stock);
    let ready = state.custom_build.template_materials_ready;
    let fitted = state.custom_build.template_fixtures_ready;
    //筛选结束后再绘制标题，确保右侧模板数与当前结果一致。
    let title = lang::trf("ui.build_templates.building_templates_levels", &[format_args!("{}", world.kingdom_profile(owner).map_or(active_kingdom.short_label(), |k| k.name.as_str())),
                            format_args!("{}", city_tier),
                            format_args!("{}", rows.len())]);
    let compact = lang::trf("ui.build_templates.building_templates", &[format_args!("{}", rows.len())]);
    crate::ui_build_designer::list_text(ui, title_rect, if expanded { &title } else { &compact }, 16.0, Color32::WHITE);
    ui.interact(title_rect, ui.id().with("template_title"), egui::Sense::hover())
        .on_hover_text(title);
    let mut pick = None;
    let mut delete = None;
    let viewport = panel.with_min_y(panel.top() + LIST_HEADER);
    let mut list = ui.new_child(egui::UiBuilder::new().max_rect(viewport));
    list.set_clip_rect(viewport.intersect(ui.clip_rect()));
    if rows.is_empty() {
        results::clear(ctx, search_id);
        //空列表脱离滚动区，清空检索时重置筛选但保留排序和正在操作的建筑。
        let no_custom = state.template_kingdom_filter == 1 && state.saved_templates.is_empty() && query.is_empty();
        let filter_empty = !no_custom
            && (ready || fitted || !query.is_empty()
                || state.template_kingdom_filter != 0
                || (!state.dev_god_mode && !state.custom_build.show_locked_templates));
        let msg = if no_custom {
            lang::tr("ui.build_templates.custom_template_available_current_building")
        } else if ready && fitted {
            lang::tr("ui.build_templates.matching_template_full_building_materials")
        } else if fitted {
            lang::tr("ui.build_templates.fully_equipped_matching_template_close")
        } else if ready {
            lang::tr("ui.build_templates.templates_match_filter_structure_building")
        } else {
            lang::tr("ui.build_templates.matching_building_template")
        };
        let msg_rect = if filter_empty {
            Rect::from_min_size(viewport.min + egui::vec2(0.0, 6.0), Vec2::new(viewport.width(), 44.0))
        } else {
            viewport.with_min_y(viewport.top() + 6.0)
        };
        skin::region(&mut list, msg_rect, |ui| {
            ui.colored_label(Color32::WHITE, msg);
        });
        if filter_empty {
            let reset_rect = Rect::from_min_size(egui::pos2(viewport.left(), msg_rect.bottom() + 6.0), Vec2::new(96.0, 26.0));
            skin::region(&mut list, reset_rect, |ui| {
                if paper_btn(ui, lang::tr("ui.build_templates.clear_filters"), false, reset_rect.size())
                    .on_hover_text(lang::tr("ui.build_templates.empty_search_show_all_templates")).clicked() {
                    state.template_search.clear();
                    egui::TextEdit::store_state(ui.ctx(), search_id, Default::default());
                    state.template_kingdom_filter = 0;
                    state.custom_build.show_locked_templates = true;
                    state.custom_build.template_materials_ready = false;
                    state.custom_build.template_fixtures_ready = false;
                    actions.refresh_saved_templates = true;
                    actions.sfx.push(crate::audio::SfxKind::BuildButton);
                }
            });
        }
        return;
    }
    //仅筛选变更重置到首行，切换排序不触发重置以便保留当前模板可见。
    let filter = egui::Id::new((state.template_kingdom_filter, &query, ready, fitted,
        state.custom_build.show_locked_templates));
    let selected = rows.iter().position(|row| match row.preset {
        Some(i) => state.selected_template_idx == Some(i),
        None => state.selected_custom_template.as_deref() == Some(&row.bp.id),
    });
    //卡片、命中区和虚拟滚动使用同一组行列边界。
    let net = viewport.width() - ui.spacing().scroll.allocated_width();
    let grid = grid::Grid::new(net, viewport.height(), expanded, rows.len());
    //锁定的模板仍可查看要求。键盘浏览只经过可以选用的模板。
    let key = |i: usize| {
        let bp = rows[i].bp;
        egui::Id::new((&bp.id, bp.meta.is_custom, &bp.meta.required_kingdom, &bp.meta.mod_name))
    };
    let usable = (0..rows.len()).filter(|&i| rows[i].locked.is_none());
    let cursor = results::navigate(ctx, search_id, filter, usable.clone().map(key), step, grid.page_len(viewport.height()));
    let focus = cursor.index.and_then(|i| usable.clone().nth(i));
    let positions = (0..rows.len()).map(|i| {
        let (top, bottom) = grid.row(i);
        crate::ui_build_designer::ListItem::new(key(i), top, bottom, selected == Some(i))
            .browsing(focus.map(|at| at == i), cursor.moved)
    });
    let locate = selected.filter(|_| sort_changed).map(|i| {
        let (top, bottom) = grid.row(i);
        (top + bottom - viewport.height()) * 0.5
    });
    crate::ui_build_designer::list_scroll(&mut list, "building3_templates_scroll", filter,
        grid.height, grid.row_height, positions, locate)
        .show_viewport(&mut list, |ui, view| {
            ui.set_height(grid.height);
            let scrolled = crate::ui_build_designer::scrolled_since_press(ui, view.top());
            for index in grid.visible(view) {
                let row = &rows[index];
                let rect = grid.card(ui.max_rect().min, index);
                let (clicked, remove) = draw_template_card(ctx, ui, tex, assets, row, selected == Some(index),
                    rect, scrolled, stock, state.custom_build.template_sort);
                let focused = focus == Some(index);
                if focused { results::outline(ui, rect); }
                if remove && delete.is_none() { delete = Some(row.bp.id.clone()); }
                else if (clicked || (focused && cursor.accept)) && row.locked.is_none() && pick.is_none() {
                    pick = Some((row.preset, row.bp.id.clone(), template_key(row.bp)));
                }
            }
        });
    if state.build_confirmation.is_some() { return; }
    if let Some(id) = delete {
        state.build_confirmation = Some(crate::ui_build_designer::BuildConfirmation::DeleteTemplate(id));
        actions.small_click = true;
    } else if let Some((preset, id, key)) = pick {
        ctx.memory_mut(|m| m.stop_text_input());
        choose_template(state, tool, actions, assets, preset, id, key);
    }
}

//教学入口和模板卡片共用选用逻辑，关闭相关清单，清除上次放置的偏移提示。
pub(crate) fn choose_template(state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions,
                              assets: &AssetDatabase, preset: Option<usize>, id: String, key: String) {
    actions.clicked_ui = true;
    state.selected_template_idx = preset;
    state.selected_custom_template = preset.is_none().then_some(id);
    state.blueprint_problem = None;
    state.template_sunk = None;
    state.template_on_floor = false;
    state.template_adjusted = false;
    actions.clear_selection = true;
    state.custom_build.close_drawer(crate::ui_build::BuildDrawer::Templates);
    state.custom_build.close_drawer(crate::ui_build::BuildDrawer::Materials);
    let recent = &mut state.custom_build.recent_templates;
    recent.retain(|s| s != &key);
    recent.insert(0, key);
    recent.truncate(assets.vanilla.constants.recent_template_count);
    *tool = ToolMode::PlaceTemplate;
    actions.sfx.push(crate::audio::SfxKind::BuildButton);
}
