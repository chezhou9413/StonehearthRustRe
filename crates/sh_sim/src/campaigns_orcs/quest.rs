use super::{Chapter, GameModeKind, GameWorld, GoblinWarStage, Stage, Tier, TitanGaryStage, HOUR};
use crate::{ActiveQuest, HostileUnit, QuestObjective, QuestReward, SimEvent};
use sh_assets::vanilla::orc_war::Challenge;

impl GameWorld {
    //全程使用一条任务，进度直接读取归属城镇保存的阶段。
    pub(super) fn open_khan_quest(&mut self, owner: u8) {
        let (speaker, portrait) = self.faction_herald_identity(owner);
        self.add_active_quest(ActiveQuest {
            owner,
            id: 0, tag: "old_khan".into(), title: "老可汗的挑战".into(),
            description: "摆放战锣接受挑战。击败营地首领，或在蓝锣阶段完成约定的贡品。".into(),
            speaker_name: speaker.into(), portrait_path: portrait.into(),
            focus_pos: None, objective: QuestObjective::KhanChallenge,
            reward: QuestReward { summary: "解锁下一面战锣的配方，最终与战酋会面。".into(), ..Default::default() },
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
        if self.game_mode == GameModeKind::Peaceful { return "和平模式下不触发".into(); }
        if self.towns[owner as usize].story.goblin_war != GoblinWarStage::Completed { return "等待哥布林战役结束".into(); }
        let rules = &self.resources.vanilla.as_ref().unwrap().orc_war;
        let state = &self.towns[owner as usize].story.khan;
        match self.towns[owner as usize].story.orc_war {
            Stage::NotStarted => format!("等待城镇净值达到 {}", rules.worth),
            Stage::Invitation if state.due.is_some() => "战酋即将来信".into(),
            Stage::Invitation | Stage::Debrief(_) => "请在通知中答复来信".into(),
            Stage::WaitingForGong(tier) => match self.challenge_gong(owner) {
                Some(goal) => format!("{}，请摆放{}", rules.camps[&tier].name, self.resources.get(goal.item).display_name),
                None => "战锣已摆放，等待挑战者回应".into(),
            },
            Stage::Assembling(tier) => format!("{}正在选择驻地", rules.camps[&tier].name),
            Stage::Challenge(Tier::Blue) if self.khan_leader(owner).is_some_and(|m| self.hostile_at_truce(m)) =>
                format!("蓝锣营地暂时停战，已交付 {}/{} 次。请查看贡品来信。", self.blue_payments(owner), rules.tribute.successes),
            Stage::Challenge(tier) => {
                let name = &rules.camps[&tier].name;
                if let Some(at) = state.raid_at {
                    format!("{name}，距下次出兵还有 {:.1} 小时", (at - self.sim_time).max(0.0) / HOUR)
                } else { format!("{name}，击败营地首领") }
            }
            Stage::WarchiefPending if state.due.is_some() => "四级挑战完成，等待战酋返回".into(),
            Stage::WarchiefPending => "战酋已返回，请答复战书".into(),
            Stage::Completed if self.has_khan_chapter(owner, Chapter::Disciple) => "埃尔德内希望你接纳她的弟子，请答复来信".into(),
            Stage::Completed if self.has_khan_chapter(owner, Chapter::Immigrant) => "有兽人工人申请加入，请答复来信".into(),
            Stage::Completed if self.titan_stage(owner) == TitanGaryStage::Defeated => {
                let gong = self.resources.get(rules.recruitment.cleanse.new);
                if let Some(at) = state.disciple_at {
                    format!("泰坦已落败，埃尔德内将在 {:.1} 小时内来信", (at - self.sim_time).max(0.0) / HOUR)
                } else if !self.has_challenge_gong(owner, &gong.uri) {
                    format!("摆放{}可迎来兽人移民", gong.display_name)
                } else if self.population_full(owner) {
                    "城镇人口已满，兽人招募暂停".into()
                } else {
                    let at = state.immigrant_at.expect("战役开始后已启动周期邀请");
                    format!("已摆放友谊之锣，距下次移民检查还有 {:.1} 小时", (at - self.sim_time).max(0.0) / HOUR)
                }
            }
            Stage::Completed if self.has_khan_chapter(owner, Chapter::Titan) => "埃尔德内送来了泰坦委托，请答复来信".into(),
            Stage::Completed => "战酋已落败，仍摆放的战锣会引来挑战者".into(),
        }
    }
}
