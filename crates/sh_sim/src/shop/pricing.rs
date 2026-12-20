use crate::ecology::TraderVisit;
use crate::storage::ItemQuality;
use crate::world::GameWorld;

//解析售卖键，拆分物品名与品质档次，无后缀时默认普通品质
pub(crate) fn decode_sale_key(raw: &str) -> Option<(&str, ItemQuality)> {
    let (item, quality) = match raw.split_once('@') {
        Some((name, tier)) => {
            let quality = match tier {
                "1" => ItemQuality::Normal,
                "2" => ItemQuality::Fine,
                "3" => ItemQuality::Excellent,
                "4" => ItemQuality::Masterwork,
                _ => return None,
            };
            (name, quality)
        }
        None => (raw, ItemQuality::Normal),
    };

    (!item.trim().is_empty()).then_some((item, quality))
}

//计算按买家余额和卖家收款上限可成交的最大数量
pub(crate) fn affordable_quantity(
    requested: u32,
    price: u32,
    buyer_gold: u32,
    seller_gold: u32,
) -> u32 {
    if price == 0 {
        return 0;
    }

    let max_by_buyer = buyer_gold / price;
    let max_by_seller = (u32::MAX - seller_gold) / price;

    requested.min(max_by_buyer).min(max_by_seller)
}

impl GameWorld {
    //排除本次已经出售的商品，先确定必选求购，再从通过概率的候选中不重复抽取。
    pub(super) fn select_wanted(&mut self, visit: u32, def: &sh_assets::encounters::Merchant) {
        if def.wanted.is_empty() { return; }
        let trader = self.traders.iter().find(|t| t.id == visit).unwrap();
        let selling: Vec<_> = trader.items.iter().filter_map(|it| self.resources.find(&it.key)).collect();
        let mut wanted = Vec::new();
        let mut candidates = Vec::new();
        for (i, entry) in def.wanted.iter().enumerate() {
            if selling.iter().any(|id| entry.items.contains(id)) { continue; }
            match entry.chance {
                None => wanted.push((i, entry.quantity)),
                Some(p) if self.next_rand_u32() % 100 < u32::from(p) => candidates.push((i, entry.quantity)),
                _ => {}
            }
        }
        while !candidates.is_empty() && wanted.len() < usize::from(def.max_wanted) {
            let pick = self.next_rand_u32() as usize % candidates.len();
            wanted.push(candidates.swap_remove(pick));
        }
        wanted.sort_by_key(|&(i, _)| std::cmp::Reverse(def.wanted[i].price_percent));
        self.traders.iter_mut().find(|t| t.id == visit).unwrap().wanted = wanted;
    }

    //保留小数至求购加成结算后再取整，商店在售货物按折价收回。
    fn resale(&self, trader: &TraderVisit, key: &str, quality: ItemQuality) -> Option<f32> {
        if key.starts_with("unlocked:") {
            return None;
        }
        if let Some(id) = &trader.merchant
            && let Some(buys) = &self.resources.encounters.merchants.get(id)?.buys
            && !buys.contains(&self.resources.find(key)?) { return None; }
        let offer = trader.items.iter().find(|it| it.key == key && it.quality == quality);
        let worth = if let Some(id) = self.resources.find(key) {
            let def = self.resources.get(id);
            if !def.meta.shop_sellable || def.key != key {
                return None;
            }
            def.meta.net_worth_gold
        } else {
            offer?.base_value
        };
        if worth == 0 {
            return None;
        }
        let quality_worth = quality.net_worth(&self.resources, worth) as f32;
        let bonus = if self.town(trader.owner).has_banner(crate::campaigns::TownBannerBuff::Cunning) {
            self.resources.shop_rules().settings.cunning_resale_multiplier
        } else { 1.0 };
        let factor = self.resources.encounters.market.as_ref().filter(|m|
            trader.merchant.as_ref().is_some_and(|id| m.handles(id))
                && trader.items.iter().any(|it| it.key == key && it.stock > 0))
            .map_or(1.0, |m| f32::from(m.unwanted_percent) / 100.0);
        Some(quality_worth * bonus * factor)
    }

    //同一品种按最高剩余报价先结，配额用完后切到下一档，最后按基础价。
    fn price_bands<'a>(&'a self, trader: &'a TraderVisit, key: &str, base: f32)
        -> impl Iterator<Item = (u32, u32, Option<usize>, u16)> + 'a {
        let item = self.resources.find(key);
        let def = trader.merchant.as_ref().and_then(|id| self.resources.encounters.merchants.get(id));
        trader.wanted.iter().enumerate().filter_map(move |(index, &(slot, left))| {
            if left == 0 { return None; }
            let entry = &def?.wanted[slot];
            if !entry.items.contains(&item?) { return None; }
            let price = (base * f32::from(entry.price_percent) / 100.0).round().max(1.0) as u32;
            Some((price, left, Some(index), entry.price_percent))
        }).chain(std::iter::once((base.round().max(1.0) as u32, u32::MAX, None, 100)))
    }

    //列表只显示下一件实物的价格以及这一档还能成交的数量。
    pub(super) fn sale_price(&self, trader: &TraderVisit, key: &str, quality: ItemQuality) -> Option<(u32, u32, u16)> {
        let base = self.resale(trader, key, quality)?;
        let (price, left, _, percent) = self.price_bands(trader, key, base).next()?;
        Some((price, left, percent))
    }

    //客户端与权威端共用批量估价，分别返回可成交量、实付和未受余额限制的总报价。
    pub fn shop_sale_quote(&self, trader: &TraderVisit, key: &str, quality: ItemQuality, count: u32) -> (u32, u32, u64) {
        let Some(base) = self.resale(trader, key, quality) else { return (0, 0, 0) };
        let mut budget = trader.shopkeeper_gold.min(u32::MAX - self.shop_gold(trader.owner));
        let (mut need, mut paid, mut total) = (count, 0, 0_u64);
        let mut amount = 0;
        for (price, left, _, _) in self.price_bands(trader, key, base) {
            let span = need.min(left);
            total += u64::from(span) * u64::from(price);
            let n = span.min(budget / price);
            amount += n;
            paid += n * price;
            budget = if n == span { budget - n * price } else { 0 };
            need -= span;
            if need == 0 { break; }
        }
        (amount, paid, total)
    }

    //只扣减实际交付的数量，跨品质、重复开窗和读档都不刷新求购。
    pub(super) fn settle_sale(&mut self, ti: usize, key: &str, quality: ItemQuality, count: u32) -> u32 {
        let trader = &self.traders[ti];
        let base = self.resale(trader, key, quality).unwrap();
        let mut changes = Vec::new();
        let (mut need, mut paid) = (count, 0);
        for (price, left, index, _) in self.price_bands(trader, key, base) {
            let n = need.min(left);
            if let Some(i) = index { changes.push((i, n)); }
            paid += n * price;
            need -= n;
            if need == 0 { break; }
        }
        let trader = &mut self.traders[ti];
        for (i, n) in changes { trader.wanted[i].1 -= n; }
        trader.shopkeeper_gold -= paid;
        paid
    }
}
