use sh_assets::i18n as lang;
use crate::{ui_assets::UiTextures, ui_hud::skin};
use egui::{Align2, Color32, CornerRadius, FontId, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, ResourceId, storage::ItemQuality};

const UV: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
const GOLD: Color32 = Color32::from_rgb(242, 200, 75);
const OK: Color32 = Color32::from_rgb(156, 214, 166);
const ERR: Color32 = Color32::from_rgb(242, 98, 98);
const ERR_BG: Color32 = Color32::from_rgba_premultiplied(86, 20, 20, 128);
const ROW_BG: Color32 = Color32::from_rgba_premultiplied(14, 14, 14, 14);
const QUALITIES: [Color32; 4] = [Color32::from_rgb(102, 110, 120), Color32::from_rgb(66, 138, 88), Color32::from_rgb(62, 122, 192), Color32::from_rgb(186, 126, 48)];

//绘制单方只读交易核对清单，顶部固定金币余额，下方按品质滚动展示货物。
pub(super) fn draw(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase,
    world: &GameWorld, owner: u8, items: &[(String, u32)], gold: u32,
) -> bool {
    let balance = world.player_gold(owner);
    let stock = if items.is_empty() { Vec::new() } else { world.trade_stock(owner) };
    let mut rows: Vec<_> = items.iter().map(|(key, need)| match world.trade_item(key) {
        Some((id, q)) => (
            world.resources.get(id).display_name.as_str(),
            Some((id, q)),
            *need,
            stock[id.0 as usize][q as usize - 1],
        ),
        None => (key.as_str(), None, *need, 0),
    }).collect();
    rows.sort_by_key(|(name, item, _, _)| (item.map_or(usize::MAX, |(_, q)| q as usize), *name));
    ui.push_id(("exchange_review", owner), |ui| {
        draw_gold(ui, gold, balance);
        ui.add_space(4.0);
        ScrollArea::vertical().id_salt(("exchange_review_scroll", owner)).auto_shrink([false, false]).show(ui, |ui| {
            if rows.is_empty() {
                ui.add_space(16.0);
                let tip = if gold > 0 { lang::tr("ui.multiplayer.gold_only") } else { lang::tr("ui.multiplayer.nothing_give") };
                ui.vertical_centered(|ui| ui.weak(tip));
                return;
            }
            for &(name, item, need, have) in &rows {
                draw_row(ui, tex, assets, name, item, need, have);
                ui.add_space(4.0);
            }
        });
    });
    rows.iter().all(|(_, item, need, have)| item.is_some() && *need > 0 && need <= have)
}

//绘制顶部固定的交出金币与实时可用余额栏。
fn draw_gold(ui: &mut Ui, gold: u32, balance: u32) {
    let short = gold.saturating_sub(balance);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().max(260.0), 30.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), if short > 0 { ERR_BG } else { ROW_BG });
    p.text(pos2(rect.left() + 8.0, rect.center().y), Align2::LEFT_CENTER, lang::trf("ui.multiplayer.gold", &[format_args!("{gold}")]), FontId::proportional(14.0), if short > 0 { ERR } else { GOLD });
    let (tip, color) = if short > 0 { (lang::trf("ui.multiplayer.balance_short", &[format_args!("{balance}"), format_args!("{short}")]), ERR) } else { (lang::trf("ui.multiplayer.balance", &[format_args!("{balance}")]), OK) };
    p.text(pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, tip, FontId::proportional(13.0), color);
}

//绘制单条货物行，包含图标、品质徽章、名称与库存状态。
fn draw_row(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, name: &str, item: Option<(ResourceId, ItemQuality)>, need: u32, have: u32) {
    let short = need.saturating_sub(have);
    let bad = item.is_none() || short > 0;
    let fg = if bad { ERR } else { Color32::WHITE };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(260.0), 38.0), Sense::hover());
    let icon_rect = Rect::from_min_size(pos2(rect.left() + 5.0, rect.center().y - 14.0), vec2(28.0, 28.0));
    let badge_rect = Rect::from_min_size(pos2(icon_rect.right() + 6.0, rect.center().y - 10.0), vec2(46.0, 20.0));
    let name_rect = Rect::from_min_max(pos2(badge_rect.right() + 6.0, rect.top() + 2.0), pos2((rect.right() - 126.0).max(badge_rect.right() + 36.0), rect.bottom() - 2.0));
    if !ui.is_rect_visible(rect) { return; }
    let icon = item.map(|(id, _)| tex.resource_icon(ui.ctx(), assets, id));
    let (badge, badge_bg, status) = match item {
        Some((_, q)) => (q.label(), QUALITIES[q as usize - 1], if short > 0 { lang::trf("ui.multiplayer.short_available", &[format_args!("{short}"), format_args!("{have}")]) } else { lang::trf("ui.multiplayer.available", &[format_args!("{have}")]) }),
        None => (lang::tr("ui.multiplayer.missing"), ERR, lang::tr("ui.multiplayer.cannot_trade_item").to_string()),
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), if bad { ERR_BG } else { ROW_BG });
    if let Some(tex_icon) = &icon { p.image(tex_icon.id(), icon_rect, UV, Color32::WHITE); }
    else { p.rect_filled(icon_rect, CornerRadius::same(4), ERR); p.text(icon_rect.center(), Align2::CENTER_CENTER, "?", FontId::proportional(15.0), Color32::WHITE); }
    p.rect_filled(badge_rect, CornerRadius::same(4), badge_bg);
    p.text(badge_rect.center(), Align2::CENTER_CENTER, badge, FontId::proportional(11.0), Color32::WHITE);
    p.text(pos2(rect.right() - 6.0, rect.top() + 11.0), Align2::RIGHT_CENTER, format!("×{need}"), FontId::proportional(13.0), fg);
    p.text(pos2(rect.right() - 6.0, rect.bottom() - 10.0), Align2::RIGHT_CENTER, &status, FontId::proportional(11.5), if bad { ERR } else { OK });
    let _ = skin::fitted_caption(ui, name_rect, Align2::LEFT_CENTER, name, 15.0, 11.0, fg);
    resp.on_hover_text(lang::trf("ui.multiplayer.needed", &[format_args!("{name}"),
        format_args!("{badge}"),
        format_args!("{need}"),
        format_args!("{status}")]));
}
