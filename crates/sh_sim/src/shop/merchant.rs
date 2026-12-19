use sh_assets::{encounters::Merchant, i18n::resolve_text, vanilla::monsters_gm::{ShopEncounterDef, ShopOfferRule}};
use crate::{GameWorld, PlacedFurniture, ecology::{TraderVisit, WeatherKind}};

impl GameWorld {
    //已签约的商人保留摊位直至离开，冷却只限制下次呼叫。
    fn usable_stall(&self, f: &PlacedFurniture, owner: u8, def: &Merchant) -> bool {
        f.owner == owner && f.built && !f.should_restock && !self.dismantling_fixture(f)
            && !self.fixture_relocating(f.id) && def.stall == self.resources.find(&f.uri)
    }

    //客户端显示与权威端购买、出售都要检查实际的摊位状态。
    pub(super) fn valid_merchant(&self, t: &TraderVisit) -> bool {
        let Some(id) = &t.merchant else { return true };
        let Some(def) = self.resources.encounters.merchants.get(id) else { return false };
        self.city_tier(t.owner) >= def.min_tier && match t.stall {
            Some(id) => self.furniture.iter().any(|f| f.id == id && self.usable_stall(f, t.owner, def)),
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
        if def.stall.is_none() { return (target == 0).then_some(0); }
        self.furniture.iter().filter(|f| (target == 0 || target == f.id)
            && self.usable_stall(f, owner, def) && f.stall_cooldown_hours <= 0.0
            && !self.traders.iter().any(|t| t.stall == Some(f.id))).map(|f| f.id).min()
    }

    //商人复用原有货单展开、品质加成、交易窗口、暂存区和离场交货。
    pub fn invite_merchant(&mut self, owner: u8, key: &str, target: u32) -> Option<u32> {
        let id = self.plan_merchant(owner, key, target)?;
        let stall = (id != 0).then_some(id);
        let def = &self.resources.encounters.merchants[key];
        let shop = ShopEncounterDef {
            campaign: String::new(), key: key.into(), title: resolve_text(&def.title), name: resolve_text(&def.name),
            shopkeeper_level: 0, shopkeeper_gold: def.gold,
            entries: def.offers.iter().map(|&(item, count, percent)| ShopOfferRule {
                items: vec![item], min_qty: count.into(), max_qty: count.into(),
                price_multiplier: f32::from(percent) / 100.0,
            }).collect(),
        };
        let visit = self.open_shop_at(owner, &shop, Some(key.into()), stall)?;
        if let Some(id) = stall {
            let f = self.furniture.iter_mut().find(|f| f.id == id).unwrap();
            f.stall_cooldown_hours = self.resources.shop_rules().call_cooldown_hours;
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        Some(visit)
    }
}
