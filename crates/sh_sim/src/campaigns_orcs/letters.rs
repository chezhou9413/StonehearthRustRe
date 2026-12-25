use sh_assets::i18n::{self as lang, ExpectText as _};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::goblin_tribute::{Dialog, Exit};
use super::{GameWorld, HOUR, Rules, Stage, Story, Tier};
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
            Self::Victory(tier) => rules.challenges[&tier].victory.as_ref().expect_text("sim.campaigns_orcs.only_challenge_post_war_dialogue"),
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
    pub(super) fn post_khan(&mut self, owner: u8, chapter: Chapter, focus: [f32; 3]) {
        self.post_scout_letter(owner, Story::Khan(chapter), focus, None);
    }

    //首面锣没有单独的授艺来信，按任务提示中的本国配方授予需要学习的图纸。
    pub(crate) fn sync_scout_gong_recipe(&mut self, owner: u8) {
        if self.town(owner).story.orc_war != Stage::WaitingForGong(Tier::Green) { return; }
        let data = self.resources.vanilla.as_ref().unwrap();
        let challenge = &data.orc_war.challenges[&Tier::Green];
        let Some(id) = challenge.recipes[self.player_kingdom(owner) as usize] else { return };
        let recipe = data.recipes.get(id);
        if recipe.manual_unlock && !self.town(owner).unlocked_recipes.contains(&recipe.full_id) {
            self.unlock_recipes_for(owner, [recipe.full_id.clone()]);
        }
    }

    //各级锣只解锁自己的配方。已有的摆放物会在下一次条件检查中生效。
    fn unlock_khan_challenge(&mut self, owner: u8, tier: Tier, rules: &Rules) {
        if let Some((recipe, title)) = &rules.challenges[&tier].unlock && self.unlock_recipe_for(owner, recipe) {
            let name = &rules.camps[&tier].name;
            self.push_bulletin_for(owner, BulletinKind::Info, title.clone(),
                lang::message("sim.campaigns_orcs.blacksmith_learns_recipe_new_turn", &[format_args!("{name}")]), None, Vec::new());
        }
        self.set_orc_stage(owner, Stage::WaitingForGong(tier), Some(self.sim_time + rules.check_hours * HOUR));
    }

    //成功缴纳三次与击败蓝锣首领通往同一出口。
    pub(crate) fn finish_blue_camp(&mut self, owner: u8, rules: &Rules) {
        if self.towns[owner as usize].story.orc_war != Stage::Challenge(Tier::Blue) { return; }
        self.end_blue_tribute(owner);
        self.end_khan_camp(owner, Tier::Blue);
        self.unlock_khan_challenge(owner, Tier::Red, rules);
    }

    //每个答复只在对应的战役阶段生效，未读完的旧通知不能重新开战。
    pub(crate) fn reply_khan(&mut self, owner: u8, previous: u32, exit: Exit, rules: &Rules) {
        match (self.towns[owner as usize].story.orc_war, exit) {
            (Stage::Invitation, Exit::WaitForFirstGreenToken) => {
                self.open_khan_quest(owner);
                self.unlock_khan_challenge(owner, Tier::Green, rules);
                self.sync_scout_gong_recipe(owner);
            }
            (Stage::Challenge(Tier::Green), Exit::GenerateGreenTierRaids)
            | (Stage::Challenge(Tier::Red), Exit::GenerateRedTierRaids)
            | (Stage::Challenge(Tier::Purple), Exit::GeneratePurpleTierRaids) => {
                self.towns[owner as usize].story.khan.raid_at = Some(self.sim_time);
            }
            (Stage::Challenge(Tier::Blue), Exit::BlueTierShakedown) => {
                self.start_blue_tribute(owner);
                if let Some(id) = self.town(owner).story.tribute.bulletin
                    && let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
                    b.continued_from = Some(previous);
                }
            }
            (Stage::Debrief(Tier::Green), Exit::UnlockBlueTokenRecipe) => self.unlock_khan_challenge(owner, Tier::Blue, rules),
            (Stage::Debrief(Tier::Red), Exit::UnlockPurpleTokenRecipe) => self.unlock_khan_challenge(owner, Tier::Purple, rules),
            (Stage::Debrief(Tier::Purple), Exit::WaitForWarchiefReturn) => {
                let at = self.khan_deadline(rules.return_delay);
                self.set_orc_stage(owner, Stage::WarchiefPending, Some(at));
            }
            (Stage::WarchiefPending, Exit::CreateWarchiefBossCamp) => {
                self.set_orc_stage(owner, Stage::Assembling(Tier::Warchief), Some(self.sim_time));
            }
            (Stage::Debrief(Tier::Warchief), Exit::MakeOrcNpcsFriendly) => {
                let interval = rules.victory_check * HOUR;
                let phase = (self.sim_time - self.towns[owner as usize].story.khan.victory_check).rem_euclid(interval);
                self.set_orc_stage(owner, Stage::Completed, Some(self.sim_time + interval - phase));
                self.finish_khan_quest(owner);
            }
            (Stage::Completed, Exit::GrantTitanSummoner) => {
                self.grant_orc_gong(owner);
                self.unlock_titan_wards(owner);
            }
            _ => log::warn!("{}", lang::trf("sim.campaigns_orcs.battle_stage_t_handle_old", &[format_args!("{:?}", self.towns[owner as usize].story.orc_war), format_args!("{exit:?}")])),
        }
    }
}
