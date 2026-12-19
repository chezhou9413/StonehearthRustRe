use crate::crafting::{ALL_RECIPES, CraftOutput};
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
    //按物品品质净值与狡黠旗帜加成计算收购单价。
    pub(super) fn sale_price(&self, trader: &TraderVisit, key: &str, quality: ItemQuality) -> Option<u32> {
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
            ALL_RECIPES
                .iter()
                .find_map(|r| match r.output {
                    CraftOutput::Item { key: k, .. } if k == key => Some(r.worth),
                    _ => None,
                })
                .or_else(|| offer.map(|it| it.base_value))?
        };
        if worth == 0 {
            return None;
        }
        let quality_worth = quality.net_worth(&self.resources, worth) as f32;
        let bonus = if self.town(trader.owner).has_banner(crate::campaigns::TownBannerBuff::Cunning) {
            self.resources.shop_rules().settings.cunning_resale_multiplier
        } else { 1.0 };
        Some((quality_worth * bonus).round().max(1.0) as u32)
    }
}
