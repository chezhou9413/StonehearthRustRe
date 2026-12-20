use sh_assets::i18n as lang;
use super::{GameWorld, HOUR, JobId, P_BUNNY_ENVOY};
use crate::campaigns::TitanGaryStage;
use crate::campaigns_titan::{MONUMENT, TitanWorkshop};
use crate::{ClanDispatch, QuestObjective};
use sh_assets::vanilla::crops_ecology::AttrDistribution;

pub(super) const PARTNERSHIP: u32 = 222;
pub(super) const STUDY: u32 = 223;
pub(super) const RECIPES: u32 = 224;
pub(super) const WORKSHOP: u32 = 225;
pub(super) const VICTORY: u32 = 226;
pub(super) const SETTLER: u32 = 227;
pub(super) const THANKS: u32 = 228;
pub(super) const ALREADY_DEFEATED: u32 = 229;

impl GameWorld {
    //探索的声望、致谢和移民各自按游戏时间检查，不占用普通委托。
    pub(super) fn step_clan_relations(&mut self, owner: u8) {
        if self.sim_time >= self.towns[owner as usize].story.amberstone_progress.next_check {
            self.towns[owner as usize].story.amberstone_progress.next_check = self.sim_time + (4.0 + self.next_rand_f32()) * HOUR;
            self.check_clan_stage(owner);
        }
        let p = &self.towns[owner as usize].story.amberstone_progress;
        if p.stage == 10 && p.reputation >= 6 && self.sim_time >= p.next_thanks {
            if p.next_thanks > 0.0 && self.dialog_bulletin(owner, THANKS).is_none() {
                self.offer_clan_gift(owner, THANKS, "10_recurring_thanks_dialog", "i18n(sim.campaigns_quests.heart_amberstone)",
                    "i18n(sim.campaigns_quests.elders_asked_me_say_hello)");
            }
            self.towns[owner as usize].story.amberstone_progress.next_thanks = self.sim_time + (36.0 + self.next_rand_f32() * 36.0) * HOUR;
        }
        if self.sim_time >= self.towns[owner as usize].story.amberstone_progress.next_settler {
            self.towns[owner as usize].story.amberstone_progress.next_settler = self.sim_time + 168.0 * HOUR;
            if self.dialog_bulletin(owner, SETTLER).is_none() && self.can_host_clan_settler(owner) {
                self.begin_clan_dialog(owner, SETTLER, "58_prompt_for_recurring_bun_citizen");
            }
        }
        if self.towns[owner as usize].story.amberstone_progress.victory_at.is_some_and(|t| self.sim_time >= t) {
            self.towns[owner as usize].story.amberstone_progress.victory_at = None;
            if self.towns[owner as usize].story.amberstone_progress.titan_already_defeated {
                self.begin_clan_dialog(owner, ALREADY_DEFEATED, "59_titan_already_killed_dialog");
            } else {
                self.begin_clan_dialog(owner, VICTORY, "57_titan_defeated_dialog");
            }
        }
    }

    //在邀请发出时推进阶段。拒绝研修仍可收到下一阶段的来信。
    fn check_clan_stage(&mut self, owner: u8) {
        let p = &self.towns[owner as usize].story.amberstone_progress;
        let (stage, event, intro) = match (p.stage, p.reputation) {
            (10, 8..) => (20, PARTNERSHIP, "20_partnership_intro"),
            (20, 12..) => (30, STUDY, "30_geomancy_intro"),
            (30, 20..) => (40, RECIPES, "40_recipe_sharing_intro"),
            (40, 25..) if self.titan_stage(owner) == TitanGaryStage::Defeated => {
                self.towns[owner as usize].story.amberstone_progress.stage = 50;
                self.towns[owner as usize].story.amberstone_progress.victory_at = Some(self.sim_time + HOUR / 120.0);
                self.towns[owner as usize].story.amberstone_progress.titan_already_defeated = true;
                return;
            }
            (40, 25..) => (50, WORKSHOP, "50_titan_dialog"),
            _ => return,
        };
        if stage == 20 { self.dismiss_clan_dialog(owner, THANKS); }
        self.towns[owner as usize].story.amberstone_progress.stage = stage;
        self.begin_clan_dialog(owner, event, intro);
    }

    //击败泰坦时结束未答复的合作邀请。已在外的工匠会按期返城。
    pub(crate) fn clan_titan_defeated(&mut self, owner: u8) {
        if self.towns[owner as usize].story.amberstone_progress.stage < 50 { return; }
        self.towns[owner as usize].story.amberstone_progress.victory_at = Some(self.sim_time + HOUR);
        self.convert_clan_slayer_gift(owner);
        self.dismiss_clan_dialog(owner, WORKSHOP);
        if let Some(idx) = self.campaigns.active_quests.iter().position(|q| q.owner == owner && matches!(q.objective,
            QuestObjective::DispatchSelection { mission: ClanDispatch::Workshop })) {
            let q = self.campaigns.active_quests.remove(idx);
            if let Some(b) = self.bulletins.iter_mut().find(|b| b.quest_id == Some(q.id)) {
                b.resolved = true;
            }
        }
    }

    //合作、推迟和谢绝分别进入派员、短期等待和长期等待，已进入工坊流程或泰坦倒下后不重复触发。
    pub(super) fn answer_clan_workshop(&mut self, owner: u8, edge: &str) {
        if self.titan_stage(owner) == TitanGaryStage::Defeated
            || !matches!(self.towns[owner as usize].story.titan.workshop, TitanWorkshop::Locked)
            || self.campaigns.active_quests.iter().any(|q| q.owner == owner && matches!(q.objective,
                QuestObjective::DispatchSelection { mission: ClanDispatch::Workshop }
                | QuestObjective::DispatchTimer { mission: ClanDispatch::Workshop, .. }))
        {
            return;
        }
        if edge == "50_titan_weapon_quest" {
            self.start_amberstone_dispatch(owner, ClanDispatch::Workshop);
        } else {
            self.delay_titan_workshop(owner, edge == "50_titan_completely_decline_delay");
        }
    }

    //外派居民仍然占用人口名额，纪念碑必须已经落地。
    pub(super) fn can_host_clan_settler(&self, owner: u8) -> bool {
        if !self.furniture.iter().any(|f| f.owner == owner && f.built && f.uri == MONUMENT) { return false; }
        let (used, limit) = self.immigration_capacity(owner);
        used < limit
    }

    //战后加入的地术师有独立的等级、属性范围和一整套地术物资。
    pub(super) fn welcome_clan_settler(&mut self, owner: u8, geomancer: bool) {
        let (_, person) = if geomancer {
            let limits = AttrDistribution {
                allocated_min: 1, allocated_max: 1, mind_min: 6, mind_max: 7,
                body_min: 4, body_max: 4, spirit_min: 6, spirit_max: 7,
            };
            self.offer_clan_gift(owner, 239, "57_bun_geomancer_starter_kit", "i18n(sim.campaigns_quests.galleries_geologist)", "i18n(sim.campaigns_quests.new_geologist_brought_piece_geotechnical)");
            self.add_rabbit_ally(owner, "i18n(sim.campaigns_quests.amber_rock_core)", JobId::Geomancer, 5, limits)
        } else {
            let limits = AttrDistribution {
                allocated_min: 4, allocated_max: 8, mind_min: 2, mind_max: 7,
                body_min: 1, body_max: 4, spirit_min: 2, spirit_max: 7,
            };
            self.add_rabbit_ally(owner, "", JobId::Worker, 1, limits)
        };
        self.refresh_town_caps(owner);
        self.clan_note(owner, "i18n(sim.campaigns_quests.new_hare_resident)", &lang::message("sim.campaigns_quests.joined_town", &[format_args!("{person}")]), P_BUNNY_ENVOY);
    }
}
