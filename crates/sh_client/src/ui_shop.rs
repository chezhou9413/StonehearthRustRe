use sh_assets::i18n as lang;
use crate::audio::SfxKind;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, WindowPosition, fitted_area, hover_sound, skin_button_variant, skin_tab, window_content};
use crate::ui_hud::{item, skin};
use egui::{Align2, Color32, Context, Rect, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::{AssetDatabase, i18n::{t, t_or}, vanilla::MaterialMask};
use sh_sim::{GameWorld, PlayerCommand, TraderVisit, storage::ItemQuality};

const GOLD: Color32 = Color32::from_rgb(0xec, 0xcd, 0x39);
const WARN_RED: Color32 = Color32::from_rgb(0xff, 0x82, 0x78);
const OK_GREEN: Color32 = Color32::from_rgb(0x9a, 0xe0, 0x78);
const PARTIAL_AMBER: Color32 = Color32::from_rgb(0xff, 0xce, 0x6e);
const MUTED: Color32 = Color32::from_rgb(0xbe, 0xb8, 0xaa);
const COIN: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/shop_bulletin_dialog/images/gold.png";

//打开另一家商店才重置选项。买卖页分别记录选择与搜索词。
#[derive(Default)]
pub(crate) struct ShopUi {
    restored: bool,
    displayed: Option<u32>,
    tab: usize,
    selected: [Option<(String, ItemQuality)>; 2],
    search: [String; 2],
}

//买卖页使用相同的物品卡片，价格和余量由模拟层给出。
#[derive(Clone, Copy)]
struct Offer<'a> {
    price_percent: u16,
    wanted_left: u32,
    key: &'a str,
    name: &'a str,
    quality: ItemQuality,
    count: u32,
    price: u32,
}

mod quote;
use quote::{draw_summary, TradeQuote};

//查询商店按钮与提示。
fn label(key: &str) -> String {
    t(&format!("stonehearth.ui.game.bulletin.shop.{key}"))
}

//读档时继续已打开的商店，关闭按钮、切换商队和 Esc 共用关窗结算。
pub(crate) fn draw(
    ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    state: &mut UiState, owner: u8, actions: &mut UiActions,
) {
    let shop = &mut state.shop;
    let active = &mut state.active_shop_trader_id;
    if !shop.restored {
        shop.restored = true;
        shop.displayed = world.traders.iter().find(|t| t.owner == owner && t.opened).map(|t| t.id);
        if active.is_none() { *active = shop.displayed; }
    }
    let trader = world.traders.iter().find(|t| Some(t.id) == *active && t.owner == owner);
    *active = trader.map(|t| t.id);
    if shop.displayed != *active {
        if let Some(trader_id) = shop.displayed {
            actions.player_commands.push(PlayerCommand::SetShopOpen { trader_id, open: false });
        }
        if let Some(trader_id) = *active {
            actions.player_commands.push(PlayerCommand::SetShopOpen { trader_id, open: true });
        }
        shop.displayed = *active;
        shop.reset_view();
    }
    let Some(trader) = trader else { return };
    let size = vec2(588.0, 646.0);
    let screen = ctx.available_rect();
    let start = pos2(screen.right() - size.x - 10.0, screen.top() + 330.0);
    let close = fitted_area(ctx, "sh_shop_dialog", size + vec2(0.0, 60.0), WindowPosition::TitleDrag(start), |ui, r| {
        let closed = window_content(ui, tex, assets, &lang::resolve_text(&trader.shop_name), size, true, |ui, tex| {
            shop.contents(ui, tex, assets, world, trader, actions);
        });
        let tabs = Rect::from_min_size(r.min + vec2(19.0, size.y + 5.0), vec2(320.0, 48.0));
        skin::region(ui, tabs, |ui| {
            ui.horizontal(|ui| {
                for (index, key) in ["buy_tab", "sell_tab"].into_iter().enumerate() {
                    let button = skin_tab(ui, tex, assets, &label(key), vec2(136.0, 48.0), shop.tab == index);
                    hover_sound(&button, actions);
                    if button.clicked() && shop.tab != index {
                        shop.tab = index;
                        actions.small_click = true;
                        actions.clicked_ui = true;
                    }
                }
            });
        });
        closed
    });
    if close == Some(true) {
        actions.player_commands.push(PlayerCommand::SetShopOpen { trader_id: trader.id, open: false });
        actions.extra_sfx.push(SfxKind::BulletinPageUp);
        actions.clicked_ui = true;
        *active = None;
        shop.displayed = None;
        shop.reset_view();
    }
}

impl ShopUi {
    //切换商人或关闭窗口时重置页签、选中项与两页搜索状态。
    fn reset_view(&mut self) {
        self.tab = 0;
        self.selected = [None, None];
        self.search[0].clear();
        self.search[1].clear();
    }

    //列表按名称排序后分组，同一品种不同品质独立成交。
    fn contents(
        &mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase,
        world: &GameWorld, trader: &TraderVisit, actions: &mut UiActions,
    ) {
        let buy = self.tab == 0;
        let area = ui.max_rect();
        let mut goods: Vec<_> = if buy {
            trader.items.iter().filter(|it| it.stock > 0).map(|it| Offer {
                price_percent: 100, wanted_left: 0,
                key: &it.key, name: lang::label(&it.name), quality: it.quality, count: it.stock, price: it.buy_price(&world.resources),
            }).collect()
        } else {
            world.shop_sales(trader.owner, trader).into_iter().filter(|it| it.available > 0).map(|it| Offer {
                price_percent: it.price_percent, wanted_left: it.wanted_left,
                key: it.key, name: lang::label(it.name), quality: it.quality, count: it.available, price: it.unit_price,
            }).collect()
        };
        goods.sort_by_key(|it| (it.price_percent <= 100, it.name, it.key, it.quality));

        let search_rect = Rect::from_min_size(area.min + vec2(10.0, 4.0), vec2(area.width() - 20.0, 30.0));
        let mut count_rect = Rect::NOTHING;
        skin::region(ui, search_rect, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let input = ui.push_id(("shop_search", trader.id, self.tab), |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search[self.tab])
                            .hint_text(lang::tr("ui.shop.search_name_item_id"))
                            .desired_width(344.0),
                    )
                }).inner;
                if input.clicked() || input.changed() {
                    actions.clicked_ui = true;
                }
                let has_text = !self.search[self.tab].is_empty();
                let clear = ui.add_enabled_ui(has_text, |ui| {
                    skin_button_variant(ui, tex, assets, lang::tr("ui.shop.clear"), vec2(66.0, 28.0), SkinButtonStyle::Metal)
                }).inner;
                if has_text {
                    hover_sound(&clear, actions);
                    if clear.clicked() {
                        self.search[self.tab].clear();
                        actions.small_click = true;
                        actions.clicked_ui = true;
                    }
                }
                count_rect = Rect::from_min_max(pos2(clear.rect.right() + 6.0, search_rect.top()), search_rect.right_bottom());
            });
        });

        let query = self.search[self.tab].trim().to_lowercase();
        let filtered: Vec<Offer<'_>> = goods.iter().copied().filter(|it| it.matches_query(&query)).collect();
        let count_text = if query.is_empty() {
            lang::trf("ui.shop.total_item", &[format_args!("{}", goods.len())])
        } else {
            lang::trf("ui.shop.items", &[format_args!("{}", filtered.len()), format_args!("{}", goods.len())])
        };
        if count_rect.is_positive() {
            skin::caption(ui, count_rect, Align2::RIGHT_CENTER, &count_text, 13.5, MUTED);
        }

        let mut categories: Vec<(&str, Vec<Offer<'_>>)> = Vec::new();
        let split_food = world.ace_enabled();
        for &it in &filtered {
            let cat = world.resources.find(it.key).map_or("other", |id| {
                let meta = &world.resources.get(id).meta;
                if split_food && meta.raw_category == "food" && meta.material_mask.intersects(MaterialMask(MaterialMask::PREPARED_FOOD)) {
                    "food_prepared"
                } else { meta.raw_category.as_str() }
            });
            if let Some((_, list)) = categories.iter_mut().find(|(name, _)| *name == cat) {
                list.push(it);
            } else {
                categories.push((cat, vec![it]));
            }
        }

        let summary = Rect::from_min_size(area.left_bottom() + vec2(10.0, -141.0), vec2(area.width() - 20.0, 64.0));
        let list = Rect::from_min_max(area.min + vec2(10.0, 38.0), pos2(area.right(), summary.top() - 6.0));
        let mut quick_trade_one = false;
        let selected = &mut self.selected[self.tab];
        skin::region(ui, list, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("shop_goods", trader.id, self.tab, &query))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if categories.is_empty() {
                        let (well, _) = ui.allocate_exact_size(vec2((ui.available_width() - 10.0).max(120.0), 96.0), Sense::hover());
                        skin::well(ui, tex, assets, well);
                        let empty_msg = if goods.is_empty() {
                            if buy { lang::tr("ui.shop.caravan_nothing_sell") } else { lang::tr("ui.shop.town_nothing_sell") }
                        } else {
                            lang::tr("ui.shop.matching_items")
                        };
                        skin::caption(ui, well, Align2::CENTER_CENTER, empty_msg, 15.0, MUTED);
                        return;
                    }
                    for (category, items) in categories {
                        let title = t_or(&format!("stonehearth.ui.game.entities.item_categories.{category}"), category);
                        let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                        skin::caption(ui, header, Align2::LEFT_CENTER, &title, 17.0, Color32::WHITE);
                        let rows = items.len().div_ceil(5);
                        let (well, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * 84.0 + 25.0), Sense::hover());
                        if !ui.is_rect_visible(well) { continue; }
                        skin::well(ui, tex, assets, well);
                        for (idx, it) in items.into_iter().enumerate() {
                            let cell = well.min + vec2(16.0 + (idx % 5) as f32 * 92.0, 18.0 + (idx / 5) as f32 * 84.0);
                            let rect = Rect::from_min_size(cell, Vec2::splat(72.0));
                            if !ui.is_rect_visible(rect) { continue; }
                            let response = it.tile(ui, tex, assets, world, rect, it.selected(selected));
                            if response.clicked() || response.secondary_clicked() {
                                *selected = Some((it.key.to_owned(), it.quality));
                                actions.extra_sfx.push(SfxKind::BulletinPopup);
                                actions.clicked_ui = true;
                                if response.secondary_clicked() { quick_trade_one = true; }
                            }
                        }
                    }
                });
        });

        //在当前筛选货单中解析选中项，避免滚出视口时失效或切单后沿用过期数据。
        let chosen = filtered.iter().copied().find(|it| it.selected(selected));
        if chosen.is_none() { *selected = None; }
        let gold = world.shop_gold(trader.owner);
        let quote = chosen.map(|offer| {
            TradeQuote::new(offer, buy, world, trader, gold)
        });

        for (key, value, y) in [("shopkeeper_gold_label", trader.shopkeeper_gold, 43.0), ("shop_gold_label", gold, 16.0)] {
            let row = Rect::from_min_size(area.left_bottom() + vec2(8.0, -y - 24.0), vec2(188.0, 24.0));
            skin::caption(ui, row, Align2::LEFT_CENTER, &label(key), 15.0, Color32::WHITE);
            let amount = Rect::from_min_max(row.min, row.max - vec2(28.0, 0.0));
            skin::caption(ui, amount, Align2::RIGHT_CENTER, &value.to_string(), 16.0, GOLD);
            skin::picture(ui, tex, assets, COIN, Rect::from_min_size(amount.right_top() + vec2(3.0, 0.0), Vec2::splat(24.0)));
        }

        let mut trade_count = if quick_trade_one && quote.as_ref().is_some_and(|q| q.batches[0].enabled) {
            1
        } else {
            0
        };
        let mut hovered_batch = None;
        let buttons = Rect::from_min_size(area.right_bottom() - vec2(344.0, 62.0), vec2(340.0, 52.0));
        skin::region(ui, buttons, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let action = if buy { "buy" } else { "sell" };
                for (idx, suffix) in ["1", "10", "all"].into_iter().enumerate() {
                    let batch = quote.as_ref().map(|q| &q.batches[idx]);
                    let enabled = batch.is_some_and(|b| b.enabled);
                    let name = label(&format!("{action}_{suffix}"));
                    let button = ui.add_enabled_ui(enabled, |ui| {
                        skin_button_variant(ui, tex, assets, &name, vec2(110.0, 48.0), SkinButtonStyle::Green)
                    }).inner;
                    if button.hovered() || ui.rect_contains_pointer(button.rect) {
                        hovered_batch = Some(idx);
                    }
                    if let Some(batch) = batch {
                        if enabled {
                            hover_sound(&button, actions);
                            if button.clicked() { trade_count = batch.count; }
                            button.on_hover_text(&batch.tip);
                        } else {
                            button.on_disabled_hover_text(&batch.tip);
                        }
                    } else {
                        button.on_disabled_hover_text(lang::tr("ui.shop.select_item_first"));
                    }
                }
            });
        });

        draw_summary(ui, tex, assets, summary, buy, quote.as_ref(), hovered_batch);

        if let Some(q) = quote && trade_count > 0 && trade_count <= q.max_tradeable {
            actions.player_commands.push(PlayerCommand::ShopTransaction {
                trader_id: trader.id, is_buy: buy,
                item_key: sh_sim::shop::encode_sale_key(q.offer.key, q.offer.quality), count: trade_count,
            });
            actions.clicked_ui = true;
        }
    }
}

impl Offer<'_> {
    //同名物品按资源键与品质匹配，库存变化不影响选择。
    fn selected(&self, current: &Option<(String, ItemQuality)>) -> bool {
        current.as_ref().is_some_and(|(key, quality)| key == self.key && *quality == self.quality)
    }

    //同时匹配本地化显示名与原始物品键，忽略大小写。
    fn matches_query(&self, query: &str) -> bool {
        query.is_empty() || self.name.to_lowercase().contains(query) || self.key.to_lowercase().contains(query)
    }

    //品质、单价、余量和选框分别使用物品栏中的位置。
    fn tile(
        &self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase,
        world: &GameWorld, rect: Rect, selected: bool,
    ) -> egui::Response {
        let id = ui.id().with((self.key, self.quality));
        let response = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let resource = world.resources.find(self.key).map(|id| world.resources.get(id));
        if let Some(path) = resource.and_then(|d| d.icon_path.as_deref()) {
            skin::picture(ui, tex, assets, path, rect);
        } else {
            skin::caption(ui, rect.shrink(3.0), Align2::LEFT_TOP, self.name, 13.0, Color32::WHITE);
        }
        if response.hovered() { ui.painter().rect_filled(rect, 0.0, Color32::from_white_alpha(32)); }
        if selected {
            let frame = Rect::from_min_size(rect.min + vec2(-4.0, -6.0), vec2(84.0, 82.0));
            skin::picture(ui, tex, assets, "stonehearth/ui/root/css/images/gui/select_box.png", frame);
        }
        item::badge(ui, tex, assets, Rect::from_min_size(rect.min - Vec2::splat(5.0), Vec2::splat(25.0)), self.quality);
        let price = Rect::from_min_max(rect.min, rect.max + vec2(6.0, -20.0));
        let color = if self.price_percent > 100 { OK_GREEN } else if self.price_percent < 100 { WARN_RED } else { GOLD };
        skin::caption(ui, price, Align2::RIGHT_BOTTOM, &format!("{}g", self.price), 16.0, color);
        skin::caption(ui, Rect::from_min_max(rect.min, rect.max - vec2(4.0, 0.0)),
            Align2::RIGHT_BOTTOM, &self.count.to_string(), 16.0, Color32::WHITE);
        response.on_hover_ui(|ui| {
            ui.strong(self.name);
            if self.price_percent != 100 {
                ui.colored_label(color, lang::trf("ui.shop.buying_usual_price", &[format_args!("{}", self.price_percent)]));
                if self.wanted_left < u32::MAX {
                    ui.label(lang::trf("ui.shop.more_price_then_next_price", &[format_args!("{}", self.wanted_left)]));
                }
            }
            ui.label(format!("{}　×{}　{}g", item::description(self.quality, None), self.count, self.price));
            if let Some(def) = resource { item::equipment_stats(ui, def); }
            ui.weak(self.key);
            if let Some(def) = resource && def.meta.appeal != 0.0 {
                ui.label(lang::trf("ui.shop.appeal", &[format_args!("{:+}", self.quality.appeal(&world.resources, def.meta.appeal))]));
            }
        })
    }
}
