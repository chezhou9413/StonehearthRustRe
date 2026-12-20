use sh_assets::i18n as lang;
use super::{Phase, ReturnTrade};
use crate::{GameWorld, ResourceId};
use serde_json::Value;
use sh_assets::encounters::ReturnOffer;
use sh_assets::vanilla::constants::parse_duration_hours;


impl GameWorld {
    //普通回访要求城中已有未满上限的目标货物。种子商按王国和农夫等级判断。
    pub(in crate::shop) fn can_offer_return_trade(&self, owner: u8, node: &Value, offer: Option<&ReturnOffer>) -> bool {
        let conditions = &node["can_start"]["test_1"];
        if let Some(kingdom) = conditions["kingdom_check"]["value"].as_str() {
            let Some(data) = self.resources.vanilla.as_ref() else { return false };
            if data.ecology.kingdoms[self.player_kingdom(owner) as usize].kingdom_uri != kingdom { return false; }
        }
        if let Some(minimum) = conditions["net_worth_check"]["value"].as_u64()
            && u64::from(self.town(owner).scores.net_worth()) < minimum { return false; }
        let check = &conditions["script_check"];
        if check["item"] == "highest_job_level" {
            return check["value"].as_u64().is_some_and(|level| u64::from(self.max_farmer_level(owner)) >= level);
        }
        if let Some(offer) = offer {
            if let Some((kind, limit)) = offer.stock_limit {
                return self.owned_count(owner, kind) < u32::from(limit);
            }
            return offer.wants.iter().any(|&(id, _, max)| (1..max).contains(&self.owned_count(owner, id)));
        }
        node["script_info"]["data"]["wants"].as_object().is_some_and(|items| {
            items.iter().any(|(uri, range)| {
                let Some(kind) = self.resources.find(uri) else { return false };
                let have = self.owned_count(owner, kind);
                have > 0 && range["max"].as_u64().is_some_and(|max| u64::from(have) < max)
            })
        })
    }

    //从随机起点轮询，优先找有库存但尚需制作的货品，其次选第一种缺货品。
    fn trade_request(&mut self, owner: u8, data: &Value, offer: Option<&ReturnOffer>) -> Option<(ResourceId, u32)> {
        let mut goods: Vec<_> = if let Some(o) = offer { o.wants.clone() } else {
            data["wants"].as_object()?.iter().filter_map(|(uri, range)| {
                let id = self.resources.find(uri)?;
                let min = range["min"].as_u64()? as u32;
                let max = range["max"].as_u64()? as u32;
                (min > 0 && min <= max).then_some((id, min, max))
            }).collect()
        };
        if goods.is_empty() { return None; }
        let start = self.next_rand_u32() as usize % goods.len();
        goods.rotate_left(start);
        let mut missing = None;
        for &(id, min, max) in &goods {
            let have = self.owned_count(owner, id);
            if have == 0 {
                missing.get_or_insert((id, min));
            } else if have < max {
                let count = min + self.next_rand_u32() % (max - min).max(1);
                return Some((id, (have + 1).max(count)));
            }
        }
        missing.or(Some((goods[0].0, goods[0].2)))
    }

    //按本次遭遇的报酬表抽取不同品种。在报价价值已高于需求时把数量加到上限。
    fn trade_reward(&mut self, data: &Value, want: ResourceId, count: u32, offer: Option<&ReturnOffer>) -> Option<(ResourceId, u32)> {
        let options: Vec<_> = if let Some(o) = offer {
            o.rewards.iter().copied().filter(|&(id, _, _)| id != want).collect()
        } else {
            data["rewards"].as_object()?.iter().filter_map(|(uri, range)| {
                let reward = self.resources.find(uri)?;
                if reward == want { return None; }
                let min = range["min"].as_u64()? as u32;
                let max = range["max"].as_u64()? as u32;
                (min > 0 && min <= max && range["type"] == "object").then_some((reward, min, max))
            }).collect()
        };
        if options.is_empty() { return None; }
        let (reward, min, max) = options[self.next_rand_u32() as usize % options.len()];
        let mut amount = min + self.next_rand_u32() % (max - min + 1);
        let value = &self.resources.get(want).meta;
        let unit = if value.has_gold_value { value.net_worth_gold } else { 1 };
        let price = self.resources.get(reward).meta.net_worth_gold;
        if u64::from(unit) * u64::from(count) < u64::from(price) * u64::from(amount) { amount = max; }
        Some((reward, amount))
    }

    //报价、回访天数和答复时限在公告发出前固定，读档或重新打开不会重抽。
    pub(in crate::shop) fn offer_return_trade(&mut self, owner: u8, key: &str, node: &Value,
        offer: Option<&ReturnOffer>, campaign: Option<&str>) -> Option<u32> {
        let data = &node["script_info"]["data"];
        let Some((want, count)) = self.trade_request(owner, data, offer) else {
            log::warn!("{}", lang::trf("sim.shop.go_back_businessmen_identifiable_items", &[format_args!("{key}")]));
            return None;
        };
        let ([min, max], timeout) = if let Some(o) = offer {
            (o.return_days.map(u32::from), f32::from(o.deadline_hours))
        } else {
            let min = data["min_days_before_return"].as_u64().unwrap_or(1) as u32;
            let max = data["max_days_before_return"].as_u64()? as u32;
            ([min, max], parse_duration_hours(data["expiration_timeout"].as_str()?)?)
        };
        let days = min + self.next_rand_u32() % (max - min + 1);
        let Some((reward, amount)) = self.trade_reward(data, want, count, offer) else {
            log::warn!("{}", lang::trf("sim.shop.go_back_businessmen_available_items", &[format_args!("{key}")]));
            return None;
        };
        let mut trade = ReturnTrade {
            campaign: campaign.zip(offer).map(|(key, o)| (key.to_owned(), o.points)),
            key: key.into(), want, count, days, reward, amount, timeout,
            phase: Phase::Offer, hours: timeout, bulletin: 0, held: Vec::new(),
        };
        trade.post(self, owner);
        let id = trade.bulletin;
        self.town_mut(owner).caravans.offers.push(trade);
        Some(id)
    }
}
