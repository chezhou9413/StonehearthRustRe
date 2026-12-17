use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::orc_war::{Role, Rules, Tier};
use crate::{GameWorld, GoblinWarStage, OrcWarStage as Stage, TitanGaryStage};
use crate::campaigns_tribute::scout_letters::Story;
use crate::calendar::SIM_SECONDS_PER_HOUR as HOUR;
use crate::embark::GameModeKind;
use crate::survival::compute_town_net_worth;

mod camps;
pub(crate) use camps::kind as orc_kind;
mod letters;
mod raids;
mod quest;
pub(crate) use letters::Chapter;

//首领、袭扰队和战后委托分别计时。驻军仍在场时保留自己的调校和掉落。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Progress {
    due: Option<f32>,
    pub(crate) camp: Option<u32>,
    pub(crate) boss: Option<u32>,
    pub(crate) units: BTreeMap<u32, (Role, Tier)>,
    sent: u8,
    pub(crate) raid_at: Option<f32>,
    raids: Vec<raids::Expedition>,
    victory_check: f32,
    repeat_at: Option<f32>,
    titan_at: Option<f32>,
    already_killed: bool,
    awaiting_titan: bool,
    disciple_at: Option<f32>,
    immigrant_at: Option<f32>,
}

impl GameWorld {
    //原版时限中的加号表示额外随机时长。
    fn khan_deadline(&mut self, [base, extra]: [f32; 2]) -> f32 {
        self.sim_time + (base + self.next_rand_f32() * extra) * HOUR
    }

    //一轮只记录当前真正需要的等待条件。
    fn set_orc_stage(&mut self, stage: Stage, due: Option<f32>) {
        self.campaigns.orc_war = stage;
        self.campaigns.khan.due = due;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //查找本城已经装好的锣，不计库存和施工中的预览。
    fn has_challenge_gong(&self, uri: &str) -> bool {
        self.furniture.iter().any(|f| f.owner == 0 && f.built && f.uri == uri)
    }

    //与原版等待节点一样，达到条件后队伍会继续集结，收起锣不会取消已触发的营地。
    fn check_khan_stage(&mut self, rules: &Rules) {
        let next_check = self.sim_time + rules.check_hours * HOUR;
        match self.campaigns.orc_war {
            Stage::NotStarted => {
                let worth = self.players.first().map_or_else(|| compute_town_net_worth(self), |p| p.net_worth);
                if worth < rules.worth {
                    self.campaigns.khan.due = Some(next_check);
                    return;
                }
                self.campaigns.khan.victory_check = self.sim_time + rules.victory_check * HOUR;
                self.campaigns.khan.immigrant_at = Some(self.sim_time);
                let at = self.khan_deadline(rules.delay);
                self.set_orc_stage(Stage::Invitation, Some(at));
            }
            Stage::Invitation => self.post_khan(Chapter::Intro, self.camp_center.to_array()),
            Stage::WaitingForGong(tier) => {
                if !self.has_challenge_gong(&rules.challenges[&tier].gong) {
                    self.campaigns.khan.due = Some(next_check);
                    return;
                }
                self.set_orc_stage(Stage::Assembling(tier), None);
                self.establish_khan_camp(tier, rules);
            }
            Stage::Assembling(tier) => self.establish_khan_camp(tier, rules),
            Stage::WarchiefPending => self.post_khan(Chapter::Warchief, self.camp_center.to_array()),
            Stage::Completed => {
                self.campaigns.khan.repeat_at = Some(self.sim_time);
                self.campaigns.khan.titan_at = Some(self.khan_deadline(rules.titan_delay));
            }
            Stage::Challenge(_) | Stage::Debrief(_) => {}
        }
    }

    //战酋投降后，独立的每日检查驱动后续战锣袭扰和泰坦委托。
    fn step_khan_aftermath(&mut self, rules: &Rules) {
        let now = self.sim_time;
        if self.campaigns.khan.repeat_at.is_some_and(|at| now >= at) {
            self.repeat_khan_raid(rules);
            self.campaigns.khan.repeat_at = Some(self.khan_deadline(rules.repeat_delay));
        }
        if self.campaigns.khan.titan_at.take_if(|at| now >= *at).is_none() { return; }
        if self.campaigns.titan_gary != TitanGaryStage::Defeated {
            self.campaigns.khan.awaiting_titan = true;
            self.post_khan(Chapter::Titan, self.camp_center.to_array());
        } else if !self.campaigns.khan.already_killed {
            self.campaigns.khan.already_killed = true;
            self.campaigns.khan.titan_at = Some(now + rules.already_delay * HOUR);
        } else {
            self.post_khan(Chapter::AlreadyKilled, self.camp_center.to_array());
        }
    }

    //与委托信同时监听击杀，已经击败泰坦再收到信的城镇不补发弟子。
    pub(crate) fn khan_titan_defeated(&mut self) {
        let state = &mut self.campaigns.khan;
        if !state.awaiting_titan { return; }
        state.awaiting_titan = false;
        let delay = self.resources.vanilla.as_ref().unwrap().orc_war.recruitment.disciple_hours;
        state.disciple_at = Some(self.sim_time + delay * HOUR);
    }

    //定期邀请自战役开启便独立计时，只有这条线在寄信时检查人口上限。
    fn step_orc_invitations(&mut self, rules: &Rules) {
        let now = self.sim_time;
        let home = self.camp_center.to_array();
        if self.campaigns.khan.disciple_at.take_if(|at| now >= *at).is_some() {
            self.post_khan(Chapter::Disciple, home);
        }
        let Some(at) = self.campaigns.khan.immigrant_at.filter(|at| now >= *at) else { return };
        let invite = &rules.recruitment;
        self.campaigns.khan.immigrant_at = Some(at + invite.interval_hours * HOUR);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        if self.has_challenge_gong(&self.resources.get(invite.cleanse.new).uri) && !self.population_full(0)
            && !self.has_khan_chapter(Chapter::Immigrant) {
            self.post_khan(Chapter::Immigrant, home);
        }
    }

    //任务由房主推进。没有计时或在途队伍时只检查战役阶段。
    pub(crate) fn step_orc_war(&mut self) {
        if self.game_mode == GameModeKind::Peaceful || self.campaigns.goblin_war != GoblinWarStage::Completed { return; }
        let now = self.sim_time;
        let state = &mut self.campaigns.khan;
        if self.campaigns.orc_war == Stage::NotStarted && state.due.is_none() {
            let rules = &self.resources.vanilla.as_ref().unwrap().orc_war;
            state.due = Some(now + rules.check_hours * HOUR);
            return;
        }
        let check = state.due.take_if(|at| *at <= now).is_some();
        if !check && state.raids.is_empty() && !state.raid_at.is_some_and(|at| at <= now)
            && !state.repeat_at.is_some_and(|at| at <= now) && !state.titan_at.is_some_and(|at| at <= now)
            && !state.disciple_at.is_some_and(|at| at <= now) && !state.immigrant_at.is_some_and(|at| at <= now) { return; }
        let data = self.resources.vanilla.clone().unwrap();
        let rules = &data.orc_war;
        if check { self.check_khan_stage(rules); }
        if self.campaigns.orc_war == Stage::Completed { self.step_khan_aftermath(rules); }
        self.step_orc_invitations(rules);
        self.step_khan_raids(rules, &data.tribute);
    }
}
