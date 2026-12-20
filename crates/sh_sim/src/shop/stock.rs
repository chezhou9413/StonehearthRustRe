use sh_assets::i18n as lang;
use crate::campaigns::TownBannerBuff;
use crate::ecology::{BulletinKind, ShopItemOffer, TraderVisit, WeatherKind};
use crate::embark::KingdomKind;
use crate::storage::ItemQuality;
use crate::world::GameWorld;
use glam::Vec3;
use serde_json::Value;
use sh_assets::vanilla::monsters_gm::ShopEncounterDef;

//按事件边权重选择，不把王国同名商店合并。
fn weighted<'a>(options: &[(&'a str, f32)], roll: f32) -> Option<&'a str> {
    let mut point = roll * options.iter().map(|(_, w)| w).sum::<f32>();
    for &(key, weight) in options {
        point -= weight;
        if point <= 0.0 { return Some(key); }
    }
    None
}

impl GameWorld {
    //手动呼叫必须来自本城已建成且冷却结束的摊位。
    pub(crate) fn call_stall_trader(&mut self, owner: u8, stall_id: u32) {
        if !self.trader_calls_open(owner) || self.traders.iter().any(|t| t.stall == Some(stall_id)) { return; }
        let Some(index) = self.furniture.iter().position(|f| f.id == stall_id && f.owner == owner
            && f.built && f.is_market_stall() && !self.managed_stall(f) && f.stall_cooldown_hours <= 0.0
            && !f.should_restock && !self.dismantling_fixture(f) && !self.fixture_relocating(stall_id)) else { return };
        if self.spawn_trader_visit(owner, true).is_some() {
            self.furniture[index].stall_cooldown_hours = self.resources.shop_rules().call_cooldown_hours;
        }
    }

    //手动呼叫与定期商队使用各自的层级权重，再按层内权重挑选商店。
    pub(crate) fn spawn_trader_visit(&mut self, owner: u8, manual: bool) -> Option<u32> {
        if self.weather == WeatherKind::Titanstorm { return None; }
        let vanilla = self.resources.vanilla.clone()?;
        let gm = &vanilla.monsters_gm;
        let schedule = vanilla.caravans.schedule(self.player_kingdom(owner) == KingdomKind::RayyasChildren);
        let campaign = &gm.campaigns[schedule.campaign_index];
        let branch = if manual {
            &campaign.encounter_by_edge("wait_for_trader_call")?["out_edge"]
        } else {
            &campaign.encounter_by_edge("spawn_next_shop")?["generator_info"]["spawn_edge"]
        };
        let shops = |key: &str| gm.shops.iter().find(|s| s.campaign == campaign.key && s.key == key);
        let mut tiers = Vec::new();
        for edge in branch["out_edges"].as_array()? {
            //主包将两个王国的种子商共置于一个抽签项，各自检查王国条件。
            let target = &edge["out_edge"];
            let name = if let Some(name) = target.as_str() {
                name
            } else if let Some(names) = target["out_edges"].as_array() {
                let Some(name) = names.iter().filter_map(Value::as_str).find(|key| {
                    campaign.encounter_by_edge(key).is_some_and(|node| self.can_offer_return_trade(owner, node, None))
                }) else { continue };
                name
            } else { continue };
            if name.contains("returning_") {
                if !manual && self.resources.encounters.return_routes.contains_key(&(self.player_kingdom(owner) as u8)) { continue; }
                if !campaign.encounter_by_edge(name).is_some_and(|node| self.can_offer_return_trade(owner, node, None)) { continue; }
            } else if name != "iskender_caravan" {
                let Some(tier) = name.strip_prefix("tier_").and_then(|k| k.strip_suffix("_shops"))
                    .and_then(|n| n.parse::<u8>().ok()) else { continue };
                if tier > self.city_tier(owner).max(1) { continue; }
            }
            tiers.push((name, edge["weight"].as_f64()? as f32));
        }
        let tier = weighted(&tiers, self.next_rand_f32())?;
        if tier.contains("returning_") {
            return self.offer_return_trade(owner, tier, campaign.encounter_by_edge(tier)?, None, None);
        }
        let shop = if tier == "iskender_caravan" {
            shops(tier)?
        } else {
            let table = &campaign.encounter_by_edge(tier)?["out_edge"]["out_edges"];
            let choices: Vec<_> = table.as_array()?.iter().filter_map(|edge| {
                let name = edge["out_edge"].as_str()?;
                if self.resources.encounters.merchants.contains_key(name) {
                    self.plan_merchant(owner, name, 0)?;
                } else { shops(name)?; }
                Some((name, edge["weight"].as_f64()? as f32))
            }).collect();
            let key = weighted(&choices, self.next_rand_f32())?;
            if self.resources.encounters.merchants.contains_key(key) { return self.invite_merchant(owner, key, 0); }
            shops(key)?
        };
        self.open_shop(owner, shop)
    }

    //同一商品按规则顺序取首个正数库存。精良品是独立的一件货物。
    pub(super) fn open_shop(&mut self, owner: u8, shop: &ShopEncounterDef) -> Option<u32> {
        self.open_shop_at(owner, shop, None, None)
    }

    //指定摊位时同步会话和公告焦点，所有商店保留统一的库存和付款规则。
    pub(super) fn open_shop_at(&mut self, owner: u8, shop: &ShopEncounterDef, merchant: Option<String>, stall: Option<u32>) -> Option<u32> {
        let camp = Vec3::from_array(self.players.iter().find(|p| p.player_id == owner && p.is_camp_placed)?.camp_center);
        let pos = if let Some(id) = stall { self.furniture.iter().find(|f| f.id == id)?.pos } else { camp };
        let rules = *self.resources.shop_rules();
        let settings = rules.settings;
        let cunning = self.town(owner).has_banner(TownBannerBuff::Cunning);
        let scale = if cunning { settings.cunning_stock_multiplier } else { 1 };
        let gold = if cunning { shop.shopkeeper_gold.saturating_mul(settings.cunning_gold_multiplier) } else { shop.shopkeeper_gold };
        let items = if merchant.is_some() && self.resources.encounters.market.as_ref().is_some_and(|m| m.handles(&shop.key)) {
            self.market_stock(shop, scale)
        } else { self.caravan_stock(shop, scale) };
        if items.is_empty() {
            log::warn!("{}", lang::trf("sim.shop.shop_s_nothing_sell_round", &[format_args!("{}", shop.key)]));
            return None;
        }
        let id = self.alloc_entity_id();
        let count = items.len();
        self.traders.push(TraderVisit {
            merchant, stall, market: false, wanted: Vec::new(), exhibit: None, origin: None, artisan: None,
            id, owner, shop_name: shop.name.clone(), shopkeeper_gold: gold,
            remaining_hours: settings.visit_hours as f32, opened: false, escrow: Vec::new(), items,
        });
        let bid = self.push_bulletin(
            BulletinKind::Shop, shop.title.clone(),
            lang::message("sim.shop.merchants_here_growing_goods_please", &[format_args!("{count}"), format_args!("{}", settings.visit_hours)]), Some(id), Vec::new(),
        );
        if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == bid) {
            b.recipient = Some(owner);
            b.focus_pos = Some(pos.to_array());
        }
        Some(id)
    }

    //普通商队按货单顺序选择首条正数库存。
    fn caravan_stock(&mut self, shop: &ShopEncounterDef, scale: u32) -> Vec<ShopItemOffer> {
        let rules = *self.resources.shop_rules();
        let mut items = Vec::new();
        let mut listed = vec![false; self.resources.len()];
        for rule in &shop.entries {
            let fine_chance = rule.fine_percent.map_or(rules.fine_chance, |n| f32::from(n) / 100.0);
            for &rid in &rule.items {
                if listed[rid.0 as usize] { continue; }
                let min = rule.min_qty.saturating_mul(scale);
                let max = rule.max_qty.saturating_mul(scale);
                let range = u64::from(max - min) + 1;
                let qty = min + (u64::from(self.next_rand_u32()) % range) as u32;
                if qty == 0 { continue; }
                listed[rid.0 as usize] = true;
                let def = self.resources.get(rid);
                let variable = def.meta.variable_quality;
                let offer = ShopItemOffer {
                    key: def.key.clone(), name: def.display_name.clone(),
                    icon_path: def.icon_path.clone().unwrap_or_default(),
                    base_value: def.meta.net_worth_gold, price_multiplier: rule.price_multiplier,
                    stock: qty, is_talisman_job: None, quality: ItemQuality::Normal,
                };
                items.push(offer);
                if variable && self.next_rand_f32() < fine_chance {
                    items.push(ShopItemOffer {
                        stock: 1, quality: ItemQuality::Fine, ..items.last().unwrap().clone()
                    });
                }
            }
        }
        items
    }
}
