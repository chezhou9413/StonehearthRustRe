use sh_assets::i18n as lang;
use super::{Store, skin};
use crate::ui::UiActions;
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{checkbox, skin_button};
use crate::ui_hud::item;
use egui::{Align2, Color32, CursorIcon, Id, Rect, RichText, Sense, Ui, Vec2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::calendar::{FIXED_TICK_DT, SIM_SECONDS_PER_HOUR};
use sh_sim::installation::{ItemSource, StockSelection};
use sh_sim::storage::{FoodState, ItemAuthor, ItemQuality};
use sh_sim::{GameWorld, PlayerCommand, ResourceDef, ResourceId};
use std::collections::BTreeMap;

const COLOR_READY: Color32 = Color32::from_rgb(161, 226, 115);
const COLOR_BUSY: Color32 = Color32::from_rgb(245, 198, 110);
const COLOR_SUMMARY: Color32 = Color32::from_rgb(239, 214, 165);

type StockKey = (ResourceId, ItemQuality, Option<u32>, u16);

//按仓库编号暂存库存页搜索词与可领取过滤开关。
#[derive(Clone, Default)]
struct ContentsFilter {
    query: String,
    only_free: bool,
}

//同类食物与易腐物的份数和保质期汇总。
#[derive(Default)]
struct FoodSummary {
    portions_left: u32,
    portions_full: u32,
    opened: u32,
    decaying: u32,
    expired: u32,
    min_expires_at: Option<u64>,
    max_expires_at: Option<u64>,
}

impl FoodSummary {
    //累计单条实物的剩余份数、开封件数与保质期区间。
    fn record(&mut self, world: &GameWorld, kind: ResourceId, food: FoodState, stacks: u16) {
        let count = u32::from(stacks);
        if count == 0 {
            return;
        }
        let meta = &world.resources.get(kind).meta;
        if let Some(spec) = meta.food.as_ref() {
            let full = food.full_portions(spec);
            //箱柜堆叠时仅第一件记录未满份数，其余整件按满份计。
            let left = u32::from(stacks - 1) * u32::from(full) + u32::from(food.portions);
            self.portions_left += left;
            self.portions_full += count * u32::from(full);
            if food.portions < full {
                self.opened += 1;
            }
        }
        if food.expires_at != 0 {
            if food.expired(world.tick_count) {
                self.expired += count;
            } else {
                self.min_expires_at = Some(self.min_expires_at.map_or(food.expires_at, |t| t.min(food.expires_at)));
                self.max_expires_at = Some(self.max_expires_at.map_or(food.expires_at, |t| t.max(food.expires_at)));
                if world.decay_stage(kind, food).is_some() {
                    self.decaying += count;
                }
            }
        }
    }
}

//保留同一规格的实物总数、可领取数、占用数、食物汇总和第一件可用实物来源。
#[derive(Default)]
struct Stock {
    object: u32,
    total: u32,
    free: u32,
    occupied: u32,
    unusable_food: u32,
    box_fragment: bool,
    source: Option<ItemSource>,
    food: FoodSummary,
}

mod inventory;
mod tooltip;
use inventory::inventory;
use tooltip::show_tooltip;

//按物品名、资源键、品质、制作者名字和余料标记匹配搜索词。
fn matches_query(
    def: &ResourceDef,
    grade: ItemQuality,
    author: Option<&ItemAuthor>,
    voxels: u16,
    query: &str,
) -> bool {
    if query.is_empty() {
        return true;
    }
    if def.display_name.to_lowercase().contains(query) || def.key.to_lowercase().contains(query) {
        return true;
    }
    if grade.label().to_lowercase().contains(query) {
        return true;
    }
    if let Some(author) = author {
        let name = match author {
            ItemAuthor::Crafter(name) | ItemAuthor::Town(name) => name,
        };
        if name.to_lowercase().contains(query) {
            return true;
        }
    }
    voxels > 0 && lang::tr("ui.hud.rest").contains(query)
}


//只对自己的库存开放放置、使用种子和补剂，命令带上所选仓库与品质。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
                   store: Store<'_>, player: u8, actions: &mut UiActions) {
    let own = store.owner() == player;
    if store.container().is_some() && world.is_sale_shelf(store.id()) {
        shelf(ui, tex, assets, world, store.id(), (!own).then_some(player), actions);
        return;
    }

    let filter_id = Id::new(("stockpile_contents_filter", store.id(), store.container().is_some()));
    let mut filter = ui.ctx().data(|d| d.get_temp::<ContentsFilter>(filter_id).unwrap_or_default());
    let mut filter_changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let clear_w = if filter.query.is_empty() { 0.0 } else { 76.0 };
        let search_w = (ui.available_width() - 126.0 - clear_w).clamp(120.0, 280.0);
        if ui.add(
            egui::TextEdit::singleline(&mut filter.query)
                .hint_text(lang::tr("ui.hud.search_name_quality_producer"))
                .desired_width(search_w),
        ).changed() {
            filter_changed = true;
        }
        if !filter.query.is_empty() && skin_button(ui, tex, assets, lang::tr("ui.hud.clear"), vec2(70.0, 33.0), false).clicked() {
            filter.query.clear();
            filter_changed = true;
            actions.small_click = true;
        }
        if checkbox(ui, tex, assets, lang::tr("ui.hud.only_available"), &mut filter.only_free)
            .on_hover_text(lang::tr("ui.hud.show_only_current_inventory_group"))
            .changed()
        {
            filter_changed = true;
            actions.small_click = true;
        }
    });
    if filter_changed {
        ui.ctx().data_mut(|d| d.insert_temp(filter_id, filter.clone()));
    }

    let rows = inventory(world, store);
    let query = filter.query.trim().to_lowercase();
    let filtered = !query.is_empty() || filter.only_free;
    let (mut total_all, mut free_all, mut occupied_all) = (0u32, 0u32, 0u32);
    let (mut shown_total, mut shown_free, mut shown_occupied) = (0u32, 0u32, 0u32);
    let mut visible = Vec::with_capacity(rows.len());
    for (key, stock) in rows {
        let (kind, grade, maker, voxels) = key;
        total_all += stock.total;
        free_all += stock.free;
        occupied_all += stock.occupied;
        if filter.only_free && stock.free == 0 {
            continue;
        }
        let def = world.resources.get(kind);
        let author = if query.is_empty() { None } else { world.maker_name(maker) };
        if !matches_query(def, grade, author, voxels, &query) {
            continue;
        }
        shown_total += stock.total;
        shown_free += stock.free;
        shown_occupied += stock.occupied;
        visible.push((key, stock));
    }

    let summary = if filtered {
        lang::trf("ui.hud.match_items_receivable_items_occupation", &[format_args!("{shown_total}"),
                    format_args!("{total_all}"),
                    format_args!("{shown_free}"),
                    format_args!("{shown_occupied}")])
    } else {
        lang::trf("ui.hud.total_items_receivable_items_occupation", &[format_args!("{total_all}"), format_args!("{free_all}"), format_args!("{occupied_all}")])
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new(summary).size(13.0).color(COLOR_SUMMARY));
        if !own {
            ui.weak(lang::tr("ui.hud.read_only"));
        }
    });
    ui.add_space(4.0);

    if visible.is_empty() {
        let empty = if total_all == 0 { lang::tr("ui.hud.inventory_time") } else { lang::tr("ui.hud.matching_inventory_time") };
        skin::caption(ui, ui.available_rect_before_wrap(), Align2::CENTER_CENTER, empty, 18.0, Color32::LIGHT_GRAY);
        return;
    }

    egui::ScrollArea::vertical()
        .id_salt(("stockpile_contents", store.key(), filter.only_free, &query))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(5.0);
                for (key, stock) in visible {
                    let (kind, grade, _maker, voxels) = key;
                    let def = world.resources.get(kind);
                    let seed = own && world.can_use_seed(player, kind);
                    let tonic = world.resources.tonics().find(kind).is_some();
                    let scroll = world.resources.encounters.scrolls.contains_key(&kind);
                    let usable = own && voxels == 0 && (seed || scroll || tonic || def.meta.furniture.is_some());
                    let source = stock.source.filter(|_| usable);
                    let sense = if source.is_some() { Sense::click() } else { Sense::hover() };
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(63.0), Sense::hover());
                //整列增减时按分组和具体货源识别点击，避免按下与松开落到不同物品。
                let ground = source.and_then(|s| match s { ItemSource::Ground(id) => Some(id), _ => None });
                let resp = ui.interact(r, filter_id.with((key, ground)), sense);
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let hover = resp.hovered() && source.is_some();
                    ui.painter().rect_filled(r, 2.0, if hover { Color32::from_white_alpha(58) } else { Color32::from_black_alpha(50) });
                    let tint = if usable && stock.free == 0 { Color32::from_gray(145) } else { Color32::WHITE };
                    skin::icon(ui, &tex.resource_icon(ui.ctx(), assets, kind), r.shrink(5.0), tint);
                    item::badge(ui, tex, assets, Rect::from_min_size(r.min, Vec2::splat(21.0)), grade);
                    let count = format!("×{}", stock.total);
                    skin::caption(ui, r.shrink(2.0), Align2::RIGHT_BOTTOM, &count, 15.0, Color32::WHITE);
                    let resp = resp.on_hover_ui(|ui| {
                            show_tooltip(ui, world, key, &stock, own, seed, usable);
                            if own {
                                if let Some((have, need)) = world.loose_seed_stock(player, kind) {
                                    ui.label(lang::trf("ui.farm.loose_seed_cost", &[format_args!("{}", def.display_name), format_args!("{have}"), format_args!("{need}")]));
                                    ui.colored_label(Color32::GOLD, lang::tr(if have >= need { "ui.farm.shift_unlock" } else { "ui.farm.need_more_seeds" }));
                                }
                                use crate::ui_mods::slots::{self, Detail};
                                slots::draw(ui, tex, assets, world, store.id(), &def.uri, Detail {
                                    slot: "slot:storage_hover", kind: "storage", quality: grade as u8,
                                    object: if stock.total == 1 { stock.object } else { 0 }, ..Default::default()
                                }, actions);
                            }
                    });
                    if let Some(item) = source && resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        let source = StockSelection::Exact(item);
                        if ui.input(|i| i.modifiers.shift) && let Some((have, need)) = world.loose_seed_stock(player, kind) {
                            if have >= need {
                                actions.player_commands.push(PlayerCommand::UseCropSeed { item_key: def.key.clone(), source });
                            }
                            actions.clicked_ui = true;
                        } else if tonic && (def.meta.furniture.is_none() || ui.input(|i| i.modifiers.shift)) {
                            actions.player_commands.push(PlayerCommand::UseTownTonic {
                                item_key: def.key.clone(), source: sh_sim::TonicSource::Stock(source),
                            });
                            actions.clicked_ui = true;
                        } else if scroll {
                            actions.player_commands.push(PlayerCommand::UseRecipeScroll { item_key: def.key.clone(), source });
                            actions.clicked_ui = true;
                        } else if seed {
                            actions.player_commands.push(PlayerCommand::UseCropSeed { item_key: def.key.clone(), source });
                            actions.clicked_ui = true;
                        } else {
                            actions.place_stored_item = Some((kind, source));
                        }
                    }
                }
            });
        });
}

//货架保留单价、购买上限和主机核价。商品长名称在按钮左边裁剪。
fn shelf(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
         id: u32, buyer: Option<u8>, actions: &mut UiActions) {
    let rows = world.shelf_offers(id);
    if rows.is_empty() {
        ui.weak(lang::tr("ui.hud.s_saleable_whole_product_shelf"));
        return;
    }
    if let Some(owner) = buyer {
        ui.strong(lang::trf("ui.hud.available_gold_purchased_delivered_camp", &[format_args!("{}", world.player_gold(owner))]));
    }
    egui::ScrollArea::vertical().id_salt(("shelf", id)).show(ui, |ui| {
        for (kind, grade, price, count) in rows {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 51.0), Sense::hover());
            if !ui.is_rect_visible(r) { continue; }
            let image = Rect::from_min_size(r.min, Vec2::splat(49.0));
            skin::icon(ui, &tex.resource_icon(ui.ctx(), assets, kind), image, Color32::WHITE);
            item::badge(ui, tex, assets, Rect::from_min_size(r.min, Vec2::splat(18.0)), grade);
            let text = r.with_min_x(image.right() + 5.0).with_max_x(r.right() - if buyer.is_some() { 190.0 } else { 0.0 });
            let name = &world.resources.get(kind).display_name;
            skin::caption(ui, text, Align2::LEFT_TOP, name, 17.0, Color32::WHITE);
            skin::caption(ui, text, Align2::LEFT_BOTTOM, &lang::trf("ui.hud.gold_coins_pieces", &[format_args!("{}", grade.label()), format_args!("{count}"), format_args!("{price}")]), 15.0, Color32::GOLD);
            ui.interact(text, ui.id().with((kind, grade)), Sense::hover()).on_hover_text(name);
            if let Some(owner) = buyer {
                let max = count.min(world.player_gold(owner) / price).min(u32::from(u16::MAX)) as u16;
                //按商品与品质固定购买按钮编号，避免上方售罄或滚动后松手误买下一行。
                let area = r.with_min_x(r.right() - 186.0);
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt((kind, grade))
                        .max_rect(area)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                child.set_clip_rect(ui.clip_rect().intersect(area));
                child.horizontal(|ui| {
                    for (label, quantity) in [(lang::tr("ui.hud.buy_one"), 1), (lang::tr("ui.hud.buy_much"), max)] {
                        ui.add_enabled_ui(max > 0, |ui| {
                            if skin_button(ui, tex, assets, label, vec2(88.0, 40.0), false).clicked() {
                                actions.player_commands.push(PlayerCommand::BuyFromShelf { id, kind, quality: grade, quantity });
                                actions.clicked_ui = true;
                            }
                        });
                    }
                });
            }
        }
    });
}
