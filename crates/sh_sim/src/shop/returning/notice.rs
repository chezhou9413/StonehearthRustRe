use sh_assets::i18n::{self as lang, ExpectText as _};
use super::{Phase, ReturnTrade};
use crate::{BulletinKind, GameWorld, KingdomKind};

impl ReturnTrade {
    //按当前阶段从商队事件中解析标题和正文，保留正文中的强调标记。
    fn text(&self, world: &GameWorld, owner: u8) -> (String, String) {
        let data = world.resources.vanilla.as_ref().expect_text("sim.shop.s_lack_battle_data_business");
        let schedule = data.caravans.schedule(world.player_kingdom(owner) == KingdomKind::RayyasChildren);
        let entry = data.monsters_gm.campaigns[schedule.campaign_index]
            .encounter_by_edge(&self.key).expect_text("sim.shop.s_lack_definition_what_happens");
        let definition = &entry["script_info"]["data"];
        let (title, body) = match self.phase {
            Phase::Offer => ("title", "trade_details"),
            Phase::Waiting => ("waiting_title", "waiting_text"),
            Phase::Ready => ("return_title", "return_greetings_positive"),
            Phase::Short => ("return_title", "return_greetings_negative"),
        };
        let line = |key: &str| definition[key].as_str().expect_text("sim.shop.businessman_s_bulletin_lacks_text");
        if let Some((key, points)) = &self.campaign {
            let campaign = &world.resources.encounters.trade_campaigns[key];
            let reputation = world.trade_reputation(owner, key).unwrap();
            (format!("{} · {}", campaign.title, line(title)), lang::message("sim.shop.business_reputation_after_deal",
                &[format_args!("{}", line(body)), format_args!("{reputation}"), format_args!("{points}")]))
        } else { (line(title).to_owned(), line(body).to_owned()) }
    }

    //待回访的通知只有关闭入口，报价和交货分别需要一次确认。
    pub(super) fn post(&mut self, world: &mut GameWorld, owner: u8) {
        let (title, body) = self.text(world, owner);
        let choices = match self.phase {
            Phase::Offer | Phase::Ready => vec!["i18n(stonehearth.ui.game.common.accept)".into(),
                "i18n(stonehearth.ui.game.common.decline)".into()],
            Phase::Waiting => Vec::new(),
            Phase::Short => vec!["i18n(stonehearth.ui.game.common.ok)".into()],
        };
        let previous = self.bulletin;
        self.bulletin = world.push_bulletin_for(owner, BulletinKind::TradeOffer, title, body, None, choices);
        world.bulletins[0].continued_from = (previous != 0).then_some(previous);
        if self.phase != Phase::Waiting {
            let kingdom = world.player_kingdom(owner) as u8;
            let resources = world.resources.clone();
            let catalog = &resources.encounters;
            let routes = self.campaign.as_ref().map_or(&catalog.return_routes,
                |(key, _)| &catalog.trade_campaigns[key].routes);
            if let Some(route) = routes.get(&kingdom)
                && let Some(model) = &route.model && route.trades.iter().any(|t| t.template == self.key) {
                world.arrive_return_trader(owner, self.bulletin, model);
            }
        }
    }
}

impl GameWorld {
    //商人到场后会先扣下整批，确认交易前仍将这批货计入已备数量。
    pub fn return_trade_stock(&self, owner: u8, id: u32) -> Option<(&str, u32, u32)> {
        let order = self.town(owner).caravans.offers.iter().find(|offer| offer.bulletin == id)?;
        let available = self.owned_count(owner, order.want) + order.held.len() as u32;
        Some((&self.resources.get(order.want).display_name, available, order.count))
    }

    //回访时间和货物从本城同步的订单读取，不在房主端每小时重写整封通知。
    pub(crate) fn return_trade_text(&self, owner: u8, id: u32, mut text: String) -> String {
        let Some(trade) = self.town(owner).caravans.offers.iter().find(|t| t.bulletin == id) else {
            //交易刚结束时，城镇更新可能比撤信先到达客户端。
            return lang::tr("sim.shop.trade_closed").into();
        };
        let hours = trade.hours.ceil() as u32;
        let (left, unit) = if hours >= 48 { (hours / 24, "days") } else { (hours, "hours") };
        let period = lang::t(&format!("stonehearth.data.gm.campaigns.trader.returning_trader_encounter.{unit}"));
        for (key, value) in [
            ("hour_counter", left.to_string()), ("period", period),
            ("want_number", trade.count.to_string()), ("want_item", self.resources.get(trade.want).display_name.clone()),
            ("num_days", trade.days.to_string()), ("reward_number", trade.amount.to_string()),
            ("reward_item", self.resources.get(trade.reward).display_name.clone()),
        ] {
            text = text.replace(&format!("[str(i18n_data.{key})]"), &value);
        }
        text
    }
}
