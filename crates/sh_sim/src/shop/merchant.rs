use sh_assets::i18n as lang;
use sh_assets::{encounters::Merchant, i18n::resolve_text, vanilla::monsters_gm::{ShopEncounterDef, ShopOfferRule}};
use crate::{GameWorld, PlacedFurniture, ecology::{TraderVisit, WeatherKind}};

impl GameWorld {
    //已签约的商人保留摊位直至离开，冷却只限制下次呼叫。
    fn usable_stall(&self, f: &PlacedFurniture, owner: u8, key: &str, def: &Merchant) -> bool {
        f.owner == owner && f.built && !f.should_restock && !self.dismantling_fixture(f)
            && !self.fixture_relocating(f.id) && self.matches_stall(f, key, def)
    }

    //普通摊位允许同级、较高等级互换，专属摊位按完整定义匹配。
    fn matches_stall(&self, f: &PlacedFurniture, key: &str, def: &Merchant) -> bool {
        if def.stall.is_some() && def.stall == self.resources.find(&f.uri) { return true; }
        if let Some((_, sh_assets::encounters::devices::Device::Market { shops, .. })) =
            self.resources.encounters.alterations.device(&f.uri) {
            return shops.iter().any(|id| id == key);
        }
        let Some(market) = &self.resources.encounters.market else { return false };
        let Some(tier) = market.stalls.get(&f.uri) else { return false };
        def.stall.is_none_or(|id| market.stalls.get(&self.resources.get(id).uri).is_some_and(|min| tier >= min))
    }

    //客户端显示与权威端购买、出售都要检查实际的摊位状态。
    pub(super) fn valid_merchant(&self, t: &TraderVisit) -> bool {
        let Some(id) = &t.merchant else { return true };
        let Some(def) = self.resources.encounters.merchants.get(id) else { return false };
        self.city_tier(t.owner) >= def.min_tier && match t.stall {
            Some(id) => self.furniture.iter().any(|f| f.id == id && self.usable_stall(f, t.owner, t.merchant.as_deref().unwrap(), def)),
            None => def.stall.is_none(),
        }
    }

    //0 表示无需摊位。自动选择优先返回本城编号最小的合格空摊位。
    pub fn plan_merchant(&self, owner: u8, key: &str, target: u32) -> Option<u32> {
        let def = self.resources.encounters.merchants.get(key)?;
        if self.weather == WeatherKind::Titanstorm
            || !self.players.iter().any(|p| p.player_id == owner && p.is_camp_placed)
            || self.city_tier(owner) < def.min_tier
            || self.traders.iter().any(|t| t.owner == owner && t.merchant.as_deref() == Some(key)) { return None; }
        if def.stall.is_none() && target == 0 { return Some(0); }
        self.furniture.iter().filter(|f| (target == 0 || target == f.id)
            && self.usable_stall(f, owner, key, def) && f.stall_cooldown_hours <= 0.0
            && !self.traders.iter().any(|t| t.stall == Some(f.id))).map(|f| f.id).min()
    }

    //商人复用原有货单展开、品质加成、交易窗口、暂存区和离场交货。
    pub fn invite_merchant(&mut self, owner: u8, key: &str, target: u32) -> Option<u32> {
        self.host_merchant(owner, key, target, None)
    }

    //日间排班不消耗玩家主动呼叫的摊位冷却。
    pub(super) fn host_merchant(&mut self, owner: u8, key: &str, target: u32, close_in: Option<f32>) -> Option<u32> {
        let id = self.plan_merchant(owner, key, target)?;
        let stall = (id != 0).then_some(id);
        let resources = self.resources.clone();
        let def = &resources.encounters.merchants[key];
        let mut entries: Vec<_> = def.offers.iter().map(|&(item, [min, max], percent)| ShopOfferRule {
            items: vec![item], min_qty: min.into(), max_qty: max.into(),
            price_multiplier: f32::from(percent) / 100.0, fine_percent: None,
        }).collect();
        let market_goods = resources.encounters.market.as_ref().is_some_and(|m| m.handles(key));
        for group in &def.exclusive_offers {
            let mut items = group.items.clone();
            let limit = usize::from(group.max_unique.get());
            if !market_goods && limit < items.len() {
                //只打乱待售部分，每种货最多抽到一次。
                for i in 0..limit {
                    let pick = i + self.next_rand_u32() as usize % (items.len() - i);
                    items.swap(i, pick);
                }
                items.truncate(limit);
            }
            let [min, max] = group.count;
            entries.push(ShopOfferRule {
                items, min_qty: min.into(), max_qty: max.into(),
                price_multiplier: f32::from(group.price_percent.get()) / 100.0,
                fine_percent: group.fine_percent,
            });
        }
        let shop = ShopEncounterDef {
            campaign: String::new(), key: key.into(), title: resolve_text(&def.title), name: resolve_text(&def.name),
            shopkeeper_level: 0, shopkeeper_gold: def.gold, entries,
        };
        let visit = self.open_shop_at(owner, &shop, Some(key.into()), stall)?;
        self.stock_previous_town(owner, key, visit);
        self.select_wanted(visit, def);
        if let Some(stall) = stall { self.prepare_stall(visit, key, stall); }
        self.arrive_shopkeeper(owner, visit, def, stall);
        if let Some(hours) = close_in {
            let announce = match self.town(owner).preferences.merchant_notifications {
                super::MarketNotice::All => true,
                super::MarketNotice::Exclusive => resources.encounters.market.as_ref()
                    .and_then(|m| m.merchants.get(key)).is_some_and(|m| m.category.is_none()),
                super::MarketNotice::None => false,
            };
            let trader = self.traders.iter_mut().find(|t| t.id == visit).unwrap();
            trader.market = true;
            trader.remaining_hours = hours;
            if let Some(b) = self.bulletins.iter_mut().find(|b| b.kind == crate::BulletinKind::Shop && b.ref_id == Some(visit)) {
                if !announce { b.shown_to.insert(owner); }
                b.message = lang::trf("sim.shop.fair_s_here_plantation_approximation", &[format_args!("{}", trader.items.len()), format_args!("{hours:.1}")]);
            }
            if !self.town(owner).caravans.market.announced {
                self.town_mut(owner).caravans.market.announced = true;
                let notice = self.push_bulletin(crate::BulletinKind::Info, "i18n(sim.shop.first_merchant_fair_here)".into(),
                    "i18n(sim.shop.more_booths_built_accommodate_many)".into(), None, Vec::new());
                if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == notice) { b.recipient = Some(owner); }
            }
        } else if let Some(id) = stall {
            let f = self.furniture.iter_mut().find(|f| f.id == id).unwrap();
            if self.resources.encounters.alterations.device(&f.uri).is_none() {
                f.stall_cooldown_hours = self.resources.shop_rules().call_cooldown_hours;
            }
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        Some(visit)
    }
}
