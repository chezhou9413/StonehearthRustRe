use sh_assets::i18n as lang;
use crate::audio::SfxKind;
use crate::ui::{ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{WindowPosition, game_window, hover_sound, selection_frame, tools::{self, ToolIcon}};
use crate::ui_hud::{item, skin};
use egui::{Align2, Color32, Context, Rect, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::{AssetDatabase, catalog::CatalogEntry, i18n::t_or};
use sh_sim::{GameWorld, JobId, ResolvedRecipe, installation::StockSelection, storage::ItemQuality};
use sh_sim::tutorial::IntroTutorial;

mod fences;

pub(crate) const WIDTH: f32 = 368.0;

//目录与快捷键共用同一个搜索框焦点。
pub(crate) fn placement_search_id() -> egui::Id {
    egui::Id::new("placement_search")
}

//放置目录筛选模式，默认仅看库存，切换后可浏览缺货的可制作配方。
#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
enum CatalogFilter {
    #[default]
    Stock,
    Craftable,
    Workbench(sh_sim::ResourceId),
}

//由工坊进入摆放时，先列出这道配方能使用的所有成品工位。
pub(crate) fn filter_workbenches(ctx: &Context, id: sh_sim::ResourceId) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("stonehearth_furniture_catalog_filter"), CatalogFilter::Workbench(id)));
}

//从任务进入库存时清除工位或缺货筛选，避免遮掉要放置的成品。
pub(crate) fn show_stock(ctx: &Context) {
    ctx.data_mut(|data| data.remove_temp::<CatalogFilter>(egui::Id::new("stonehearth_furniture_catalog_filter")));
}

//同一物品按品质分格。缺货条目可从搜索或「可制作」筛选进入工坊查看配方。
struct Slot<'a> {
    entry: &'a CatalogEntry,
    quality: ItemQuality,
    count: u32,
    slots: Option<(usize, usize)>,
    recipe: Option<&'a ResolvedRecipe>,
}

//按本城王国和工匠能力选择配方，默认浏览库存且未搜索时无需遍历工坊。
fn craft_links(world: &GameWorld, owner: u8) -> Vec<Option<&ResolvedRecipe>> {
    let mut links = vec![None; world.resources.len()];
    for job in JobId::crafters(&world.resources) {
        let (members, level) = world.job_staff_stats(owner, job);
        for rec in world.workshop_recipes(owner, job) {
            if rec.produced_units(rec.primary_item()) == 0 { continue; }
            let rank = (world.workshops[job.index()].paused_for(owner, false), members == 0 || level < rec.min_level, rec.min_level);
            let link = &mut links[rec.primary_item().0 as usize];
            if link.is_none_or(|(old, _)| rank < old) { *link = Some((rank, rec)); }
        }
    }
    links.into_iter().map(|link| link.map(|(_, recipe)| recipe)).collect()
}

//库存扣除预约。制作并放置可指定全新成品，不消耗已有的同款家具。
fn categories<'a>(
    world: &'a GameWorld, assets: &'a AssetDatabase, owner: u8, stock: &[[u32; 4]],
    query: &str, god: bool, filter: CatalogFilter, teach: bool, fences_only: bool,
    favorites: Option<&std::collections::BTreeSet<String>>, links: &[Option<&'a ResolvedRecipe>],
) -> Vec<(&'a str, String, Vec<Slot<'a>>)> {
    let bench = world.tutorial_bench();
    let craft = world.ace_enabled() && filter == CatalogFilter::Craftable;
    let recipes = world.resources.vanilla.as_ref().map(|v| &v.recipes);
    let mut groups: Vec<(&'a str, String, Vec<Slot<'a>>)> = Vec::new();
    let mut golems = None;
    let mut siege = None;
    for entry in &assets.catalog.entries {
        let Some(id) = entry.resource_id else { continue; };
        if favorites.is_some_and(|set| !set.contains(&entry.uri)) { continue; }
        if fences_only && !world.resources.get(id).meta.furniture.as_ref().is_some_and(|s| s.fence.is_some()) { continue; }
        if world.resources.get(id).meta.open_loot { continue; }
        if !god && world.resources.get(id).meta.furniture.as_ref().is_some_and(|f| f.hide_placement_ui) { continue; }
        let counts = stock[id.0 as usize];
        let empty = counts == [0; 4];
        if let CatalogFilter::Workbench(required) = filter
            && (empty || !sh_sim::workshop_matches(&entry.uri, &world.resources.get(required).uri, recipes)) {
            continue;
        }
        let on_site = world.resources.get(id).meta.furniture.as_ref().is_some_and(|f| f.build_on_site);
        let recipe = if on_site { None } else { links.get(id.0 as usize).copied().flatten() };
        if !god {
            match filter {
                CatalogFilter::Stock if empty && recipe.is_none() && !on_site => continue,
                CatalogFilter::Craftable if (!craft && !empty) || recipe.is_none() => continue,
                _ => {}
            }
        }
        let meta = &world.resources.get(id).meta;
        let category = meta.raw_category.as_str();
        if !query.is_empty() {
            let name = entry.display_name.to_lowercase();
            let uri = entry.uri.to_lowercase();
            let words = uri.split_once(':').map_or(uri.as_str(), |(_, path)| path).replace(['_', ':', '-'], "");
            let cat_title = t_or(&format!("stonehearth.ui.game.entities.item_categories.{category}"), category).to_lowercase();
            if !query.split_whitespace().all(|t| name.contains(t) || uri.contains(t) || words.contains(t) || cat_title.contains(t)) { continue; }
        }
        let slots = if let Some(spec) = meta.siege_slot() {
            Some(siege.get_or_insert_with(|| world.siege_slots(owner)).counts_for(spec))
        } else {
            meta.golem.filter(|g| g.limited).map(|_| *golems.get_or_insert_with(|| world.golem_slots(owner)))
        };
        let idx = if let Some(idx) = groups.iter().position(|(key, _, _)| *key == category) {
            idx
        } else {
            let title = t_or(&format!("stonehearth.ui.game.entities.item_categories.{category}"), category);
            groups.push((category, title, Vec::new()));
            groups.len() - 1
        };
        let list = &mut groups[idx].2;
        if empty || god || craft {
            list.push(Slot { entry, quality: ItemQuality::Normal, count: 0, recipe, slots });
        } else {
            for (i, count) in counts.into_iter().enumerate().filter(|(_, count)| *count > 0) {
                let quality = ItemQuality::from_u8(i as u8 + 1);
                list.push(Slot { entry, quality, count, recipe: None, slots });
            }
        }
    }
    for (_, _, list) in &mut groups {
        list.sort_by_key(|s| (teach && s.entry.uri != bench, s.entry.display_name.as_str(), s.quality));
    }
    //按分类标题稳定排序，避免某分类首项缺货或补货时整组跳位。
    groups.sort_by(|(ka, ta, la), (kb, tb, lb)| {
        let a_bench = teach && la.first().is_some_and(|s| s.entry.uri == bench);
        let b_bench = teach && lb.first().is_some_and(|s| s.entry.uri == bench);
        (!a_bench, ta.as_str(), *ka).cmp(&(!b_bench, tb.as_str(), *kb))
    });
    groups
}

//校验目录选中的物品在当前库存、职业名额和上帝模式下是否仍可放置。
fn sync_selection(
    world: &GameWorld, owner: u8, stock: &[[u32; 4]],
    state: &mut UiState, tool: &mut ToolMode,
) {
    if *tool != ToolMode::PlaceFurniture { return; }
    let god = state.dev_god_mode;
    //单件实物放置来自单位面板，目录仅校验品质选择和上帝模式选择。
    let quality = match state.selected_furniture_source {
        Some(StockSelection::Exact(_)) => return,
        Some(StockSelection::Craft { .. }) if !god => return,
        Some(StockSelection::Craft { .. }) => {
            state.selected_furniture_source = None;
            *tool = ToolMode::Select;
            return;
        }
        Some(StockSelection::Quality(q)) => Some(q),
        None => None,
    };
    let valid = state.selected_furniture_uri.as_deref().is_some_and(|uri| {
        let Some(id) = world.resources.find(uri) else { return false; };
        let meta = &world.resources.get(id).meta;
        let Some(furn) = meta.furniture.as_ref() else { return false; };
        if meta.open_loot { return false; }
        if god { return quality.is_none(); }
        if furn.hide_placement_ui { return false; }
        if state.placing_fence && furn.fence.is_some() && quality.is_none() {
            return state.fence_crafts.contains_key(uri) || stock[id.0 as usize].iter().any(|&count| count > 0);
        }
        let Some(q) = quality else { return furn.build_on_site && world.placement_limit(owner, id).is_none(); };
        let idx = q as usize - 1;
        if stock[id.0 as usize][idx] == 0 { return false; }
        world.placement_limit(owner, id).is_none()
    });
    if !valid {
        *tool = ToolMode::Select;
        state.selected_furniture_source = None;
    }
}

//选中成品后目录保留在原地，放完最后一件可以直接选下一种。
pub fn draw_furniture_catalog_window(
    ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    owner: u8, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions,
    settings: &mut crate::settings::GameSettings,
) {
    let filter_id = egui::Id::new("stonehearth_furniture_catalog_filter");
    let open_id = egui::Id::new("stonehearth_furniture_catalog_open");
    let session_id = egui::Id::new("stonehearth_furniture_catalog_session");
    if !state.show_furniture_panel {
        ctx.memory_mut(|m| m.surrender_focus(placement_search_id()));
        ctx.data_mut(|data| {
            data.remove_temp::<CatalogFilter>(filter_id);
            data.remove_temp::<bool>(open_id);
        });
        return;
    }
    if let Some(open) = crate::ui_mods::panels::takeover(ctx, tex, assets, world, "stonehearth:ui:placement", 0, "", actions) {
        if !open { state.activate_tool(tool, ToolMode::Select); }
        return;
    }
    //每次重新打开目录递增会话号，避免残留上次浏览的滚动偏移。
    let session = ctx.data_mut(|data| {
        let was_open = data.get_temp::<bool>(open_id).unwrap_or(false);
        let mut s = data.get_temp::<u64>(session_id).unwrap_or(0);
        if !was_open {
            s = s.wrapping_add(1);
            data.insert_temp(session_id, s);
            data.insert_temp(open_id, true);
        }
        s
    });
    let stock = world.available_fixture_counts(owner);
    sync_selection(world, owner, &stock, state, tool);
    let mut open = true;
    let screen = ctx.available_rect();
    //窄屏与矮屏按可用区域收缩窗口，保留至少一组标题与一整行图标，更矮时交由窗口层等比缩放。
    const MIN_HEIGHT: f32 = 330.0;
    let win_width = WIDTH.min((screen.width() - 20.0).max(240.0));
    let max_height = (screen.height() - 20.0).max(MIN_HEIGHT);
    let win_height = (screen.height() - 170.0).clamp(MIN_HEIGHT, max_height);
    let title = if state.editing_fence || state.placing_fence { lang::t("place_fence") }
        else { t_or("stonehearth.ui.game.build_mode.place_item.title", lang::tr("ui.build.placement_items")) };
    game_window(ctx, tex, assets, "stonehearth_furniture_catalog", title, vec2(win_width, win_height),
        WindowPosition::Fixed(pos2(screen.left() + 10.0, screen.top() + 10.0)), &mut open, |ui, tex| {
            let god = state.dev_god_mode;
            let mut catalog_filter = ui.ctx().data(|data| data.get_temp::<CatalogFilter>(filter_id)).unwrap_or_default();
            if god && catalog_filter == CatalogFilter::Craftable { catalog_filter = CatalogFilter::Stock; }
            let placing_bench = crate::ui_tutorial::step(world) == IntroTutorial::PlaceBench;
            let ordered = placing_bench && world.tutorial_bench_blueprint();
            let teach = placing_bench && !ordered && *tool != ToolMode::PlaceFurniture
                && world.installation_stock(owner, world.tutorial_bench()) > 0;
            //检索框与筛选按钮固定在顶部，不随下方物品格滚动。
            let search = ui.horizontal(|ui| {
                let gap = ui.spacing().item_spacing.x;
                let clear_w = 30.0_f32.min((ui.available_width() - gap).max(1.0) * 0.4).max(1.0);
                let edit_w = (ui.available_width() - clear_w - gap).max(1.0);
                let hint = if let CatalogFilter::Workbench(id) = catalog_filter {
                    lang::trf("ui.build.just_looking_equivalent_position", &[format_args!("{}", world.resources.get(id).display_name)])
                } else if god {
                    lang::tr("ui.build.search_free_items").to_owned()
                } else if catalog_filter == CatalogFilter::Craftable {
                    lang::tr("ui.build.search_available_recipes_missing_goods").to_owned()
                } else {
                    lang::tr("ui.build.search_inventory_make_formulae").to_owned()
                };
                //固定输入框标识和编辑状态，允许输入法持续组词及在文本中移动光标。
                let search_id = placement_search_id();
                let (field, _) = ui.allocate_exact_size(vec2(edit_w, 30.0), Sense::hover());
                let (edit, lens) = tools::search_field(ui, tex, field, search_id,
                    egui::TextEdit::singleline(&mut state.furniture_search), &hint);
                lens.on_hover_text(lang::tr("ui.build.ctrl_f_search"));
                let edit = edit.on_hover_text(lang::tr("ui.build.ctrl_f_search"));
                if edit.has_focus() && !edit.contains_pointer() && ui.input(|i| i.pointer.any_pressed()) {
                    edit.surrender_focus();
                }
                let can_clear = !state.furniture_search.is_empty() || matches!(catalog_filter, CatalogFilter::Workbench(_));
                let clear = ToolIcon::Clear.button(ui, tex, vec2(clear_w, 30.0), false, can_clear,
                    lang::tr("ui.build.empty_search_workspace_filter")).clicked();
                if clear {
                    state.furniture_search.clear();
                    egui::TextEdit::store_state(ui.ctx(), search_id, Default::default());
                    edit.surrender_focus();
                    actions.small_click = true;
                }
                if (clear || edit.changed()) && matches!(catalog_filter, CatalogFilter::Workbench(_)) {
                    catalog_filter = CatalogFilter::Stock;
                    ui.ctx().data_mut(|data| data.insert_temp(filter_id, catalog_filter));
                }
            });
            let mut stock_rect = None;
            if !god {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let gap = ui.spacing().item_spacing.x;
                    let btn_width = ((ui.available_width() - gap) * 0.5).floor().max(1.0);
                    let size = vec2(btn_width, 32.0);
                    let stock_btn = ToolIcon::Stock.labeled(ui, tex, lang::tr("ui.build.inventory"), catalog_filter != CatalogFilter::Craftable, size)
                        .on_hover_text(lang::tr("ui.build.displays_currently_available_inventory_items"));
                    hover_sound(&stock_btn, actions);
                    stock_rect = Some(stock_btn.rect);
                    if stock_btn.clicked() && catalog_filter != CatalogFilter::Stock {
                        catalog_filter = CatalogFilter::Stock;
                        ui.ctx().data_mut(|data| data.insert_temp(filter_id, catalog_filter));
                        actions.small_click = true;
                    }
                    let (title, hint) = if world.ace_enabled() {
                        ("ui.build.craft_place", "ui.build.craft_place_hint")
                    } else { ("ui.build.craftable", "ui.build.browse_available_formulas_stock_click") };
                    let craft_btn = ToolIcon::Build.labeled(ui, tex, lang::tr(title), catalog_filter == CatalogFilter::Craftable, size)
                        .on_hover_text(lang::tr(hint));
                    hover_sound(&craft_btn, actions);
                    if craft_btn.clicked() && catalog_filter != CatalogFilter::Craftable {
                        catalog_filter = CatalogFilter::Craftable;
                        ui.ctx().data_mut(|data| data.insert_temp(filter_id, catalog_filter));
                        actions.small_click = true;
                    }
                });
            }
            let query = state.furniture_search.trim().to_lowercase();
            let need_links = !god && (catalog_filter == CatalogFilter::Craftable
                || catalog_filter == CatalogFilter::Stock && !query.is_empty()
                || state.editing_fence);
            let links = if need_links { craft_links(world, owner) } else { Vec::new() };
            if !teach {
                fences::draw(ui, tex, world, &stock, &links, state, tool, actions, settings);
            }
            let can_star = catalog_filter == CatalogFilter::Craftable && !teach;
            let favorites_id = ui.id().with("placement_favorites");
            let mut only_favorites = can_star && ui.data(|d| d.get_temp::<bool>(favorites_id).unwrap_or(false));
            if can_star {
                ui.horizontal_wrapped(|ui| {
                    if ui.checkbox(&mut only_favorites, lang::tr("ui.build.only_favorites")).changed() {
                        ui.data_mut(|d| d.insert_temp(favorites_id, only_favorites));
                    }
                    ui.weak(lang::tr("ui.build.favorite_hint"));
                });
            }
            let groups = categories(world, assets, owner, &stock, &query, god, catalog_filter, teach,
                state.editing_fence || state.placing_fence, only_favorites.then_some(&settings.placement_favorites), &links);
            let has_bench = groups.iter().flat_map(|(_, _, list)| list)
                .any(|s| s.entry.uri == world.tutorial_bench() && s.count > 0);
            if teach && !has_bench {
                if let Some(rect) = stock_rect.filter(|_| catalog_filter != CatalogFilter::Stock) {
                    crate::ui_tutorial::highlight(ui, rect, lang::tr("ui.build.cut_back_inventory"), lang::tr("ui.build.find_carpenter_workshops_inventory"), 80.0);
                } else if !query.is_empty() {
                    crate::ui_tutorial::highlight(ui, search.response.rect, lang::tr("ui.build.empty_search_box"), lang::tr("ui.build.find_carpenter_workshops_inventory"), 80.0);
                }
            }
            if ordered { ui.label(lang::tr("ui.build.carpenter_workstations_have_placed_list")); }
            ui.add_space(6.0);
            //先扣除凹槽边距，再按可用宽度分配列数和格宽。
            const HEADER_H: f32 = 32.0;
            const PAD_X: f32 = 8.0;
            const PAD_Y: f32 = 8.0;
            const GAP_X: f32 = 4.0;
            const GAP_Y: f32 = 6.0;
            let width = (ui.available_width() - ui.spacing().scroll.allocated_width()).max(0.0);
            let inner_w = (width - PAD_X * 2.0).max(1.0);
            let cell = 60.0_f32.min(inner_w);
            let step_x = cell + GAP_X;
            let row_step = cell + GAP_Y;
            let cols = ((inner_w + GAP_X) / step_x).floor().max(1.0) as usize;
            let grid_w = cols as f32 * step_x - GAP_X;
            let inset = PAD_X + ((inner_w - grid_w) * 0.5).max(0.0);
            let mut height = 0.0;
            let mut sections = Vec::with_capacity(groups.len());
            //搜索和教学临时展开全部分组，不改写各筛选页的折叠记录。
            let can_fold = query.is_empty() && !teach;
            let fold_id = |key: &str| egui::Id::new(("place_group", owner, catalog_filter, key));
            for (key, title, list) in groups {
                let top = height;
                let folded = can_fold && ui.data(|d| d.get_temp::<bool>(fold_id(key)).unwrap_or(false));
                let rows = if folded { 0 } else { list.len().div_ceil(cols) };
                let well_h = if folded { 0.0 } else { PAD_Y * 2.0 + rows as f32 * row_step - GAP_Y };
                height += HEADER_H + well_h;
                sections.push((key, title, list, top, rows, well_h));
            }
            let viewport_h = ui.available_rect_before_wrap().height().max(0.0);
            let filter = egui::Id::new((session, &query, god, only_favorites));
            let active = |slot: &Slot<'_>| slot.selected(state, *tool);
            let positions = sections.iter().flat_map(|(_, _, list, top, rows, well_h)| {
                let (top, rows, well_h) = (*top, *rows, *well_h);
                list.iter().enumerate().map(move |(i, slot)| {
                    let r = i / cols;
                    let row_top = top + HEADER_H + PAD_Y + r as f32 * row_step;
                    let full_top = if r == 0 { top } else { row_top };
                    let full_bottom = if r + 1 == rows { top + HEADER_H + well_h } else { row_top + cell };
                    //视口不足以同时容纳标题与首行时只定位图标格本身，避免选中格被顶出可见区。
                    let (item_top, item_bottom) = if rows == 0 {
                        (top, top + HEADER_H)
                    } else if full_bottom - full_top <= viewport_h {
                        (full_top, full_bottom)
                    } else {
                        (row_top, row_top + cell)
                    };
                    //同物品在库存与缺货配方间切换时共用行锚点，避免补货或耗尽导致滚动跳动。
                    crate::ui_build_designer::ListItem::new(
                        (slot.entry.resource_id, slot.quality),
                        item_top,
                        item_bottom,
                        active(slot),
                    )
                })
            });
            //库存与可制作分用独立滚动位，切回库存时保持位置并定位到当前已选摆放物。
            crate::ui_build_designer::item_scroll(ui, ("place_items", catalog_filter), filter, height, row_step, positions, None)
                .show_viewport(ui, |ui, view| {
                    let scrolled = crate::ui_build_designer::scrolled_since_press(ui, view.top());
                    if sections.is_empty() {
                        if !ordered || !query.is_empty() || catalog_filter == CatalogFilter::Craftable {
                            let empty_text = if !query.is_empty() {
                                lang::tr("ui.build.matching_items")
                            } else if only_favorites {
                                lang::tr("ui.build.no_favorites")
                            } else if matches!(catalog_filter, CatalogFilter::Workbench(_)) {
                                lang::tr("ui.build.available_places_set_up_taken")
                            } else if catalog_filter == CatalogFilter::Craftable {
                                lang::tr("ui.build.productionable_items_available")
                            } else {
                                lang::tr("ui.build.unplaceable_finished_product_switch_makeable")
                            };
                            ui.weak(empty_text);
                        }
                        return;
                    }
                    let origin = ui.max_rect().min;
                    ui.set_min_size(vec2(width, height));
                    for (key, title, list, top, rows, well_h) in sections {
                        let header = Rect::from_min_size(origin + vec2(0.0, top), vec2(width, HEADER_H));
                        if ui.is_rect_visible(header) {
                            let marker = if !can_fold { "" } else if rows == 0 { "▸ " } else { "▾ " };
                            let heading = format!("{marker}{title} ({})", list.len());
                            let sense = if can_fold { Sense::click() } else { Sense::hover() };
                            let hit = ui.interact(header, ui.id().with(("cat_header", key)), sense);
                            if can_fold && hit.hovered() {
                                ui.painter().rect_filled(header, 2.0, Color32::from_white_alpha(18));
                            }
                            let clipped = skin::fitted_caption(
                                ui,
                                header.shrink2(vec2(2.0, 0.0)),
                                Align2::LEFT_CENTER,
                                &heading,
                                20.0,
                                13.0,
                                Color32::WHITE,
                            );
                            if can_fold {
                                let hint = if rows == 0 { lang::tr("ui.build.expand") } else { lang::tr("ui.build.collapse") };
                                let hit = hit.on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(lang::trf("ui.build.click", &[format_args!("{hint}"), format_args!("{title}")]));
                                if crate::ui_build_designer::card_clicked(&hit, scrolled) {
                                    ui.data_mut(|d| d.insert_temp(fold_id(key), rows != 0));
                                    actions.small_click = true;
                                }
                            } else if clipped {
                                hit.on_hover_text(heading);
                            }
                        }
                        if rows == 0 { continue; }
                        let area = Rect::from_min_size(header.left_bottom(), vec2(width, well_h));
                        if !ui.is_rect_visible(area) { continue; }
                        skin::well(ui, tex, assets, area);
                        let content_top = top + HEADER_H + PAD_Y;
                        let start = ((view.top() - content_top) / row_step).floor().max(0.0) as usize;
                        let end = ((view.bottom() - content_top) / row_step).ceil().max(0.0) as usize;
                        for i in start * cols..(end * cols).min(list.len()) {
                            let offset = vec2(inset + (i % cols) as f32 * step_x, PAD_Y + (i / cols) as f32 * row_step);
                            let rect = Rect::from_min_size(area.min + offset, Vec2::splat(cell));
                            list[i].draw(ui, tex, assets, world, rect, state, tool, actions, teach, scrolled,
                                can_star.then_some(&mut settings.placement_favorites));
                        }
                    }
                });
        });
    if !open {
        ctx.memory_mut(|m| m.surrender_focus(placement_search_id()));
        ctx.data_mut(|data| {
            data.remove_temp::<CatalogFilter>(filter_id);
            data.remove_temp::<bool>(open_id);
        });
        state.show_furniture_panel = false;
        state.editing_fence = false;
        state.placing_fence = false;
        if *tool == ToolMode::PlaceFurniture {
            *tool = ToolMode::Select;
            state.selected_furniture_source = None;
        }
        actions.closed_menu = true;
    }
}

impl Slot<'_> {
    //部署名额用完时仍可查看缺货配方。
    fn is_full(&self, state: &UiState) -> bool {
        !state.dev_god_mode && self.slots.is_some_and(|(used, max)| used >= max)
    }

    //同一家具在库存与制作页使用不同来源。
    fn source(&self) -> Option<StockSelection> {
        if let Some(recipe) = self.recipe {
            return Some(StockSelection::Craft { job_idx: recipe.job.index(), recipe: recipe.source_id.0 });
        }
        (self.count > 0).then_some(StockSelection::Quality(self.quality))
    }

    //选中框和滚动定位同时匹配配方或实物品质。
    fn selected(&self, state: &UiState, tool: ToolMode) -> bool {
        tool == ToolMode::PlaceFurniture && !self.is_full(state)
            && state.selected_furniture_uri.as_deref() == Some(self.entry.uri.as_str())
            && state.selected_furniture_source == self.source()
    }

    //品质宝石与角标均绘制在格子矩形内，避免越界或压住凹槽边框。
    fn draw(&self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
        rect: Rect, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions, teach: bool, scrolled: bool,
        favorites: Option<&mut std::collections::BTreeSet<String>>) {
        let entry = self.entry;
        let source = self.source();
        let selected = self.selected(state, *tool);
        let full = self.is_full(state);
        //交互标识绑定物品、品质、模式与具体配方，避免库存或配方变化时松手误触。
        let recipe_key = self.recipe.map(|r| (r.job.index(), r.id.as_str()));
        let id = ui.id().with((&entry.uri, self.quality, state.dev_god_mode, recipe_key));
        let sense = if full && favorites.is_none() { Sense::hover() } else { Sense::click() };
        let resp = ui.interact(rect, id, sense);
        let tint = if (self.recipe.is_some() && !world.ace_enabled()) || full { Color32::from_white_alpha(130) } else { Color32::WHITE };
        let label_rect = rect.shrink(4.0);
        if let Some(icon) = entry.icon_path.as_deref().and_then(|path| tex.get_or_load_icon(ui.ctx(), assets, path)) {
            skin::icon(ui, &icon, rect, tint);
        } else {
            skin::fitted_caption(ui, label_rect, Align2::CENTER_CENTER, &entry.display_name, 13.0, 10.0, tint);
        }
        if selected || (!full && resp.hovered()) { selection_frame(ui, rect, selected); }
        if self.recipe.is_none() && self.count > 0 {
            let badge_size = (rect.width() * 0.3).clamp(16.0, 22.0);
            item::badge(ui, tex, assets, Rect::from_min_size(rect.min + vec2(2.0, 2.0), Vec2::splat(badge_size)), self.quality);
        }
        if self.recipe.is_some() {
            skin::fitted_caption(ui, label_rect, Align2::RIGHT_BOTTOM, lang::tr("ui.build.craft"), 15.0, 11.0, Color32::GOLD);
        } else if full {
            skin::fitted_caption(ui, label_rect, Align2::RIGHT_BOTTOM, lang::tr("ui.build.reached_ceiling"), 14.0, 10.0, Color32::LIGHT_RED);
        } else if self.count > 0 {
            skin::fitted_caption(ui, label_rect, Align2::RIGHT_BOTTOM, &self.count.to_string(), 16.0, 11.0, Color32::WHITE);
        }
        if teach && entry.uri == world.tutorial_bench() && self.count > 0 {
            crate::ui_tutorial::highlight(ui, rect, lang::tr("ui.build.select_carpenter_workspace"), lang::tr("ui.build.click_space_arrangement_set_after"), 80.0);
        }
        if let Some(set) = favorites {
            if !scrolled && resp.secondary_clicked() {
                if !set.remove(&entry.uri) { set.insert(entry.uri.clone()); }
                actions.save_settings = true;
                actions.small_click = true;
            }
            if set.contains(&entry.uri) {
                let center = rect.right_top() + vec2(-10.0, 10.0);
                ui.painter().circle_filled(center, 9.0, Color32::from_black_alpha(190));
                ui.painter().text(center, Align2::CENTER_CENTER, "★", egui::FontId::proportional(14.0), Color32::GOLD);
            }
        }
        hover_sound(&resp, actions);
        let cursor = if full { egui::CursorIcon::NotAllowed } else { egui::CursorIcon::PointingHand };
        let response = resp.on_hover_cursor(cursor).on_hover_ui(|ui| {
            ui.strong(&entry.display_name);
            if let Some(spec) = entry.resource_id.and_then(|id| world.resources.get(id).meta.golem) {
                ui.label(spec.job.description());
                if let Some((used, max)) = self.slots {
                    ui.label(lang::trf("ui.build.elm_zone_s_statue_waiting", &[format_args!("{used}"), format_args!("{max}")]));
                } else {
                    ui.label(lang::tr("ui.build.i_don_t_want_take"));
                }
            }
            let gizmo = entry.resource_id.and_then(|id| world.resources.get(id).meta.siege_slot());
            if let (Some(spec), Some((used, max))) = (gizmo, self.slots) {
                let kind = if spec.is_turret { lang::tr("ui.build.artillery") } else { lang::tr("ui.build.traps") };
                let prefix = if spec.disposable_limit.is_some() { lang::tr("ui.build.one_time") } else { "" };
                ui.label(lang::trf("ui.build.numbers_contains_items_installed_construction", &[format_args!("{prefix}"), format_args!("{kind}"), format_args!("{used}"), format_args!("{max}")]));
                ui.weak(lang::tr("ui.build.additional_space_relocation"));
            }
            if full {
                ui.label(lang::trf("ui.build.inventory_items", &[format_args!("{}", self.count)]));
                let hint = match gizmo {
                    Some(spec) if spec.disposable_limit.is_some() => lang::tr("ui.build.quotas_released_same_type_body"),
                    Some(spec) if spec.is_turret => lang::tr("ui.build.collect_existing_cannons_increase_number"),
                    Some(_) => lang::tr("ui.build.build_up_existing_traps_increase"),
                    None => lang::tr("ui.build.they_deployed_when_they_gather"),
                };
                ui.colored_label(Color32::LIGHT_RED, hint);
                return;
            }
            if state.editing_fence {
                ui.label(lang::tr("ace_pick_fence"));
            } else if let Some(recipe) = self.recipe {
                let key = if world.ace_enabled() { "ui.build.craft_place_recipe" } else { "ui.build.s_inventory_click_open_s" };
                ui.label(lang::trf(key, &[format_args!("{}", recipe.job.localized_label()), format_args!("{}", recipe.name)]));
            } else if state.dev_god_mode {
                ui.label(lang::tr("ui.build.developer_mode_set_immediately_after"));
            } else if self.count == 0 {
                ui.label(lang::tr("ui.build.build_on_site"));
            } else {
                ui.label(lang::trf("ui.build.quality_setable_items", &[format_args!("{}", self.quality.label()), format_args!("{}", self.count)]));
                if let Some(id) = entry.resource_id {
                    let appeal = self.quality.placed_appeal(&world.resources, id, world.town(world.viewer).plant_appeal_mult());
                    if appeal != 0.0 { ui.label(lang::trf("ui.build.appeal", &[format_args!("{appeal:+}")])); }
                }
                ui.weak(lang::tr("ui.build.click_choose_right_click_end"));
            }
        });
        if full || !crate::ui_build_designer::card_clicked(&response, scrolled) { return; }
        ui.memory_mut(|m| m.surrender_focus(placement_search_id()));
        actions.clear_selection = true;
        state.placement_notice = None;
        if state.editing_fence
            && world.resources.find(&entry.uri).is_some_and(|id| world.resources.get(id).meta.furniture.as_ref().is_some_and(|s| s.fence.is_some())) {
            state.fence_pattern.push(entry.uri.clone());
            return;
        }
        state.placing_fence = false;
        state.editing_fence = false;
        if let Some(recipe) = self.recipe && (!world.ace_enabled() || ui.input(|i| i.modifiers.ctrl)) {
            state.selected_furniture_source = None;
            state.activate_tool(tool, ToolMode::Select);
            state.open_workshop(recipe.job, Some(recipe.id.clone()));
            actions.opened_menu = true;
        } else {
            state.selected_furniture_uri = Some(entry.uri.clone());
            state.selected_furniture_source = source;
            state.placement_rot_steps = 0;
            *tool = ToolMode::PlaceFurniture;
            actions.sfx.push(SfxKind::BulletinPopup);
        }
    }
}
