use sh_assets::i18n::ExpectText as _;
use crate::{GameWorld, KingdomKind, WeatherKind};

impl GameWorld {
    //等待、回访和声望分别随城镇保存。每次只在确定下次来访时抽取等待时间。
    fn schedule_trade_campaign(&mut self, owner: u8, key: &str, [lo, hi]: [u16; 2]) {
        let hours = self.loot_count([lo.into(), hi.into()]);
        let now = u64::from(self.calendar.total_day()) * 24 + self.calendar.hour as u64;
        self.town_mut(owner).caravans.campaign_due.insert(key.into(), now + u64::from(hours));
    }

    //合作商队优先考虑已有少量库存的货物。尚未制作过的物品也可提前接单。
    pub(crate) fn step_trade_campaigns(&mut self, owner: u8) {
        if self.resources.encounters.trade_campaigns.is_empty() { return; }
        let resources = self.resources.clone();
        let kingdom = self.player_kingdom(owner);
        let now = u64::from(self.calendar.total_day()) * 24 + self.calendar.hour as u64;
        for (key, campaign) in &resources.encounters.trade_campaigns {
            let Some(route) = campaign.routes.get(&(kingdom as u8)) else { continue };
            if !self.delivery_completed(owner, key) { continue; }
            let reputation = self.trade_reputation(owner, key).unwrap();
            if reputation >= *campaign.milestones.last_key_value().unwrap().0 { continue; }
            let caravans = &self.town(owner).caravans;
            if caravans.offers.iter().any(|t| t.campaign.as_ref().is_some_and(|(id, _)| id == key)) { continue; }
            let Some(&due) = caravans.campaign_due.get(key) else {
                self.schedule_trade_campaign(owner, key, campaign.delay_hours);
                continue;
            };
            if now < due || self.weather == WeatherKind::Titanstorm { continue; }
            self.schedule_trade_campaign(owner, key, route.interval_hours);
            let weight = route.trades.iter().filter(|o| reputation >= o.min_reputation)
                .fold(u32::from(route.skip_weight), |sum, o| sum + u32::from(o.weight));
            let mut roll = self.next_rand_u32() % weight;
            for offer in route.trades.iter().filter(|o| reputation >= o.min_reputation) {
                let n = u32::from(offer.weight);
                if roll >= n { roll -= n; continue; }
                let data = resources.vanilla.as_ref().expect_text("sim.shop.merchants_need_definition_battle");
                let table = data.caravans.schedule(kingdom == KingdomKind::RayyasChildren);
                let node = data.monsters_gm.campaigns[table.campaign_index].encounter_by_edge(&offer.template).unwrap();
                self.offer_return_trade(owner, &offer.template, node, Some(offer), Some(key));
                break;
            }
        }
    }

    //货物正式交接后才增加声望，放弃和逾期仅进入下一轮等待。
    pub(super) fn close_trade_campaign_offer(&mut self, owner: u8, key: &str, points: u16) {
        let resources = self.resources.clone();
        let campaign = &resources.encounters.trade_campaigns[key];
        let route = &campaign.routes[&(self.player_kingdom(owner) as u8)];
        let [lo, hi] = campaign.cooldown_hours;
        let extra = self.loot_count([lo.into(), hi.into()]) as u16;
        self.schedule_trade_campaign(owner, key, route.interval_hours.map(|n| n.saturating_add(extra)));
        if points == 0 { return; }
        let reputation = self.town_mut(owner).caravans.reputation.entry(key.into()).or_default();
        let before = *reputation;
        let after = before.saturating_add(points);
        *reputation = after;
        for (&required, callback) in &campaign.milestones {
            if before < required && after >= required {
                self.mod_state.stories.push((owner, callback.clone()));
            }
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
