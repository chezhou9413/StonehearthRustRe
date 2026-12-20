use sh_assets::i18n as lang;
use std::collections::HashMap;
use egui::{Align2, Color32, FontId, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, shop::encode_sale_key, storage::ItemQuality};
use crate::{ui::UiActions, ui_assets::UiTextures, ui_build_designer::{card_clicked, scrolled_since_press},
    ui_game_skin::{SkinButtonStyle, skin_button_variant}, ui_hud::skin};
use super::{Filters, GOLD, SHORT};

const CELL: f32 = 52.0;
const MUTED: Color32 = Color32::from_rgb(178, 171, 158);

//同种商品分品质保留库存和报价，筛选只影响上面的库存。
struct CatalogRow { def_idx: usize, quality: ItemQuality, stock: u32, selected: u32, visible: bool }

//两块货架共用一次库存查询。补货或预约改变库存时仍能从报价中移除缺货品。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    owner: u8, items: &mut Vec<(String, u32)>, filter: &mut Filters, actions: &mut UiActions) -> bool {
    let rows = collect_rows(world, owner, items, &filter.search);
    let available: Vec<_> = rows.iter().filter(|r| r.visible && r.stock > r.selected).collect();
    let chosen: Vec<_> = rows.iter().filter(|r| r.selected > 0).collect();
    let area = ui.available_rect_before_wrap();
    let height = area.height() - 76.0;
    let stock = Rect::from_min_size(area.min, vec2(area.width(), height * 0.58));
    let offer = Rect::from_min_max(stock.left_bottom() + vec2(0.0, 76.0), area.max);
    for (rect, list, bottom) in [(stock, &available, false), (offer, &chosen, true)] {
        ui.painter().rect_filled(rect, 2.0, Color32::from_rgb(33, 30, 28));
        skin::region(ui, rect.shrink(3.0), |ui| {
            grid(ui, tex, assets, world, list, bottom, filter, actions);
        });
    }

    let local = owner == world.viewer;
    let current = rows.iter().find(|r| filter.selected == Some((r.def_idx, r.quality))
        && (r.selected > 0 || r.visible));
    let mut next = None;
    for (i, adding) in [true, false].into_iter().enumerate() {
        let rect = Rect::from_min_size(stock.left_bottom() + vec2(0.0, 4.0 + i as f32 * 35.0), vec2(area.width(), 32.0));
        let label = match (local, adding) {
            (true, true) => lang::tr("ui.multiplayer.delivery"), (false, true) => lang::tr("ui.multiplayer.request"),
            (true, false) => lang::tr("ui.multiplayer.withdraw"), (false, false) => lang::tr("ui.multiplayer.cancel"),
        };
        let text = if adding {
            current.map(|r| format!("{} · {}", world.resources.items[r.def_idx].display_name, r.quality.label()))
                .unwrap_or_else(|| lang::tr("ui.multiplayer.choose_inventory").to_owned())
        } else {
            lang::trf("ui.multiplayer.items", &[format_args!("{}", if local { lang::tr("ui.multiplayer.give") } else { lang::tr("ui.multiplayer.receive") }),
                        format_args!("{}", chosen.iter().map(|r| u64::from(r.selected)).sum::<u64>())])
        };
        let caption = Rect::from_min_max(rect.min, rect.max - vec2(219.0, 0.0));
        skin::fitted_caption(ui, caption, Align2::LEFT_CENTER, &text, 15.0, 11.0, if adding { Color32::WHITE } else { GOLD });
        let enabled = current.is_some_and(|r| if adding { r.stock > r.selected } else { r.selected > 0 });
        skin::region(ui, Rect::from_min_max(rect.right_top() - vec2(214.0, 0.0), rect.max), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.add_enabled_ui(enabled, |ui| {
                    for (n, title) in [(1, format!("{label} 1")), (10, format!("{label} 10")),
                        (u32::MAX, if adding { lang::tr("ui.multiplayer.all") } else { lang::tr("ui.multiplayer.remove") }.to_owned())] {
                        let style = if adding { SkinButtonStyle::Green } else { SkinButtonStyle::Warn };
                        if skin_button_variant(ui, tex, assets, &title, vec2(68.0, 31.0), style).clicked()
                            && let Some(r) = current {
                            next = Some(if adding { r.selected.saturating_add(n).min(r.stock) } else { r.selected.saturating_sub(n) });
                        }
                    }
                });
            });
        });
    }
    if let (Some(r), Some(n)) = (current, next) {
        set_count(items, &encode_sale_key(&world.resources.items[r.def_idx].uri, r.quality), n);
        actions.small_click = true;
    }
    chosen.iter().all(|r| r.selected <= r.stock)
}

//按可见行绘制图标，选中键不随滚动、排序或同名货物的品质变化。
fn grid(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    rows: &[&CatalogRow], bottom: bool, filter: &mut Filters, actions: &mut UiActions) {
    if rows.is_empty() {
        let label = if bottom { lang::tr("ui.multiplayer.items_offered_yet") } else if filter.search.is_empty() { lang::tr("ui.multiplayer.stock_left") } else { lang::tr("ui.multiplayer.matching_items") };
        ui.painter().text(ui.available_rect_before_wrap().center(), Align2::CENTER_CENTER, label, FontId::proportional(14.0), MUTED);
        return;
    }
    let cols = (((ui.available_width() - 14.0) / CELL) as usize).max(1);
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().id_salt(("trade_grid", bottom)).auto_shrink([false, false])
        .show_rows(ui, CELL, rows.len().div_ceil(cols), |ui, range| {
            let scrolled = scrolled_since_press(ui, ui.cursor().top());
            for line in range {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), CELL), Sense::hover());
                for (i, r) in rows[line * cols..].iter().take(cols).enumerate() {
                    let def = &world.resources.items[r.def_idx];
                    let rect = Rect::from_min_size(row.min + vec2(i as f32 * CELL, 0.0), vec2(CELL, CELL)).shrink(2.0);
                    let key = (r.def_idx, r.quality);
                    let resp = ui.interact(rect, ui.id().with((bottom, key)), Sense::click());
                    if card_clicked(&resp, scrolled) {
                        filter.selected = Some(key);
                        actions.small_click = true;
                    }
                    let shortage = r.stock < r.selected;
                    let (bg, fg) = quality_colors(r.quality as u8);
                    let border = if shortage { SHORT } else if filter.selected == Some(key) { GOLD }
                        else if resp.hovered() { Color32::WHITE } else { bg };
                    ui.painter().rect(rect, 2.0, bg.gamma_multiply(0.6), Stroke::new(2.0_f32, border), StrokeKind::Inside);
                    skin::icon(ui, &tex.resource_icon(ui.ctx(), assets, def.id), rect.shrink(5.0), Color32::WHITE);
                    let count = if bottom { r.selected } else { r.stock - r.selected };
                    let badge = Rect::from_min_max(rect.min + vec2(3.0, 29.0), rect.max - vec2(2.0, 2.0));
                    ui.painter().rect_filled(badge, 1.0, Color32::from_black_alpha(182));
                    skin::fitted_caption(ui, badge, Align2::RIGHT_CENTER, &count.to_string(), 14.0, 10.0, if shortage { SHORT } else { fg });
                    resp.on_hover_text(lang::trf("ui.multiplayer.n_available_selected", &[format_args!("{}", def.display_name),
                        format_args!("{}", r.quality.label()),
                        format_args!("{}", r.stock),
                        format_args!("{}", r.selected),
                        format_args!("{}", if shortage { lang::tr("ui.multiplayer.ninsufficient_stock_reduce_offer") } else { "" })]));
                }
            }
        });
}

//汇总可用或已选商品并按名称、品质与资源键执行多关键词过滤。
fn collect_rows(world: &GameWorld, owner: u8, items: &[(String, u32)], search: &str) -> Vec<CatalogRow> {
    let selected: HashMap<_, _> = items.iter().filter_map(|(k, n)| Some((world.trade_item(k)?, *n))).collect();
    let terms: Vec<_> = search.split_whitespace().map(str::to_lowercase).collect();
    let stocks = world.trade_stock(owner);
    let mut rows = Vec::new();
    for (def_idx, def) in world.resources.items.iter().enumerate() {
        let counts = stocks[def_idx];
        if !def.meta.shop_sellable || (counts == [0; 4] && selected.is_empty()) { continue; }
        for (i, stock) in counts.into_iter().enumerate() {
            let quality = ItemQuality::from_u8((i + 1) as u8);
            let chosen = selected.get(&(def.id, quality)).copied().unwrap_or(0);
            if chosen == 0 && stock == 0 { continue; }
            let visible = terms.is_empty() || {
                let text = format!("{} {} {} {}", def.display_name, def.key, def.uri, quality.label()).to_lowercase();
                terms.iter().all(|term| text.contains(term))
            };
            rows.push(CatalogRow { def_idx, quality, stock, selected: chosen, visible });
        }
    }
    rows.sort_by_key(|row| {
        let def = &world.resources.items[row.def_idx];
        (def.ordinal, def.display_name.as_str(), row.quality)
    });
    rows
}

//更新指定商品的选中数量，归零时从列表中移除。
fn set_count(items: &mut Vec<(String, u32)>, key: &str, count: u32) {
    if let Some(pos) = items.iter().position(|(k, _)| k == key) {
        if count == 0 { items.remove(pos); } else { items[pos].1 = count; }
    } else if count > 0 { items.push((key.to_owned(), count)); }
}

//按品质等级返回徽章的背景色与前景色。
fn quality_colors(tier: u8) -> (Color32, Color32) {
    match tier {
        2 => (Color32::from_rgb(42, 96, 60), Color32::from_rgb(196, 245, 210)),
        3 => (Color32::from_rgb(44, 78, 128), Color32::from_rgb(198, 224, 255)),
        4 => (Color32::from_rgb(120, 88, 30), Color32::from_rgb(255, 232, 166)),
        _ => (Color32::from_rgb(64, 68, 78), Color32::from_rgb(220, 224, 232)),
    }
}
