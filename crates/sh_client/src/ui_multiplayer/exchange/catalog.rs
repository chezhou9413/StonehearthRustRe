use std::collections::HashMap;
use egui::{Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, shop::encode_sale_key, storage::ItemQuality};
use crate::{ui::UiActions, ui_assets::UiTextures, ui_build_designer::{card_clicked, scrolled_since_press}, ui_hud::skin::fitted_caption};

const ROW_H: f32 = 44.0;
const GOLD: Color32 = Color32::from_rgb(232, 194, 82);
const RED: Color32 = Color32::from_rgb(220, 74, 74);
const RED_TEXT: Color32 = Color32::from_rgb(255, 132, 132);
const MUTED: Color32 = Color32::from_rgb(164, 170, 182);

//每行只对应一种物品和一个品质，提交时才生成交易标识。
struct CatalogRow { def_idx: usize, quality: ItemQuality, stock: u32, selected: u32 }

//绘制单边交易商品清单，支持多关键词过滤、分品质展示与虚拟化滚动。
pub(super) fn draw(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    owner: u8, items: &mut Vec<(String, u32)>, search: &str, selected_only: bool, actions: &mut UiActions,
) {
    let rows = collect_rows(world, owner, items, search, selected_only);
    if rows.is_empty() {
        let msg = if !search.trim().is_empty() { "无匹配商品" } else if selected_only { "暂无已选商品" } else { "暂无可交易商品" };
        ui.painter().text(ui.available_rect_before_wrap().center(), Align2::CENTER_CENTER, msg, FontId::proportional(14.0), MUTED);
        return;
    }
    let step = if ui.input(|i| i.modifiers.shift) { 5 } else { 1 };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ScrollArea::vertical().id_salt(("exchange_catalog", owner)).auto_shrink([false, false]).show_rows(ui, ROW_H, rows.len(), |ui, range| {
            let scrolled = scrolled_since_press(ui, ui.cursor().top());
            let width = (ui.available_width() - 2.0).max(200.0);
            for row in &rows[range] {
                draw_row(ui, tex, assets, world, row, width, step, scrolled, items, actions);
            }
        });
    });
}

//汇总可用或已选商品并按名称、品质与资源键执行多关键词过滤。
fn collect_rows(world: &GameWorld, owner: u8, items: &[(String, u32)], search: &str, selected_only: bool) -> Vec<CatalogRow> {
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
            if chosen == 0 && (selected_only || stock == 0) { continue; }
            if !terms.is_empty() {
                let text = format!("{} {} {} {}", def.display_name, def.key, def.uri, quality.label()).to_lowercase();
                if !terms.iter().all(|term| text.contains(term)) { continue; }
            }
            rows.push(CatalogRow { def_idx, quality, stock, selected: chosen });
        }
    }
    rows.sort_by_key(|row| {
        let def = &world.resources.items[row.def_idx];
        (def.ordinal, def.display_name.as_str(), row.quality)
    });
    rows
}

//绘制单行商品卡片及右侧数量增减、全选或归零操作按钮。
#[allow(clippy::too_many_arguments)]
fn draw_row(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    row: &CatalogRow, width: f32, step: u32, scrolled: bool, items: &mut Vec<(String, u32)>, actions: &mut UiActions,
) {
    let def = &world.resources.items[row.def_idx];
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
    let (over, picked) = (row.selected > row.stock, row.selected > 0);
    let (fill, stroke) = if over { (Color32::from_rgba_unmultiplied(150, 36, 36, 90), Stroke::new(1.5_f32, RED)) }
        else if picked { (Color32::from_rgba_unmultiplied(160, 128, 36, 65), Stroke::new(1.5_f32, GOLD)) }
        else { (Color32::from_rgba_unmultiplied(34, 38, 46, 210), Stroke::new(1.0_f32, Color32::from_rgb(62, 68, 78))) };
    ui.painter().rect(rect, CornerRadius::same(5), fill, stroke, StrokeKind::Inside);
    let icon_rect = Rect::from_min_size(pos2(rect.left() + 6.0, rect.center().y - 16.0), vec2(32.0, 32.0));
    ui.painter().image(tex.resource_icon(ui.ctx(), assets, def.id).id(), icon_rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    let cy = rect.center().y - 12.0;
    let all_rect = Rect::from_min_size(pos2(rect.right() - 40.0, cy), vec2(34.0, 24.0));
    let inc_rect = Rect::from_min_size(pos2(all_rect.left() - 28.0, cy), vec2(24.0, 24.0));
    let qty_rect = Rect::from_min_size(pos2(inc_rect.left() - 40.0, cy), vec2(38.0, 24.0));
    let dec_rect = Rect::from_min_size(pos2(qty_rect.left() - 26.0, cy), vec2(24.0, 24.0));
    let (mid_left, mid_right) = (icon_rect.right() + 8.0, (dec_rect.left() - 8.0).max(icon_rect.right() + 48.0));
    let accent_fg = if over { RED_TEXT } else if picked { GOLD } else { Color32::WHITE };
    let _ = fitted_caption(ui, Rect::from_min_max(pos2(mid_left, rect.top() + 3.0), pos2(mid_right, rect.top() + 24.0)), Align2::LEFT_CENTER, &def.display_name, 15.0, 11.0, accent_fg);
    let (badge_bg, badge_fg) = quality_colors(row.quality as u8);
    let galley = ui.painter().layout_no_wrap(row.quality.label().to_owned(), FontId::proportional(11.0), badge_fg);
    let badge_w = (galley.size().x + 8.0).clamp(32.0, 74.0);
    let badge_rect = Rect::from_min_max(pos2(mid_left, rect.top() + 25.0), pos2((mid_left + badge_w).min(mid_right), rect.bottom() - 4.0));
    ui.painter().rect_filled(badge_rect, CornerRadius::same(3), badge_bg);
    ui.painter().galley(badge_rect.center() - galley.size() * 0.5, galley, badge_fg);
    let stock_rect = Rect::from_min_max(pos2(badge_rect.right() + 6.0, badge_rect.top()), pos2(mid_right, badge_rect.bottom()));
    let stock_text = if over { format!("可用 {} · 超 {}", row.stock, row.selected - row.stock) } else { format!("可用 {}", row.stock) };
    let _ = fitted_caption(ui, stock_rect, Align2::LEFT_CENTER, &stock_text, 12.0, 10.0, if over { RED_TEXT } else { MUTED });
    ui.painter().rect_filled(qty_rect, CornerRadius::same(4), if over { Color32::from_rgba_unmultiplied(120, 24, 24, 180) } else if picked { Color32::from_rgba_unmultiplied(92, 74, 22, 160) } else { Color32::from_rgba_unmultiplied(24, 27, 34, 180) });
    let _ = fitted_caption(ui, qty_rect, Align2::CENTER_CENTER, &row.selected.to_string(), 13.0, 10.0, if picked { accent_fg } else { MUTED });
    ui.interact(Rect::from_min_max(rect.min, pos2(dec_rect.left(), rect.bottom())), ui.id().with(("item", def.id, row.quality)), Sense::hover())
        .on_hover_text(format!("{}（{}）\n可用 {} 件，已选 {} 件", def.display_name, row.quality.label(), row.stock, row.selected));
    let (row_id, btn_border, clear) = (ui.id().with((def.id, row.quality)), Color32::from_rgb(112, 118, 132), row.selected >= row.stock);
    let (all_label, all_accent, all_target) = if clear { ("清", if over { RED } else { GOLD }, 0) } else { ("全", GOLD, row.stock) };
    let mut next = None;
    if action_button(ui, row_id.with("dec"), dec_rect, "-", picked, btn_border, scrolled) { next = Some(row.selected.saturating_sub(step)); }
    if action_button(ui, row_id.with("inc"), inc_rect, "+", row.selected < row.stock, btn_border, scrolled) { next = Some(row.selected.saturating_add(step).min(row.stock)); }
    if action_button(ui, row_id.with("all"), all_rect, all_label, true, all_accent, scrolled) { next = Some(all_target); }
    if let Some(count) = next { set_count(items, &encode_sale_key(&def.uri, row.quality), count); actions.small_click = true; }
}

//绘制数量操作按钮并在防滚动误触的点击时返回真。
fn action_button(ui: &mut Ui, id: Id, rect: Rect, label: &str, enabled: bool, accent: Color32, scrolled: bool) -> bool {
    let mut response = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    if enabled { response = response.on_hover_cursor(CursorIcon::PointingHand); }
    let fill = if !enabled { Color32::from_rgb(38, 40, 46) } else if response.is_pointer_button_down_on() { Color32::from_rgb(92, 98, 114) } else if response.hovered() { Color32::from_rgb(76, 82, 96) } else { Color32::from_rgb(56, 60, 70) };
    let (border, fg) = if enabled { (accent, Color32::WHITE) } else { (Color32::from_rgb(70, 74, 82), Color32::from_rgb(120, 124, 132)) };
    ui.painter().rect(rect, CornerRadius::same(4), fill, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.0), fg);
    enabled && card_clicked(&response, scrolled)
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
