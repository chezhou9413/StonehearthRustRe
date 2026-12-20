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
            "请选择要购买的商品（右键可快捷购买 1 件）"
        } else {
            "请选择要出售的物品（右键可快捷出售 1 件）"
        };
        skin::caption(ui, row1, Align2::LEFT_CENTER, prompt, 14.5, Color32::WHITE);
        skin::caption(ui, row2, Align2::LEFT_CENTER, "可按显示名或物品键筛选货单，买卖两页搜索相互独立", 13.0, MUTED);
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
        format!("单价 {}g · 库存 {} · 可买 {}", q.offer.price, q.offer.count, q.max_tradeable)
    } else {
        format!("首件 {}g · 持有 {} · 可卖 {}", q.offer.price, q.offer.count, q.max_tradeable)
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
        let action = if buy { "购买" } else { "出售" };
        let wallet = if buy { "金币" } else { "商人金币" };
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
                "商队即将离开，当前不可成交".to_owned()
            } else if need > offer.count {
                format!("只有 {} 件，无法{action} {need} 件", offer.count)
            } else if all && enabled && count < need {
                let reason = if short > 0 { format!("全部成交还差 {short}g（{wallet}）") }
                    else { "已达收款上限".to_owned() };
                format!("最多{action} {count} 件，合计 {total}g · {reason}")
            } else if !enabled && short > 0 {
                format!("{action} {need} 件，{wallet}还差 {short}g")
            } else if !enabled {
                "收款方金币已达上限".to_owned()
            } else {
                format!("{action} {count} 件，合计 {total}g")
            };
            BatchOption { count, enabled, tip }
        };
        Self { offer, max_tradeable, batches: [batch(1, false), batch(10, false), batch(max_tradeable, true)] }
    }
}
