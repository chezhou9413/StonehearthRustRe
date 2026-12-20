use sh_assets::i18n::ExpectText as _;
mod archive;

use std::{collections::BTreeMap, sync::Arc};
use serde::{Deserialize, Serialize};
use crate::{GameWorld, ResourceId, ecology::ShopItemOffer, storage::ItemQuality};

//档案只带商贸使用的展示名、职业与作品，物品跨世界使用完整标识。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeTown {
    pub name: String,
    pub artisans: Vec<TradeArtisan>,
}

//每种作品保留最高品质，作品按首次完成顺序排列。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeArtisan {
    pub name: String,
    pub job: String,
    pub level: u8,
    pub best: Vec<(String, ItemQuality)>,
}

//过往城镇只保留在房主内存，存档和联机只记录本局的工匠作品。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct TownHistory {
    game_id: u64,
    day: u32,
    crafts: BTreeMap<u32, Vec<(ResourceId, ItemQuality)>>,
    #[serde(skip)]
    previous: Option<Arc<[TradeTown]>>,
}

impl TownHistory {
    //关闭后不再使用外部档案，保留本局标识以防再次开启时读到自己。
    pub(super) fn forget(&mut self) {
        self.crafts.clear();
        self.previous = None;
    }
}

impl GameWorld {
    //同类作品只提升品质，超出限额时优先淘汰最早的低品质作品。
    pub(crate) fn remember_craft(&mut self, worker: usize, item: ResourceId, quality: ItemQuality) {
        let Some(rules) = self.resources.encounters.market.as_ref().and_then(|m| m.history.as_ref()) else { return };
        let c = &self.citizens[worker];
        if !self.market_preferences(0).history || !self.market_preferences(c.owner).history
            || (quality as u8) < rules.min_quality { return; }
        let limit = usize::from(rules.best_crafts);
        let (owner, id) = (c.owner, c.id);
        let best = self.town_mut(owner).caravans.history.crafts.entry(id).or_default();
        if let Some((_, q)) = best.iter_mut().find(|(kind, _)| *kind == item) {
            *q = (*q).max(quality);
            return;
        }
        best.push((item, quality));
        if best.len() > limit {
            let (index, _) = best.iter().enumerate().min_by_key(|(_, (_, q))| *q).unwrap();
            best.remove(index);
        }
    }

    //按玩家授权和城镇等级导出本城简介。未导出居民属性、存档路径或联机身份。
    pub fn trade_town(&self, owner: u8) -> Option<TradeTown> {
        let rules = self.resources.encounters.market.as_ref()?.history.as_ref()?;
        let player = self.players.iter().find(|p| p.player_id == owner && p.is_camp_placed)?;
        if !self.market_preferences(0).history || !self.market_preferences(owner).history
            || self.city_tier(owner) < rules.town_tier { return None; }
        let records = &self.town(owner).caravans.history.crafts;
        let artisans = self.citizens.iter().filter(|c| c.owner == owner && c.job_level >= rules.crafter_level
            && c.golem.is_none() && c.job.is_crafter(&self.resources)).map(|c| TradeArtisan {
                name: c.name.clone(), level: c.job_level, job: c.job.alias(&self.resources).into(),
                best: records.get(&c.id).into_iter().flatten()
                    .map(|&(kind, q)| (self.resources.get(kind).uri.clone(), q)).collect(),
            }).collect();
        Some(TradeTown { name: player.town_name.clone(), artisans })
    }

    //由权威端在启用档案时安装一次。过滤当前资源目录中不存在或无权出售的作品。
    pub fn load_trade_towns(&mut self, mut towns: Vec<TradeTown>) {
        let Some(rules) = self.resources.encounters.market.as_ref().and_then(|m| m.history.as_ref()) else { return };
        if !self.market_preferences(0).history { return; }
        for town in &mut towns {
            town.artisans.retain(|a| a.level >= rules.crafter_level);
            for artisan in &mut town.artisans {
                artisan.best.retain(|(uri, q)| (*q as u8) >= rules.min_quality && self.resources.find(uri).is_some_and(|id| {
                    let meta = &self.resources.get(id).meta;
                    meta.shop_buyable && meta.net_worth_gold > 0
                }));
            }
        }
        self.town_mut(0).caravans.history.previous = Some(towns.into());
    }

    //优先挑选有代表作的同业工匠，并加入一件最高品质作品及其余练习品。
    pub(super) fn stock_previous_town(&mut self, owner: u8, key: &str, visit: u32) {
        if !self.market_preferences(0).history || !self.market_preferences(owner).history { return; }
        let resources = self.resources.clone();
        let Some(market) = &resources.encounters.market else { return };
        let Some(rules) = &market.history else { return };
        let Some(towns) = self.town(0).caravans.history.previous.clone() else { return };
        if towns.is_empty() { return; }
        let Some(job) = market.merchants.get(key).and_then(|m| m.history_job.as_ref()) else { return };
        let mut candidates: Vec<_> = towns.iter().flat_map(|town| town.artisans.iter()
            .filter(|a| &a.job == job).map(move |a| (town, a))).collect();
        if candidates.is_empty() { return; }
        if candidates.iter().any(|(_, a)| !a.best.is_empty()) { candidates.retain(|(_, a)| !a.best.is_empty()); }
        let (town, artisan) = candidates[self.next_rand_u32() as usize % candidates.len()];
        let item = (!artisan.best.is_empty()).then(|| &artisan.best[self.next_rand_u32() as usize % artisan.best.len()]);
        let shop = self.traders.iter_mut().find(|t| t.id == visit).unwrap();
        shop.origin = Some(town.name.clone());
        shop.artisan = Some(artisan.name.clone());
        let Some((uri, quality)) = item else { return };
        let def = resources.get(resources.find(uri).expect_text("sim.shop.commercial_files_have_physically_checked"));
        shop.items.retain(|it| it.key != def.key);
        for level in 1..=*quality as u8 {
            let count = if level == *quality as u8 { 1 } else { rules.lower_grades[usize::from(level - 1)] };
            if count == 0 { continue; }
            shop.items.push(ShopItemOffer {
                key: def.key.clone(), name: def.display_name.clone(), icon_path: def.icon_path.clone().unwrap_or_default(),
                base_value: def.meta.net_worth_gold, price_multiplier: f32::from(rules.price_percent.get()) / 100.0,
                stock: u32::from(count), is_talisman_job: None, quality: ItemQuality::from_u8(level),
            });
        }
    }

    //普通商队也有机会携带旧城工匠署名的精良商品。
    pub(super) fn trade_origin(&mut self, ti: usize) -> Option<String> {
        let trader = &self.traders[ti];
        if let Some(origin) = &trader.origin { return Some(origin.clone()); }
        if !self.market_preferences(trader.owner).history { return None; }
        let p = self.resources.encounters.market.as_ref()?.history.as_ref()?.origin_percent;
        let names = self.town(0).caravans.history.previous.clone()?;
        if names.is_empty() || self.next_rand_u32() % 100 >= u32::from(p) { return None; }
        Some(names[self.next_rand_u32() as usize % names.len()].name.clone())
    }
}
