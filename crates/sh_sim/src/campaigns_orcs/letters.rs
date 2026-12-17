use serde::{Deserialize, Serialize};
use sh_assets::i18n::resolve_text;
use sh_assets::vanilla::goblin_tribute::{Dialog, Exit};
use super::{GameWorld, HOUR, Rules, Stage, Story, Tier, TitanGaryStage};
use crate::BulletinKind;

//各级开场和战后来信复用分页公告，读档时恢复到之前阅读的节点。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Chapter {
    Intro,
    Begin(Tier),
    Victory(Tier),
    Warchief,
    Defeated,
    Titan,
    AlreadyKilled,
    Disciple,
    Immigrant,
}

impl Chapter {
    //蓝锣首领战后直接解锁配方，战酋有独立的两段对话。
    pub(crate) fn tree(self, rules: &Rules) -> &Dialog {
        match self {
            Self::Intro => &rules.intro,
            Self::Begin(tier) => &rules.challenges[&tier].begin,
            Self::Victory(tier) => rules.challenges[&tier].victory.as_ref().expect("只有带战后对话的挑战才发信"),
            Self::Warchief => &rules.chief,
            Self::Defeated => &rules.defeated,
            Self::Titan => &rules.titan,
            Self::AlreadyKilled => &rules.already_killed,
            Self::Disciple => &rules.recruitment.disciple_dialog,
            Self::Immigrant => &rules.recruitment.prompt,
        }
    }
}

impl GameWorld {
    //讲述者、画像、选项和翻页顺序都由原战役给出。
    pub(super) fn post_khan(&mut self, chapter: Chapter, focus: [f32; 3]) {
        self.post_scout_letter(Story::Khan(chapter), focus, None);
    }

    //各级锣只解锁自己的配方。已有的摆放物会在下一次原版条件检查中生效。
    fn unlock_khan_challenge(&mut self, tier: Tier, rules: &Rules) {
        if let Some((recipe, title)) = &rules.challenges[&tier].unlock && self.unlock_recipe_for(0, recipe) {
            let name = &rules.camps[&tier].name;
            self.push_bulletin(BulletinKind::Info, resolve_text(title),
                format!("铁匠学会了新战锣的配方。摆放战锣后可挑战{name}。"), None, Vec::new());
            self.bulletins[0].recipient = Some(0);
        }
        self.set_orc_stage(Stage::WaitingForGong(tier), Some(self.sim_time + rules.check_hours * HOUR));
    }

    //成功缴纳三次与击败蓝锣首领通往同一出口。
    pub(crate) fn finish_blue_camp(&mut self, rules: &Rules) {
        if self.campaigns.orc_war != Stage::Challenge(Tier::Blue) { return; }
        self.end_blue_tribute();
        self.end_khan_camp(Tier::Blue);
        self.unlock_khan_challenge(Tier::Red, rules);
    }

    //每个答复只在对应的战役阶段生效，未读完的旧通知不能重新开战。
    pub(crate) fn reply_khan(&mut self, exit: Exit, rules: &Rules) {
        match (self.campaigns.orc_war, exit) {
            (Stage::Invitation, Exit::WaitForFirstGreenToken) => {
                self.open_khan_quest();
                self.unlock_khan_challenge(Tier::Green, rules);
            }
            (Stage::Challenge(Tier::Green), Exit::GenerateGreenTierRaids)
            | (Stage::Challenge(Tier::Red), Exit::GenerateRedTierRaids)
            | (Stage::Challenge(Tier::Purple), Exit::GeneratePurpleTierRaids) => {
                self.campaigns.khan.raid_at = Some(self.sim_time);
            }
            (Stage::Challenge(Tier::Blue), Exit::BlueTierShakedown) => self.start_blue_tribute(),
            (Stage::Debrief(Tier::Green), Exit::UnlockBlueTokenRecipe) => self.unlock_khan_challenge(Tier::Blue, rules),
            (Stage::Debrief(Tier::Red), Exit::UnlockPurpleTokenRecipe) => self.unlock_khan_challenge(Tier::Purple, rules),
            (Stage::Debrief(Tier::Purple), Exit::WaitForWarchiefReturn) => {
                let at = self.khan_deadline(rules.return_delay);
                self.set_orc_stage(Stage::WarchiefPending, Some(at));
            }
            (Stage::WarchiefPending, Exit::CreateWarchiefBossCamp) => {
                self.set_orc_stage(Stage::Assembling(Tier::Warchief), Some(self.sim_time));
            }
            (Stage::Debrief(Tier::Warchief), Exit::MakeOrcNpcsFriendly) => {
                let interval = rules.victory_check * HOUR;
                let phase = (self.sim_time - self.campaigns.khan.victory_check).rem_euclid(interval);
                self.set_orc_stage(Stage::Completed, Some(self.sim_time + interval - phase));
                self.finish_khan_quest();
            }
            (Stage::Completed, Exit::GrantTitanSummoner) => {
                self.grant_orc_gong();
                if self.campaigns.titan_gary == TitanGaryStage::Locked {
                    self.campaigns.titan_gary = TitanGaryStage::GongReady;
                }
                self.unlock_titan_wards(0);
            }
            _ => log::warn!("战役阶段 {:?} 无法处理老可汗对话出口 {exit:?}", self.campaigns.orc_war),
        }
    }
}
