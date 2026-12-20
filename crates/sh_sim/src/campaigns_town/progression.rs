use sh_assets::i18n as lang;
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::quests::QuestObjective;
use crate::{BulletinKind, GameWorld, TownBannerBuff};
use serde::{Deserialize, Serialize};
use sh_assets::i18n::{resolve_text, t};

//一个城镇同一时间只有一个定时入口，已经寄出的回信与之独立。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum TownStep {
    Founding,
    HearthLetter,
    HearthCheck,
    ShrineLetter,
    ShrineExplanation,
    NewChoice,
    Patron,
    Epilogue,
}

impl GameWorld {
    //读取房主已经排定的阶段与剩余游戏时间，查看概览不会重新抽取复查时间。
    pub fn next_town_step(&self, owner: u8) -> Option<(TownStep, f32)> {
        let (step, due) = self.town(owner).town_step?;
        Some((step, (due - self.sim_time).max(0.0) / SIM_SECONDS_PER_HOUR))
    }

    //从落营开始计时。直接指定旗帜的场景已完成命名。
    pub(crate) fn start_town_story(&mut self, owner: u8) {
        self.town_mut(owner).story.settled_day = self.calendar.elapsed_days;
        self.town_mut(owner).story.gm.settled_minute = (self.calendar.hour * 60.0) as u16;
        self.town_mut(owner).serial = 50 + (self.next_rand_u32() % 101) as u8;
        if self.town(owner).banner_buff != TownBannerBuff::None {
            self.grant_town_progression_thought(owner, 1);
            if self.town_campaign(owner).is_none() { self.wait_for_town(owner, TownStep::HearthLetter, 120.0); }
            return;
        }
        self.town_mut(owner).town_progression.tier = 0;
        if owner == 0 { self.town_progression.tier = 0; }
        self.players.iter_mut().find(|p| p.player_id == owner).unwrap().town_tier = 0;
        if self.town_campaign(owner).is_some() { return; }
        let delay = 2.5 + self.next_rand_f32() / 12.0;
        self.wait_for_town(owner, TownStep::Founding, delay);
    }

    //计时器随模拟暂停、变速和存档。
    fn wait_for_town(&mut self, owner: u8, stage: TownStep, hours: f32) {
        let due = self.sim_time + hours * SIM_SECONDS_PER_HOUR;
        self.town_mut(owner).town_step = Some((stage, due));
    }

    //炉火预告读完后按本王国战役规定的间隔复查。
    fn wait_hearth_check(&mut self, owner: u8) {
        let rule = self.town_trials(owner).invitation;
        let delay = rule.hours + self.next_rand_f32() * rule.spread;
        self.wait_for_town(owner, TownStep::HearthCheck, delay);
    }

    //沿三个王国现行战役的延迟与对话节点推进，阶段不符时跳过过期入口。
    pub(crate) fn step_town_story(&mut self) {
        for i in 0..self.players.len() {
            if !self.players[i].is_camp_placed || !self.players[i].online { continue; }
            let owner = self.players[i].player_id;
            let Some((stage, due)) = self.town(owner).town_step else { continue };
            if self.sim_time < due { continue; }
            self.town_mut(owner).town_step = None;
            let tier = self.city_tier(owner);
            match stage {
                TownStep::Founding if tier == 0 => self.begin_town_letter(owner, "town_founding_explanation"),
                TownStep::HearthLetter if tier == 1 => self.begin_town_letter(owner, "hearth_foreshadow_dialog"),
                TownStep::HearthCheck if tier == 1 => {
                    let rule = self.town_trials(owner).invitation;
                    if self.calendar.elapsed_days.saturating_sub(self.town(owner).story.settled_day) >= rule.days && self.players[i].net_worth >= rule.worth {
                        self.begin_town_letter(owner, "hearth_choice_explanation");
                    } else {
                        self.wait_hearth_check(owner);
                    }
                }
                TownStep::ShrineLetter if tier == 2 => self.begin_town_letter(owner, "shrine_foreshadow_dialog"),
                TownStep::ShrineExplanation if tier == 2 => self.begin_town_letter(owner, "shrine_choice_explanation"),
                TownStep::NewChoice if matches!(tier, 1 | 2) => self.post_town_choice(owner, None),
                TownStep::Patron if tier >= 3 => {
                    if let Some(scene) = self.town(owner).town_progression.tier3_shrine
                        .and_then(|path| ["deity_dialog_1", "guild_dialog_1", "valor_dialog_1"].get(path as usize).copied())
                    {
                        self.begin_town_letter(owner, scene);
                        self.wait_for_town(owner, TownStep::Epilogue, 2.0);
                    }
                }
                TownStep::Epilogue if tier >= 3 => self.begin_town_letter(owner, "post_shrine_dialog"),
                _ => {}
            }
        }
    }

    //完成说明后才解锁纪念碑配方。确认最后一封贺信后才开始五天的远征倒计时。
    pub(super) fn advance_town_story(&mut self, owner: u8, edge: &str, previous: u32) {
        let tier = self.city_tier(owner);
        match edge {
            "town_founding" if tier == 0 => self.post_town_choice(owner, Some(previous)),
            "hearth_choice_generator" if tier == 1 => self.post_town_choice(owner, Some(previous)),
            "shrine_choice_generator" if tier == 2 => self.post_town_choice(owner, Some(previous)),
            "town_founding" | "hearth_choice_generator" | "shrine_choice_generator" => {}
            "hearth_foreshadow_gift" => self.give_hearth_gift(owner),
            "delay_before_hearth_choice" if tier == 1 => self.wait_hearth_check(owner),
            "delay_before_shrine_choice" if tier == 2 => self.wait_for_town(owner, TownStep::ShrineExplanation, 48.0),
            "delay_before_hearth_choice" | "delay_before_shrine_choice" => {}
            "unlock_shrine_recipes" => {
                let ids = self.town_trials(owner).monument_recipes.clone();
                if self.unlock_recipes_for(owner, ids)
                    && let Some(title) = self.town_encounter(owner, edge)
                    .and_then(|data| data["unlock_recipe_info"]["bulletin_title"].as_str())
                    .map(resolve_text)
                {
                    self.push_bulletin(BulletinKind::Info, title.clone(), title, None, Vec::new());
                    self.bulletins[0].recipient = Some(owner);
                }
            }
            "reembark_delay" => {
                let due = (self.calendar.total_day() + 5) as f32 * 24.0 + self.calendar.hour;
                self.town_mut(owner).town_progression.reembark_hour = Some(due);
                if owner == 0 { self.town_progression.reembark_hour = Some(due); }
            }
            "reembark_generator" => {
                self.reply_reembark(owner);
                if let Some(b) = self.bulletins.first_mut()
                    .filter(|b| b.kind == BulletinKind::Reembark && b.recipient == Some(owner))
                {
                    b.continued_from = Some(previous);
                }
            }
            _ => log::error!("{}", lang::trf("sim.campaigns_town.town_unrecognized_battle_exits", &[format_args!("{owner}"), format_args!("{edge}")])),
        }
    }

    //放弃试炼后由本阶段的生成器再次寄出宣言。
    pub(crate) fn repeat_town_choice(&mut self, owner: u8) {
        if matches!(self.city_tier(owner), 1 | 2) {
            self.wait_for_town(owner, TownStep::NewChoice, 10.0 / 60.0);
        }
    }

    //炉火后七天预告纪念碑。三级守护者按路线分别在四十分钟或一小时后来信。
    pub(crate) fn after_town_trial(&mut self, owner: u8, tier: u8, path: u8) {
        if tier == 2 {
            self.wait_for_town(owner, TownStep::ShrineLetter, 168.0);
        } else {
            self.wait_for_town(owner, TownStep::Patron, if path == 0 { 40.0 / 60.0 } else { 1.0 });
        }
    }

    //城镇列表与服务器都以正式宣言为选择入口，已有待选或试炼时不重复投递。
    pub(crate) fn post_town_choice(&mut self, owner: u8, previous: Option<u32>) {
        let has_trial = self.campaigns.active_quests.iter().any(|q| {
            q.owner == owner && matches!(q.objective, QuestObjective::TownUpgradeTrial { .. })
        });
        if self.city_tier(owner) >= 3 || self.town_choice_pending(owner) || has_trial {
            return;
        }
        let title = t("stonehearth.ui.game.bulletin.town_upgrade_choice.title");
        self.push_bulletin(BulletinKind::CityTier, title, String::new(), None, Vec::new());
        self.bulletins[0].recipient = Some(owner);
        self.bulletins[0].continued_from = previous;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //直接发命令也必须先收到本城的选择公告，防止跳过前置剧情或重复选旗。
    pub fn town_choice_pending(&self, owner: u8) -> bool {
        self.bulletins.iter().any(|b| {
            b.kind == BulletinKind::CityTier
                && b.quest_id.is_none()
                && b.recipient == Some(owner)
                && b.visible_for(owner)
        })
    }

    //三国的旗帜分别按活力、力量、巧思排序。确认时同步更新存档城名和联机名册。
    pub(crate) fn found_town(&mut self, owner: u8, name: &str, path: u8) {
        let name = name.trim();
        if self.city_tier(owner) != 0
            || self.town(owner).banner_buff != TownBannerBuff::None
            || !self.town_choice_pending(owner)
            || name.is_empty()
            || name.chars().count() > 28
            || name.chars().any(char::is_control)
        {
            return;
        }
        if !self.town_trials(owner).choices[0].iter().any(|card| card.path == path) { return; }
        let banner = match path {
            0 => TownBannerBuff::Vitality,
            1 => TownBannerBuff::Strength,
            2 => TownBannerBuff::Cunning,
            _ => return,
        };
        let Some(player) = self.players.iter_mut().find(|p| p.player_id == owner && p.is_camp_placed) else {
            return;
        };
        player.town_name = name.to_owned();
        player.town_tier = 1;
        let pos = glam::Vec3::from_array(player.camp_center);
        self.town_mut(owner).banner_buff = banner;
        self.town_mut(owner).town_progression.tier = 1;
        if owner == 0 {
            self.town_name = name.to_owned();
            self.town_progression.tier = 1;
        }
        self.bulletins.retain(|b| b.kind != BulletinKind::CityTier || b.recipient != Some(owner));
        self.schedule_ceremony(owner, 1, path, pos);
        self.grant_town_progression_thought(owner, 1);
        if self.town_campaign(owner).is_none() {
            self.wait_for_town(owner, TownStep::HearthLetter, 120.0);
            self.begin_town_letter(owner, "town_founding_food_donation");
        }
        self.refresh_player_summaries();
    }
}
