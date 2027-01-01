use sh_assets::i18n as lang;
mod locate;
mod tooltip;

use super::{FULL_TIP, GOLD, skin};
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::tools::{self, ToolIcon};
use crate::ui_shell_kit::ui_icon_contain;
use egui::{Align2, Color32, CursorIcon, Id, Rect, Sense, StrokeKind, TextWrapMode, Ui, Vec2, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::installation::StockSelection;
use sh_sim::storage::ItemQuality;
use sh_sim::{GameWorld, JobId, PlayerCommand, ResourceId};
use sh_sim::town::InventoryLine;
use std::collections::BTreeMap;

//整组只占一次布局空间。按滚动裁剪范围直接定位可见行，间隔不响应点击。
fn visible_cells(ui: &mut Ui, count: usize) -> impl Iterator<Item = (usize, Rect)> + use<> {
    const SIZE: f32 = 72.0;
    const GAP: f32 = 4.0;
    const STRIDE: f32 = SIZE + GAP;
    let width = ui.available_width();
    let columns = ((width + GAP) / STRIDE).floor().max(1.0) as usize;
    let rows = count.div_ceil(columns);
    let (_, area) = ui.allocate_space(vec2(width, rows as f32 * STRIDE - GAP));
    let clip = ui.clip_rect();
    let first = ((clip.top() - area.top()) / STRIDE).floor() as usize;
    let end = ((clip.bottom() - area.top()) / STRIDE).ceil() as usize;
    let range = first.min(rows) * columns..(end.min(rows) * columns).min(count);
    range.map(move |i| {
        let offset = vec2((i % columns) as f32, (i / columns) as f32) * STRIDE;
        (i, Rect::from_min_size(area.min + offset, Vec2::splat(SIZE)))
    })
}

//筛选和总量固定显示。滚动只影响物品格，单次汇总本城库存并支持定位货源。
pub(super) fn draw(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, state: &mut UiState,
    owner: u8, actions: &mut UiActions, favorites: &mut std::collections::BTreeSet<String>,
) {
    let area = ui.available_rect_before_wrap();
    let avail_w = area.width().max(1.0);
    let base_id = ui.id();
    let sort_id = base_id.with(("food_sort_expiring", owner));
    let mut sort_expiring = ui.data(|d| d.get_temp::<bool>(sort_id).unwrap_or(false));
    let header_bottom = draw_header(ui, tex, area, state, actions, sort_id, &mut sort_expiring);
    let town = world.town(owner);
    let full = town.inventory_full();
    let footer_top = (area.bottom() - 34.0).max(area.top());
    let footer = Rect::from_min_max(pos2(area.left(), footer_top), area.max);
    let body_top = (header_bottom + 3.0).min(footer.top());
    let body = Rect::from_min_max(pos2(area.left(), body_top), pos2(area.right(), footer.top()));
    let cap_color = if full { Color32::LIGHT_RED } else { GOLD };
    let label = lang::trf("ui.hud.total_number_items", &[format_args!("{}", town.scores.items), format_args!("{}", super::inventory_limit(town))]);
    let gold = lang::trf("ui.hud.gold", &[format_args!("{}", world.shop_gold(owner))]);
    let split = footer.left() + avail_w * 0.62;
    let left = Rect::from_min_max(footer.min, pos2(split - 3.0, footer.bottom()));
    let right = Rect::from_min_max(pos2(split + 3.0, footer.top()), footer.max);
    skin::fitted_caption(ui, left, Align2::LEFT_CENTER, &label, 22.0, 14.0, cap_color);
    skin::fitted_caption(ui, right, Align2::RIGHT_CENTER, &gold, 20.0, 14.0, GOLD);
    ui.interact(footer, base_id.with("capacity"), Sense::hover()).on_hover_text(if full { lang::t(FULL_TIP) }
        else { lang::trf("ui.hud.highest_population_history_cabinets_only", &[format_args!("{}", town.peak_population)]) });
    if body.height() <= 0.0 || !ui.is_rect_visible(body) { return; }
    let q = state.town_inv_search.trim().to_lowercase();
    let filter = state.town_inv_filter;
    let food_sort = filter == 3 && sort_expiring;
    let lines = world.inventory_lines(owner);
    let mut groups = [Vec::new(), Vec::new(), Vec::new()];
    for (&(id, quality), stock) in &lines {
        let def = world.resources.get(id);
        let placeable = def.meta.furniture.is_some();
        if filter == 1 && placeable || filter == 2 && !placeable
            || filter == 3 && def.meta.food.is_none() || filter == 4 && def.meta.equipment.is_none()
            || !q.is_empty() && !def.display_name.to_lowercase().contains(&q) && !def.key.to_lowercase().contains(&q)
        { continue; }
        let group = if favorites.contains(&def.uri) { 0 } else if placeable { 2 } else { 1 };
        groups[group].push((id, quality, stock));
    }
    skin::region(ui, body, |ui| {
        let inner_w = ui.available_width().max(1.0);
        let inner_h = ui.available_height().max(0.0);
        egui::ScrollArea::vertical()
            .id_salt(("inventory", filter, &q, food_sort))
            .max_width(inner_w).max_height(inner_h)
            .min_scrolled_width(0.0).min_scrolled_height(0.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            let mut any = false;
            let titles = ["ui.hud.stock_favorites", "ui.hud.material", "ui.hud.s_finished_product"];
            for (title, mut entries) in titles.into_iter().zip(groups) {
                if entries.is_empty() { continue; }
                if food_sort {
                    entries.sort_unstable_by_key(|&(id, quality, stock)| (stock.expires_first.unwrap_or(u64::MAX), id, quality));
                }
                any = true;
                egui::CollapsingHeader::new(egui::RichText::new(lang::tr(title)).strong())
                    .id_salt(("town_stock", title)).default_open(true).show_unindented(ui, |ui| {
                    for (i, r) in visible_cells(ui, entries.len()) {
                        let (id, quality, stock) = entries[i];
                        let def = world.resources.get(id);
                        let placeable = def.meta.furniture.is_some();
                        let seed = stock.physical_available > 0 && world.can_use_seed(owner, id);
                        let scroll = stock.physical_available > 0 && world.resources.encounters.scrolls.contains_key(&id);
                        let tonic = world.resources.tonics().find(id).filter(|_| stock.physical_available > 0);
                        let can_place = !seed && placeable && stock.available > 0;
                        let can_locate = !stock.drops.is_empty() || !stock.containers.is_empty();
                        let interactive = seed || scroll || tonic.is_some() || can_place || can_locate;
                        let sense = if interactive { Sense::click() } else { Sense::hover() };
                        let mut response = ui.interact(r, base_id.with(("inv_item", owner, id, quality)), sense);
                        skin::border(ui, tex, assets, "stonehearth/ui/root/css/images/gui/well2.png", r, [7.0, 11.0, 7.0, 14.0]);
                        if response.hovered() { ui.painter().rect_filled(r.shrink(4.0), 0.0, Color32::from_white_alpha(38)); }
                        let tint = if placeable && !can_place && !seed { Color32::from_gray(150) } else { Color32::WHITE };
                        skin::icon(ui, &tex.resource_icon(ui.ctx(), assets, id), r.shrink(4.0), tint);
                        crate::ui_hud::item::badge(ui, tex, assets, Rect::from_min_size(r.min, Vec2::splat(27.0)), quality);
                        let hours = stock.hours_left(world.tick_count);
                        if filter == 3 {
                            if let Some(h) = hours.filter(|&h| h <= 24) {
                                let badge = Rect::from_min_size(r.right_top() + vec2(-45.0, 4.0), vec2(41.0, 19.0));
                                ui.painter().rect_filled(badge, 3.0, Color32::from_rgb(124, 51, 26));
                                skin::fitted_caption(ui, badge, Align2::CENTER_CENTER, &lang::trf("ui.hud.hours", &[format_args!("{h}")]), 13.0, 10.0, GOLD);
                            }
                            let color = if stock.food_portions > 0 { Color32::WHITE } else { Color32::LIGHT_GRAY };
                            skin::fitted_caption(ui, r.shrink(4.0), Align2::RIGHT_BOTTOM, &lang::trf("ui.hud.grandpa", &[format_args!("{}", stock.food_portions)]), 16.0, 11.0, color);
                        } else {
                            skin::caption(ui, r.shrink(4.0), Align2::RIGHT_BOTTOM, &stock.count.to_string(), 16.0, Color32::WHITE);
                        }

                        let starred = favorites.contains(&def.uri);
                        if starred || ui.rect_contains_pointer(r) {
                            let center = r.left_bottom() + vec2(14.0, -14.0);
                            let button = ui.interact(Rect::from_center_size(center, Vec2::splat(25.0)),
                                response.id.with("star"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(lang::tr(if starred { "ui.hud.stock_unstar" } else { "ui.hud.stock_star" }));
                            ui.painter().circle_filled(center, 11.0, Color32::from_black_alpha(190));
                            let color = if starred || button.hovered() { GOLD } else { Color32::LIGHT_GRAY };
                            ui.painter().text(center, Align2::CENTER_CENTER, "★", egui::FontId::proportional(16.0), color);
                            if button.clicked() {
                                if !favorites.remove(&def.uri) { favorites.insert(def.uri.clone()); }
                                actions.save_settings = true;
                                actions.small_click = true;
                            }
                            if button.hovered() || button.clicked() { continue; }
                        }
                        let primary = response.clicked();
                        let secondary = response.secondary_clicked();
                        if !response.hovered() && !primary && !secondary { continue; }
                        let targets = locate::targets(assets, world, owner, stock);
                        if primary && ui.input(|i| i.modifiers.shift) && stock.physical_available > 0
                            && let Some((have, need)) = world.loose_seed_stock(owner, id) {
                            if have >= need {
                                actions.player_commands.push(PlayerCommand::UseCropSeed {
                                    item_key: def.key.clone(), source: StockSelection::Quality(quality),
                                });
                            }
                            actions.clicked_ui = true;
                        } else if primary && tonic.is_some() && ui.input(|i| i.modifiers.shift) {
                            actions.player_commands.push(PlayerCommand::UseTownTonic {
                                item_key: def.key.clone(), source: sh_sim::TonicSource::Stock(StockSelection::Quality(quality)),
                            });
                            actions.clicked_ui = true;
                        } else if scroll && primary {
                            let source = StockSelection::Quality(quality);
                            actions.player_commands.push(PlayerCommand::UseRecipeScroll { item_key: def.key.clone(), source });
                            actions.clicked_ui = true;
                        } else if seed && primary {
                            let source = StockSelection::Quality(quality);
                            actions.player_commands.push(PlayerCommand::UseCropSeed { item_key: def.key.clone(), source });
                            actions.clicked_ui = true;
                        } else if can_place && primary {
                            let source = StockSelection::Quality(quality);
                            actions.place_stored_item = Some((id, source));
                        } else if can_locate && (secondary || (primary && !seed && !can_place)) {
                            locate::locate_next(ui, owner, id, quality, &targets, state, actions);
                        }

                        let current_idx = locate::current_locate_index(ui, owner, id, quality, &targets);
                        if current_idx.is_some() {
                            ui.painter().rect_stroke(r.shrink(3.0), 0.0, (1.5, GOLD), StrokeKind::Inside);
                        }
                        if interactive {
                            response = response.on_hover_cursor(CursorIcon::PointingHand);
                        }
                        let hint = tonic.map(|t| crate::ui_hud::tonics::description(world.resources.tonics(), t));
                        tooltip::show(response, def, quality, placeable, seed, scroll, hint, can_place, stock, hours, &targets, current_idx, |ui| {
                            if owner == world.viewer {
                                if let Some((have, need)) = world.loose_seed_stock(owner, id) {
                                    ui.label(lang::trf("ui.farm.loose_seed_cost", &[format_args!("{}", def.display_name), format_args!("{have}"), format_args!("{need}")]));
                                    ui.colored_label(GOLD, lang::tr(if have >= need { "ui.farm.shift_unlock" } else { "ui.farm.need_more_seeds" }));
                                }
                                use crate::ui_mods::slots::{self, Detail};
                                slots::draw(ui, tex, assets, world, 0, &def.uri, Detail {
                                    slot: "slot:storage_hover", kind: "inventory", quality: quality as u8, ..Default::default()
                                }, actions);
                            }
                        });
                    }
                });
            }
            if filter == 0 || filter == 1 { any |= reserves(ui, tex, assets, world, owner, &q, &lines); }
            if !any { ui.weak(lang::tr("ui.hud.matching_inventory_time")); }
        });
    });
}

//按可用宽度排布顶栏分类、搜索框与食物页临期排序按钮，返回实际底边。
fn draw_header(
    ui: &mut Ui, tex: &UiTextures, area: Rect,
    state: &mut UiState, actions: &mut UiActions, sort_id: Id, sort_expiring: &mut bool,
) -> f32 {
    let avail_w = area.width().max(1.0);
    let tabs = if avail_w >= 441.0 {
        [(0, lang::tr("ui.hud.all"), 73.0), (1, lang::tr("ui.hud.material"), 73.0), (2, lang::tr("ui.hud.s_finished_product"), 137.0), (3, lang::tr("ui.hud.food"), 73.0), (4, lang::tr("ui.hud.equipment"), 73.0)]
    } else {
        [(0, lang::tr("ui.hud.all"), 58.0), (1, lang::tr("ui.hud.material"), 58.0), (2, lang::tr("ui.hud.finished_goods"), 58.0), (3, lang::tr("ui.hud.food"), 58.0), (4, lang::tr("ui.hud.equipment"), 58.0)]
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
        for (idx, label, width) in tabs {
            if tools::text_button(ui, label, state.town_inv_filter == idx, vec2(width, 32.0)).clicked() {
                state.town_inv_filter = idx;
                actions.small_click = true;
            }
        }
        if state.town_inv_filter == 3 {
            let sort = ToolIcon::Sort.labeled(ui, tex, lang::tr("ui.hud.interim_priority"), *sort_expiring, vec2(102.0, 32.0));
            if sort.on_hover_text(lang::tr("ui.hud.sort_short_long_remaining_shelf")).clicked() {
                *sort_expiring = !*sort_expiring;
                ui.data_mut(|d| d.insert_temp(sort_id, *sort_expiring));
                actions.small_click = true;
            }
        }
        let space = ui.available_width();
        let width = if space < 110.0 { avail_w } else { space };
        skin::search(ui, tex, &mut state.town_inv_search, lang::tr("ui.hud.search_item_name"), width.min(226.0));
    }).response.rect.bottom()
}

//职业信物复用本城各品质可领取数量，图标和名称来自所属王国的物品目录。
fn reserves(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, owner: u8,
    q: &str, lines: &BTreeMap<(ResourceId, ItemQuality), InventoryLine>) -> bool {
    let mut other = Vec::new();
    for (key, count) in world.town_reserves(owner).into_iter().flatten() {
        if *count == 0 || world.resources.find(key).is_some() || world.camp_food_resource(key).is_some()
            || key.starts_with("unlocked:") || key.starts_with("talisman:") { continue; }
        other.push((key.clone(), *count));
    }
    if !q.is_empty() { other.retain(|(name, _)| name.to_lowercase().contains(q)); }
    let mut any = !other.is_empty();
    if any {
        ui.heading(lang::tr("ui.hud.other_finished_products"));
        other.sort_unstable();
        for (name, count) in other { ui.label(format!("{name}　×{count}")); }
    }
    let mut staff = vec![(0_u32, 0_u8); world.workshops.len()];
    for c in world.citizens.iter().filter(|c| c.owner == owner) {
        let entry = &mut staff[c.job.index()];
        entry.0 += 1;
        entry.1 = entry.1.max(c.job_level);
    }
    let mut show_heading = true;
    for job in JobId::all(&world.resources) {
        let Some(def) = world.job_definition(owner, job).filter(|d| d.display_order > 0) else { continue };
        let Some(id) = def.talisman_resource else { continue };
        let name = &world.resources.get(id).display_name;
        if !q.is_empty() && !name.to_lowercase().contains(q) && !def.display_name.to_lowercase().contains(q) { continue; }
        if show_heading {
            ui.heading(lang::tr("ui.hud.professionals"));
            show_heading = false;
            any = true;
        }
        let count = lines.range((id, ItemQuality::Normal)..=(id, ItemQuality::Masterwork))
            .map(|(_, stock)| stock.available).sum::<u32>();
        let (n, level) = staff[job.index()];
        ui.horizontal_wrapped(|ui| {
            ui_icon_contain(ui, &tex.resource_icon(ui.ctx(), assets, id), Vec2::splat(28.0));
            ui.label(lang::trf("ui.hud.receivable", &[format_args!("{name}"), format_args!("{count}")]));
            ui.weak(lang::trf("ui.hud.service_hearthlings_highest_levels", &[format_args!("{}", def.display_name), format_args!("{n}"), format_args!("{level}")]));
        });
    }
    any
}
