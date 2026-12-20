use sh_assets::i18n::{self as lang, ExpectText as _};
use super::returning::ReturnTrade;
use crate::{GameWorld, KingdomKind};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::shop::{CARAVAN_GIFT, CaravanRules};

//每个城镇的商队时钟和已经约定的回访独立存档。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Caravans {
    pub(super) closing: Vec<super::StallDisplay>,
    pub(super) history: super::history::TownHistory,
    pub(super) preferences: super::MarketPreferences,
    pub(super) market: super::market::MarketDay,
    stage: Stage,
    hours: f32,
    pub(super) offers: Vec<ReturnTrade>,
    route_hours: Option<f32>,
    pub(super) reputation: std::collections::BTreeMap<String, u16>,
    pub(super) campaign_due: std::collections::BTreeMap<String, u64>,
}

//瑞亚的前三次指定货单依次等待上一家离开，常规抽选则独立计时。
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
enum Stage {
    #[default]
    Start,
    Afternoon,
    Wealth,
    FirstTier,
    Gift,
    Iskender(u8),
    Visiting(u8, u32),
    Regular,
}

impl GameWorld {
    //每座城镇分别累积完成合作订单获得的声望。
    pub fn trade_reputation(&self, owner: u8, quest: &str) -> Option<u16> {
        self.resources.encounters.trade_campaigns.get(quest)?;
        Some(self.town(owner).caravans.reputation.get(quest).copied().unwrap_or(0))
    }

    //首次午后事件同时开始监听摊位呼叫，无需等到常规商队解锁。
    pub fn trader_calls_open(&self, owner: u8) -> bool {
        !matches!(self.town(owner).caravans.stage, Stage::Start | Stage::Afternoon)
    }

    //固定等待不消耗随机数，附加时长以游戏秒为单位抽取。
    fn caravan_delay(&mut self, [base, extra]: [f32; 2]) -> f32 {
        let seconds = (extra * 3600.0).round() as u32;
        if seconds == 0 { return base; }
        base + self.loot_count([1, seconds]) as f32 / 3600.0
    }

    //从营地建立后首次午后推进，和移民报告、人口上限分开。
    pub fn step_caravans(&mut self, hours: f32) {
        for pi in 0..self.players.len() {
            let player = &self.players[pi];
            if !player.is_camp_placed { continue; }
            let owner = player.player_id;
            if player.online && self.resources.encounters.market.is_some() {
                self.step_market(owner, hours);
            }
            if self.players[pi].online && !self.resources.encounters.return_routes.is_empty() {
                self.step_return_route(owner, hours);
            }
            self.step_return_trades(owner, hours);
            let clock = &mut self.town_mut(owner).caravans;
            clock.hours -= hours;
            if clock.hours > 0.0 { continue; }
            let stage = clock.stage;
            if let Stage::Visiting(_, id) = stage && self.traders.iter().any(|t| t.id == id) { continue; }
            let Some(data) = self.resources.vanilla.clone() else { continue };
            let rules = &data.caravans;
            let rayya = self.player_kingdom(owner) == KingdomKind::RayyasChildren;
            let schedule = rules.schedule(rayya);
            if matches!(stage, Stage::Afternoon) {
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
            }
            let (next, delay) = match stage {
                Stage::Start => {
                    let [hour, extra] = schedule.opening;
                    let until = (hour - self.calendar.hour_f32()).rem_euclid(24.0);
                    (Stage::Afternoon, self.caravan_delay([until, extra]))
                }
                Stage::Afternoon if rayya => (Stage::FirstTier, 0.0),
                Stage::Afternoon => (Stage::Wealth, self.caravan_delay(rules.worth_check)),
                Stage::Wealth if self.town(owner).scores.net_worth() <= rules.min_worth => {
                    (Stage::Wealth, self.caravan_delay(rules.worth_check))
                }
                Stage::FirstTier if self.city_tier(owner) < rules.min_tier => {
                    (Stage::FirstTier, self.caravan_delay(rules.tier_check))
                }
                Stage::FirstTier => (Stage::Gift, self.caravan_delay(rules.gift_wait)),
                Stage::Gift => {
                    self.begin_town_letter(owner, CARAVAN_GIFT);
                    self.next_caravan(rules, 0)
                }
                Stage::Iskender(number) => {
                    let stop = &rules.stops[usize::from(number - 1)];
                    let shop = &data.monsters_gm.shops[stop.shop];
                    let event = self.resources.encounters.market.as_ref().and_then(|m| m.event_stops.get(&shop.key)).cloned();
                    let visit = match event {
                        Some(id) => self.invite_merchant(owner, &id, 0),
                        None => self.open_shop(owner, shop),
                    };
                    if let Some(id) = visit {
                        (Stage::Visiting(number, id), 0.0)
                    } else {
                        log::warn!("{}", lang::trf("sim.shop.rhea_s_assigned_business_team", &[format_args!("{}", shop.key)]));
                        self.next_caravan(rules, number)
                    }
                }
                Stage::Visiting(number, _) => self.next_caravan(rules, number),
                Stage::Wealth | Stage::Regular => {
                    if self.resources.encounters.market.is_none() { self.spawn_trader_visit(owner, false); }
                    (Stage::Regular, self.caravan_delay(schedule.repeat))
                }
            };
            let clock = &mut self.town_mut(owner).caravans;
            clock.stage = next;
            clock.hours = delay;
        }
    }

    //独立回访路线沿用本城商队的开通条件、报价托管和拒绝退款流程。
    fn step_return_route(&mut self, owner: u8, hours: f32) {
        if !self.trader_calls_open(owner) { return; }
        if let Some(left) = &mut self.town_mut(owner).caravans.route_hours {
            *left -= hours;
            if *left > 0.0 { return; }
        }
        let kingdom = self.player_kingdom(owner);
        let resources = self.resources.clone();
        let Some(route) = resources.encounters.return_routes.get(&(kingdom as u8)) else { return };
        let [lo, hi] = route.interval_hours;
        let delay = self.caravan_delay([f32::from(lo), f32::from(hi - lo)]);
        if self.town_mut(owner).caravans.route_hours.replace(delay).is_none() || self.weather == crate::WeatherKind::Titanstorm {
            return;
        }
        let data = resources.vanilla.as_ref().expect_text("sim.shop.return_route_will_require_campaign");
        let schedule = data.caravans.schedule(kingdom == KingdomKind::RayyasChildren);
        let campaign = &data.monsters_gm.campaigns[schedule.campaign_index];
        let mut total = u32::from(route.skip_weight);
        let mut choices = Vec::new();
        for offer in &route.trades {
            let node = campaign.encounter_by_edge(&offer.template).expect_text("sim.shop.revisit_template_verified");
            if self.can_offer_return_trade(owner, node, Some(offer)) {
                total += u32::from(offer.weight);
                choices.push((total, offer, node));
            }
        }
        if choices.is_empty() { return; }
        let roll = self.next_rand_u32() % total;
        if roll < u32::from(route.skip_weight) { return; }
        if let Some((_, offer, node)) = choices.into_iter().find(|(end, _, _)| roll < *end) {
            self.offer_return_trade(owner, &offer.template, node, Some(offer), None);
        }
    }

    //赠礼发信后就开始等待第一家，最后一家离开后才切入普通商队。
    fn next_caravan(&mut self, rules: &CaravanRules, visited: u8) -> (Stage, f32) {
        match rules.stops.get(usize::from(visited)) {
            Some(stop) => (Stage::Iskender(visited + 1), self.caravan_delay(stop.wait)),
            None => (Stage::Regular, self.caravan_delay(rules.regular_wait)),
        }
    }
}
