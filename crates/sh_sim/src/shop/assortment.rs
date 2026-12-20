use std::collections::BTreeMap;
use crate::{GameWorld, ResourceId, ecology::ShopItemOffer, storage::ItemQuality};
use sh_assets::vanilla::monsters_gm::ShopEncounterDef;

impl GameWorld {
    //先掷每种货的数量，只在有货的品种中按稀有度不放回抽样，同一商品可以多次补货。
    pub(super) fn market_stock(&mut self, shop: &ShopEncounterDef, scale: u32) -> Vec<ShopItemOffer> {
        let resources = self.resources.clone();
        let market = resources.encounters.market.as_ref().unwrap();
        let merchant = &resources.encounters.merchants[&shop.key];
        let common = market.merchants.get(&shop.key).and_then(|m| m.common_weight)
            .unwrap_or(market.rarity_weights["common"]).get();
        let weight = |id: ResourceId| {
            let rarity = &resources.get(id).meta.rarity;
            if rarity == "common" { common } else { market.rarity_weights.get(rarity).map_or(common, |n| n.get()) }
        };
        let mut chosen = BTreeMap::new();
        let mut pool = Vec::new();
        for (i, rule) in shop.entries.iter().enumerate() {
            let limit = i.checked_sub(merchant.offers.len()).map_or(rule.items.len(), |j|
                usize::from(merchant.exclusive_offers[j].max_unique.get()));
            let min = rule.min_qty.saturating_mul(scale);
            let max = rule.max_qty.saturating_mul(scale);
            pool.clear();
            let mut sum = 0_u64;
            for &id in &rule.items {
                if resources.get(id).meta.net_worth_gold == 0 { continue; }
                let qty = self.loot_count([min, max]);
                if qty == 0 { continue; }
                let w = u64::from(weight(id));
                pool.push((id, qty, w));
                sum += w;
            }
            if limit < pool.len() {
                for i in 0..limit {
                    let mut roll = u64::from(self.next_rand_u32()) % sum;
                    let mut j = i;
                    while roll >= pool[j].2 { roll -= pool[j].2; j += 1; }
                    sum -= pool[j].2;
                    pool.swap(i, j);
                }
            }
            for &(id, qty, _) in pool.iter().take(limit) {
                let item = chosen.entry(id).or_insert((0_u32, rule));
                item.0 = item.0.saturating_add(qty);
            }
        }
        let mut offers = Vec::new();
        for (id, (qty, rule)) in chosen {
            let chance = weight(id);
            if chance < common && self.next_rand_u32() % u32::from(common) >= u32::from(chance) { continue; }
            let def = resources.get(id);
            let fine = match rule.fine_percent.unwrap_or(market.fine_percent) {
                0 => 0,
                100 => qty,
                n => (0..qty).filter(|_| self.next_rand_u32() % 100 < u32::from(n)).count() as u32,
            };
            for (stock, quality) in [(qty - fine, ItemQuality::Normal), (fine, ItemQuality::Fine)] {
                if stock == 0 { continue; }
                offers.push(ShopItemOffer {
                    key: def.key.clone(), name: def.display_name.clone(),
                    icon_path: def.icon_path.clone().unwrap_or_default(), base_value: def.meta.net_worth_gold,
                    price_multiplier: rule.price_multiplier, stock, is_talisman_job: None, quality,
                });
            }
        }
        offers
    }
}
