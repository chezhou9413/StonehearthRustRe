use sh_assets::i18n::{self as lang, ExpectText as _};
use super::{Phase, ReturnTrade};
use crate::{BulletinKind, GameWorld, KingdomKind};
use sh_assets::i18n::{resolve_text, t};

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
        let hours = self.hours.ceil() as u32;
        let (left, unit) = if hours >= 48 { (hours / 24, "days") } else { (hours, "hours") };
        let period = t(&format!("stonehearth.data.gm.campaigns.trader.returning_trader_encounter.{unit}"));
        let town = &world.players.iter().find(|p| p.player_id == owner).unwrap().town_name;
        let reward = &world.resources.get(self.reward).display_name;
        let format_line = |key: &str| {
            let mut line = resolve_text(definition[key].as_str().expect_text("sim.shop.businessman_s_bulletin_lacks_text"));
            for (id, value) in [
                ("hour_counter", left.to_string()), ("period", period.clone()),
                ("want_number", self.count.to_string()), ("want_item", world.resources.get(self.want).display_name.clone()),
                ("num_days", self.days.to_string()), ("reward_number", self.amount.to_string()),
                ("reward_item", reward.clone()), ("town_name", town.clone()),
            ] {
                line = line.replace(&format!("[str(i18n_data.{id})]"), &value);
            }
            line
        };
        if let Some((key, points)) = &self.campaign {
            let campaign = &world.resources.encounters.trade_campaigns[key];
            let name = resolve_text(&campaign.title);
            let reputation = world.trade_reputation(owner, key).unwrap();
            (format!("{name} · {}", format_line(title)), lang::trf("sim.shop.business_reputation_after_deal", &[format_args!("{}", format_line(body)), format_args!("{reputation}"), format_args!("{points}")]))
        } else { (format_line(title), format_line(body)) }
    }

    //待回访的通知只有关闭入口，报价和交货分别需要一次确认。
    pub(super) fn post(&mut self, world: &mut GameWorld, owner: u8) {
        let (title, body) = self.text(world, owner);
        let choices = match self.phase {
            Phase::Offer | Phase::Ready => vec![t("stonehearth.ui.game.common.accept"), t("stonehearth.ui.game.common.decline")],
            Phase::Waiting => Vec::new(),
            Phase::Short => vec![t("stonehearth.ui.game.common.ok")],
        };
        self.bulletin = world.push_bulletin(BulletinKind::TradeOffer, title, body, None, choices);
        world.bulletins[0].recipient = Some(owner);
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

    //原地改动剩余时间，保留公告的已读状态。
    pub(super) fn update_notice(&self, world: &mut GameWorld, owner: u8) {
        let (title, body) = self.text(world, owner);
        if let Some(notice) = world.bulletins.iter_mut().find(|b| b.id == self.bulletin) {
            notice.title = title;
            notice.message = body;
        }
    }
}
