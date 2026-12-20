use sh_assets::i18n as lang;
pub mod amberstone;
pub(crate) mod hunting;

use crate::campaigns::AmberstoneStage;
use crate::ecology::BulletinKind;
use crate::embark::KingdomKind;
use crate::jobs::JobId;
use crate::quests::{
    ActiveQuest, QuestObjective, QuestRequirement, QuestRequirementKind, QuestReward,
};
use crate::world::GameWorld;

const P_HERALD_HAROLD: &str = "stonehearth/data/gm/campaigns/town_progression/arcs/trigger/town_progression/encounters/images/herald_harold.png";
const P_HERALD_ARKE: &str = "rayyas_children/data/gm/campaigns/town_progression/arcs/trigger/town_progression/encounters/images/herald_arke.png";
const P_HERALD_RONIA: &str = "northern_alliance/data/gm/campaigns/town_progression/arcs/trigger/town_progression/encounters/images/herald_ronia.png";
const P_BUNNY_ENVOY: &str = "stonehearth/data/gm/campaigns/amberstone/images/amberstone-representative.png";
const P_BUNNY_CLAN: &str = "stonehearth/data/gm/campaigns/amberstone/images/gen_bunny_1.png";

impl GameWorld {
    //按派系获取先驱的名称和立绘路径。
    pub(crate) fn faction_herald_identity(&self, owner: u8) -> (&'static str, &'static str) {
        match self.player_kingdom(owner) {
            KingdomKind::Ascendancy => ("i18n(sim.campaigns_quests.royal_herald_harold)", P_HERALD_HAROLD),
            KingdomKind::RayyasChildren => ("i18n(sim.campaigns_quests.rhea_pioneer_acker)", P_HERALD_ARKE),
            KingdomKind::NorthernAlliance => ("i18n(sim.campaigns_quests.herald_north_ronya)", P_HERALD_RONIA),
        }
    }

    //推送带立绘与可选地图定位坐标的剧情公告，返回公告 ID
    pub fn push_story_bulletin_at(
        &mut self,
        owner: u8,
        kind: BulletinKind,
        title: String,
        message: String,
        speaker: &str,
        portrait: &str,
        ref_id: Option<u32>,
        choices: Vec<String>,
        focus_pos: Option<[f32; 3]>,
    ) -> u32 {
        self.town_mut(owner).story.last_story_offer_day = self.calendar.total_day();
        let id = self.push_bulletin_for(owner, kind, title, message, ref_id, choices);
        if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
            b.speaker_name = Some(speaker.to_string());
            b.portrait_path = Some(portrait.to_string());
            b.focus_pos = focus_pos;
        }
        id
    }

    // 为刚生成的战役敌营注册可实时追踪驻军与建筑进度的讨伐任务
    pub(crate) fn register_camp_quest(
        &mut self,
        camp_id: u32,
        tag: &str,
        title: String,
        description: String,
        speaker: &str,
        portrait: &str,
        bulletin_id: Option<u32>,
    ) {
        let Some(camp) = self.enemy_camps.iter().find(|c| c.id == camp_id) else {
            return;
        };
        let total_guards = self.hostiles.iter().filter(|h| h.camp_id == Some(camp_id) && h.hp > 0.0).count();
        let total_props = camp.alive_props();
        let center = camp.center;
        let reward_gold = camp.reward_gold;
        let camp_name = camp.name.clone();
        let qid = self.add_active_quest(ActiveQuest {
            id: 0,
            owner: camp.owner,
            tag: tag.to_string(),
            title,
            description,
            speaker_name: speaker.to_string(),
            portrait_path: portrait.to_string(),
            focus_pos: Some(center),
            objective: QuestObjective::DefeatCamp {
                camp_id,
                camp_name,
                total_guards,
                total_props,
            },
            reward: QuestReward {
                gold: reward_gold,
                items: Vec::new(),
                talisman_job: None,
                summary: lang::message("sim.campaigns_quests.reward_gold_coins_war_booty", &[format_args!("{reward_gold}")]),
            },
            can_abandon: false,
            bulletin_id,
        });
        if let Some(bid) = bulletin_id
            && let Some(b) = self.bulletins.iter_mut().find(|b| b.id == bid)
        {
            b.quest_id = Some(qid);
        }
    }

    //营地消失时同步撤下委托和来信，胜利事件沿用接取时的任务编号。
    pub(crate) fn close_camp_quest(&mut self, id: u32) -> Option<u32> {
        let index = self.campaigns.active_quests.iter().position(|q| {
            matches!(q.objective, QuestObjective::DefeatCamp { camp_id, .. } if camp_id == id)
        })?;
        let quest = self.campaigns.active_quests.remove(index);
        self.bulletins.retain(|b| b.quest_id != Some(quest.id));
        Some(quest.id)
    }
}
