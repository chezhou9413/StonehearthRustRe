use sh_assets::i18n as lang;
use super::*;

//单个批量按钮的可成交数量、金额及状态说明。
pub(super) struct BatchOption {
    pub(super) count: u32,
    pub(super) enabled: bool,
    pub(super) tip: String,
}

//当前选中物品的实时可交易上限与三档批量测算。
pub(super) struct TradeQuote<'a> {
    pub(super) offer: Offer<'a>,
    pub(super) max_tradeable: u32,
    pub(super) batches: [BatchOption; 3],
}

//展示当前选中物品的单价、可交易数量与所选批量合计或欠款提示。
pub(super) fn draw_summary(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect,
    buy: bool, quote: Option<&TradeQuote<'_>>, hovered_batch: Option<usize>,
) {
    skin::well(ui, tex, assets, rect);
    let inner = rect.shrink2(vec2(12.0, 8.0));
    let mid_y = inner.center().y;
    let row1 = Rect::from_min_max(inner.min, pos2(inner.right(), mid_y));
    let row2 = Rect::from_min_max(pos2(inner.left(), mid_y), inner.max);
    let Some(q) = quote else {
        let prompt = if buy {
            lang::tr("ui.shop.select_item_buy_right_click")
        } else {
            lang::tr("ui.shop.select_item_sell_right_click")
        };
        skin::caption(ui, row1, Align2::LEFT_CENTER, prompt, 14.5, Color32::WHITE);
        skin::caption(ui, row2, Align2::LEFT_CENTER, lang::tr("ui.shop.filter_name_item_id_buy"), 13.0, MUTED);
        return;
    };
    let title = if q.offer.quality == ItemQuality::Normal {
        q.offer.name.to_owned()
    } else {
        format!("{}（{}）", q.offer.name, item::description(q.offer.quality, None))
    };
    let split_x = row1.left() + 252.0;
    let name_rect = Rect::from_min_max(row1.min, pos2(split_x - 6.0, row1.bottom()));
    let stats_rect = Rect::from_min_max(pos2(split_x, row1.top()), row1.max);
    skin::caption(ui, name_rect, Align2::LEFT_CENTER, &title, 15.0, Color32::WHITE);
    let stats = if buy {
        lang::trf("ui.shop.price_g_stock_buy", &[format_args!("{}", q.offer.price),
                    format_args!("{}", q.offer.count),
                    format_args!("{}", q.max_tradeable)])
    } else {
        lang::trf("ui.shop.first_item_g_owned_sell", &[format_args!("{}", q.offer.price),
                    format_args!("{}", q.offer.count),
                    format_args!("{}", q.max_tradeable)])
    };
    let stats_color = if q.max_tradeable > 0 { GOLD } else { WARN_RED };
    skin::caption(ui, stats_rect, Align2::RIGHT_CENTER, &stats, 14.0, stats_color);

    let batch = &q.batches[hovered_batch.unwrap_or(2)];
    let color = if !batch.enabled { WARN_RED } else if batch.count < q.offer.count && hovered_batch.is_none() {
        PARTIAL_AMBER
    } else { OK_GREEN };
    skin::caption(ui, row2, Align2::LEFT_CENTER, &batch.tip, 13.5, color);
}

impl<'a> TradeQuote<'a> {
    //成交量同时受供货数、付款余额和收款容量限制。乘法先扩展到 64 位。
    pub(super) fn new(offer: Offer<'a>, buy: bool, world: &GameWorld, trader: &TraderVisit, player_gold: u32) -> Self {
        let shopkeeper_gold = trader.shopkeeper_gold;
        let active = trader.opened && trader.remaining_hours > 0.0;
        let (payer, receiver) = if buy { (player_gold, shopkeeper_gold) } else { (shopkeeper_gold, player_gold) };
        let quote = |n| world.shop_sale_quote(trader, offer.key, offer.quality, n);
        let max_tradeable = if !active { 0 } else if buy {
            offer.count.min(payer / offer.price).min((u32::MAX - receiver) / offer.price)
        } else { quote(offer.count).0 };
        let action = if buy { lang::tr("ui.shop.buy") } else { lang::tr("ui.shop.sell") };
        let wallet = if buy { lang::tr("ui.shop.gold") } else { lang::tr("ui.shop.merchant_gold") };
        let batch = |count: u32, all: bool| {
            let need = if all { offer.count } else { count };
            let (total, required) = if buy {
                (u64::from(count) * u64::from(offer.price), u64::from(need) * u64::from(offer.price))
            } else {
                let (_, paid, full) = quote(need);
                (u64::from(paid), full)
            };
            let short = required.saturating_sub(u64::from(payer));
            let enabled = count > 0 && count <= max_tradeable;
            let tip = if !active {
                lang::tr("ui.shop.caravan_leaving_trade_closed").to_owned()
            } else if need > offer.count {
                lang::trf("ui.shop.only_available_cannot", &[format_args!("{}", offer.count), format_args!("{action}"), format_args!("{need}")])
            } else if all && enabled && count < need {
                let reason = if short > 0 { lang::trf("ui.shop.need_g_more_trade_all", &[format_args!("{short}"), format_args!("{wallet}")]) }
                    else { lang::tr("ui.shop.gold_limit_reached").to_owned() };
                lang::trf("ui.shop.up_g", &[format_args!("{action}"),
                            format_args!("{count}"),
                            format_args!("{total}"),
                            format_args!("{reason}")])
            } else if !enabled && short > 0 {
                lang::trf("ui.shop.needs_g_more", &[format_args!("{action}"),
                            format_args!("{need}"),
                            format_args!("{wallet}"),
                            format_args!("{short}")])
            } else if !enabled {
                lang::tr("ui.shop.recipient_reached_gold_limit").to_owned()
            } else {
                lang::trf("ui.shop.g", &[format_args!("{action}"), format_args!("{count}"), format_args!("{total}")])
            };
            BatchOption { count, enabled, tip }
        };
        Self { offer, max_tradeable, batches: [batch(1, false), batch(10, false), batch(max_tradeable, true)] }
    }
}
