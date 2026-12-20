use sh_assets::i18n::{self as lang, ExpectText as _};
use super::{Chapter, GameModeKind, GameWorld, GoblinWarStage, Stage, Tier, TitanGaryStage, HOUR};
use crate::{ActiveQuest, HostileUnit, QuestObjective, QuestReward, SimEvent};
use sh_assets::vanilla::orc_war::Challenge;

impl GameWorld {
    //全程使用一条任务，进度直接读取归属城镇保存的阶段。
    pub(super) fn open_khan_quest(&mut self, owner: u8) {
        let (speaker, portrait) = self.faction_herald_identity(owner);
        self.add_active_quest(ActiveQuest {
            owner,
            id: 0, tag: "old_khan".into(), title: "i18n(sim.campaigns_orcs.old_khan_s_challenge)".into(),
            description: "i18n(sim.campaigns_orcs.set_up_war_take_up)".into(),
            speaker_name: speaker.into(), portrait_path: portrait.into(),
            focus_pos: None, objective: QuestObjective::KhanChallenge,
            reward: QuestReward { summary: "i18n(sim.campaigns_orcs.unlock_next_gong_recipe_eventually)".into(), ..Default::default() },
            can_abandon: false, bulletin_id: None,
        });
    }

    //完成战酋的最后对话后关闭任务，后续委托单独发信。
    pub(super) fn finish_khan_quest(&mut self, owner: u8) {
        if let Some(i) = self.campaigns.active_quests.iter().position(|q| q.owner == owner && matches!(q.objective, QuestObjective::KhanChallenge)) {
            let quest = self.campaigns.active_quests.remove(i);
            self.events.push(SimEvent::QuestCompleted { owner, quest_id: quest.id, pos: self.player_camp(owner), is_epic: true });
            self.prune_bulletins();
        }
    }

    //定位与小队命令都指向当前首领，其他同类敌人无法替代。
    pub fn khan_leader(&self, owner: u8) -> Option<&HostileUnit> {
        let boss = self.towns[owner as usize].story.khan.boss?;
        self.hostiles.iter().find(|m| m.id == boss && m.hp > 0.0)
    }

    //只展示当前需要的锣，工坊制作和从库存摆放使用同一物品编号。
    pub fn challenge_gong(&self, owner: u8) -> Option<&Challenge> {
        let Stage::WaitingForGong(tier) = self.towns[owner as usize].story.orc_war else { return None };
        let challenge = &self.resources.vanilla.as_ref()?.orc_war.challenges[&tier];
        (!self.has_challenge_gong(owner, &challenge.gong)).then_some(challenge)
    }

    //城镇面板显示实际门槛与下一步，任务窗口另外提供物品和战斗操作。
    pub fn khan_status(&self, owner: u8) -> String {
        if self.game_mode == GameModeKind::Peaceful { return lang::tr("sim.campaigns_orcs.do_trigger_peace_mode").into(); }
        if self.towns[owner as usize].story.goblin_war != GoblinWarStage::Completed { return lang::tr("sim.campaigns_orcs.waiting_battle_end_coblin").into(); }
        let rules = &self.resources.vanilla.as_ref().unwrap().orc_war;
        let state = &self.towns[owner as usize].story.khan;
        match self.towns[owner as usize].story.orc_war {
            Stage::NotStarted => lang::trf("sim.campaigns_orcs.waiting_net_town_value_reached", &[format_args!("{}", rules.worth)]),
            Stage::Invitation if state.due.is_some() => lang::tr("sim.campaigns_orcs.expect_letter_warchief").into(),
            Stage::Invitation | Stage::Debrief(_) => lang::tr("sim.campaigns_orcs.please_respond_letter_notification").into(),
            Stage::WaitingForGong(tier) => match self.challenge_gong(owner) {
                Some(goal) => lang::trf("sim.campaigns_orcs.please_set_up", &[format_args!("{}", rules.camps[&tier].name),
                    format_args!("{}", self.resources.get(goal.item).display_name)]),
                None => lang::tr("sim.campaigns_orcs.battle_set_waiting_challenger_respond").into(),
            },
            Stage::Assembling(tier) => lang::trf("sim.campaigns_orcs.selection", &[format_args!("{}", rules.camps[&tier].name)]),
            Stage::Challenge(Tier::Blue) if self.khan_leader(owner).is_some_and(|m| self.hostile_at_truce(m)) =>
                lang::trf("sim.campaigns_orcs.camp_blueway_temporarily_suspended_delivered", &[format_args!("{}", self.blue_payments(owner)), format_args!("{}", rules.tribute.successes)]),
            Stage::Challenge(tier) => {
                let name = &rules.camps[&tier].name;
                if let Some(at) = state.raid_at {
                    lang::trf("sim.campaigns_orcs.s_more_next_round_hours", &[format_args!("{name}"), format_args!("{:.1}", (at - self.sim_time).max(0.0) / HOUR)])
                } else { lang::trf("sim.campaigns_orcs.defeat_camp_leader", &[format_args!("{name}")]) }
            }
            Stage::WarchiefPending if state.due.is_some() => lang::tr("sim.campaigns_orcs.tier_four_complete_waiting_warchief").into(),
            Stage::WarchiefPending => lang::tr("sim.campaigns_orcs.warchief_returned_answer_challenge").into(),
            Stage::Completed if self.has_khan_chapter(owner, Chapter::Disciple) => lang::tr("sim.campaigns_orcs.eldne_wants_take_her_disciple").into(),
            Stage::Completed if self.has_khan_chapter(owner, Chapter::Immigrant) => lang::tr("sim.campaigns_orcs.we_have_application_orc_worker").into(),
            Stage::Completed if self.titan_stage(owner) == TitanGaryStage::Defeated => {
                let gong = self.resources.get(rules.recruitment.cleanse.new);
                if let Some(at) = state.disciple_at {
                    lang::trf("sim.campaigns_orcs.titan_defeated_elderne_will_defeated", &[format_args!("{:.1}", (at - self.sim_time).max(0.0) / HOUR)])
                } else if !self.has_challenge_gong(owner, &gong.uri) {
                    lang::trf("sim.campaigns_orcs.put_down_i_ve_got", &[format_args!("{}", gong.display_name)])
                } else if self.population_full(owner) {
                    lang::tr("sim.campaigns_orcs.town_full_orc_recruitment_suspended").into()
                } else {
                    let at = state.immigrant_at.expect_text("sim.campaigns_orcs.since_start_campaign_cycle_invitations");
                    lang::trf("sim.campaigns_orcs.we_ve_set_up_friendship", &[format_args!("{:.1}", (at - self.sim_time).max(0.0) / HOUR)])
                }
            }
            Stage::Completed if self.has_khan_chapter(owner, Chapter::Titan) => lang::tr("sim.campaigns_orcs.eldne_sent_letter_titan_please").into(),
            Stage::Completed => lang::tr("sim.campaigns_orcs.warchief_fallen_any_gongs_still").into(),
        }
    }
}
