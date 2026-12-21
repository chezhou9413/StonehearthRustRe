use sh_assets::i18n::{self as lang, ExpectText as _};
use sh_assets::i18n::{resolve_text, t};
use sh_assets::vanilla::goblin_tribute::{Exit, Rules};

use super::{GameWorld, Stage};
use crate::{BulletinKind, SimEvent, campaigns_step::EVT_GOBLIN_SHAKEDOWN};

//索要、备货和收取使用收集任务的三组按钮。
fn options(stage: &Stage) -> Vec<String> {
    let common = |key: &str| t(&format!("stonehearth.ui.game.common.{key}"));
    let quest = |key: &str| t(&format!("stonehearth.ui.game.bulletin.collection_quest.{key}"));
    match stage {
        Stage::Offer => vec![common("accept"), common("decline")],
        Stage::Preparing => vec![common("ok"), quest("cancel")],
        Stage::Due => vec![quest("pay"), quest("cancel")],
        _ => vec![common("ok")],
    }
}

impl GameWorld {
    //只撤下当前营地的旧信，新信分配新编号，过期的重复点击无法影响下一步。
    pub(super) fn close_tribute_letter(&mut self, owner: u8) {
        if let Some(id) = self.towns[owner as usize].story.tribute.bulletin.take() {
            self.bulletins.retain(|b| b.id != id);
        }
    }

    //随机对白在寄信时确定，重开窗口和读档沿用同一条。
    pub(super) fn tribute_letter(&mut self, owner: u8, stage: Stage, rules: &Rules) {
        let letters = if self.is_blue_tribute(owner) { &self.resources.vanilla.as_ref().unwrap().orc_war.tribute.letters }
            else { &rules.letters };
        let node = match &stage {
            Stage::Offer => &letters["shakedown"],
            Stage::Preparing => &letters["collection_progress"],
            Stage::Due => &letters["collection_due"],
            Stage::Refused => &letters["shakedown_refused"],
            Stage::Failed => &letters["collection_failed"],
            Stage::Paid => &letters["collection_success"],
            Stage::Talk { gift, page } => {
                let tree = if *gift { &rules.recall } else { &rules.departure };
                &tree.nodes[page]
            }
            _ => unreachable!("{}", lang::tr("sim.campaigns_tribute.letters_only_use_dialogue_phase")),
        };
        let page = node.bulletin.clone();
        let index = self.loot_count([0, page.message.len() as u32 - 1]) as usize;
        let Some(boss) = self.tribute_boss(owner) else {
            if self.is_blue_tribute(owner) { self.end_blue_tribute(owner); } else { self.stop_tribute(owner); }
            return;
        };
        let name = boss.custom_name.as_deref().unwrap_or_else(|| boss.kind.label());
        let text = |key: &str| resolve_text(key).replace("[name(i18n_data.boss)]", name);
        let title = text(&page.title);
        let speaker = text(&page.dialog_title);
        let message = text(&page.message[index]);
        let focus = Some(boss.pos);
        let labels = if matches!(stage, Stage::Talk { .. }) {
            page.choices.keys().map(|s| t(&s.replace(':', "."))).collect()
        } else { options(&stage) };
        self.close_tribute_letter(owner);
        let id = self.push_bulletin_for(owner, BulletinKind::Quest, title, message, Some(EVT_GOBLIN_SHAKEDOWN), labels);
        let b = &mut self.bulletins[0];
        b.speaker_name = Some(speaker);
        b.portrait_path = Some(page.portrait.trim_start_matches('/').to_owned());
        b.focus_pos = focus;
        self.towns[owner as usize].story.tribute.bulletin = Some(id);
        self.towns[owner as usize].story.tribute.stage = stage;
    }

    //先完整复核再扣货，整批交付在同一条房主指令内结束。
    fn pay_tribute(&mut self, owner: u8, id: u32, rules: &Rules) {
        let Some(progress) = self.tribute_progress(owner, id).filter(|p| p.payable()) else {
            //发送后若有工人先预约了物品，用新编号重开原信，不重抽需求和对白。
            let next = self.alloc_entity_id();
            if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
                b.id = next;
                b.shown_to = Default::default();
                self.towns[owner as usize].story.tribute.bulletin = Some(next);
            }
            return;
        };
        for (kind, _, count) in progress.items {
            for _ in 0..count {
                self.take_owned_item(owner, kind).expect_text("sim.campaigns_tribute.entire_inventory_verified_prior_delivery");
            }
        }
        self.towns[owner as usize].story.tribute.items.clear();
        self.towns[owner as usize].story.tribute.paid += 1;
        self.events.push(SimEvent::QuestCompleted { owner, quest_id: id, pos: self.player_camp(owner), is_epic: false });
        self.tribute_letter(owner, Stage::Paid, rules);
    }

    //答复只对本城当前未处理的信件生效，收到准备页的确认只合上窗口。
    pub(crate) fn reply_tribute(&mut self, owner: u8, id: u32, choice: u8) {
        let t = &self.towns[owner as usize].story.tribute;
        if t.bulletin != Some(id) { return; }
        let Some(cid) = t.camp else { return };
        let blue = self.is_blue_tribute(owner);
        if self.tribute_boss(owner).is_none() {
            if blue { self.end_blue_tribute(owner); } else { self.stop_tribute(owner); }
            return;
        }
        let data = self.resources.vanilla.clone().unwrap();
        let rules = &data.tribute;
        match (&t.stage, choice) {
            (Stage::Offer, 0) => {
                self.tribute_letter(owner, Stage::Preparing, rules);
                self.wait_tribute(owner, Stage::Preparing, if blue { data.orc_war.tribute.hours } else { rules.collect_hours });
                self.events.push(SimEvent::QuestAccepted { owner, quest_id: id, pos: self.player_camp(owner) });
            }
            (Stage::Offer, 1) => {
                self.end_truce(owner, cid);
                self.tribute_letter(owner, Stage::Refused, rules);
            }
            (Stage::Preparing, 0) => return,
            (Stage::Due, 0) => self.pay_tribute(owner, id, rules),
            (Stage::Preparing | Stage::Due, 1) => {
                if blue { self.end_truce(owner, cid); }
                self.tribute_letter(owner, Stage::Failed, rules);
            }
            (Stage::Paid, 0) if blue => {
                let complete = t.paid >= data.orc_war.tribute.successes;
                self.close_tribute_letter(owner);
                if complete { self.finish_blue_camp(owner, &data.orc_war); }
                else { self.wait_tribute(owner, Stage::Repeat, data.orc_war.tribute.repeat); }
            }
            (Stage::Paid, 0) => {
                let complete = t.paid >= rules.successes;
                self.close_tribute_letter(owner);
                if complete { self.wait_tribute(owner, Stage::Recall, rules.call_hours); }
                else { self.wait_tribute(owner, Stage::Repeat, rules.next_hours); }
            }
            (Stage::Failed | Stage::Refused, 0) if blue => {
                self.end_blue_tribute(owner);
                self.towns[owner as usize].story.khan.raid_at = Some(self.sim_time);
            }
            (Stage::Failed | Stage::Refused, 0) => {
                self.end_truce(owner, cid);
                self.close_tribute_letter(owner);
                self.towns[owner as usize].story.tribute.items.clear();
                self.wait_tribute(owner, Stage::Raids(0), 0.0);
            }
            (Stage::Talk { gift, page }, n) => {
                let tree = if *gift { &rules.recall } else { &rules.departure };
                let Some(reply) = tree.nodes[page].bulletin.choices.values().nth(n as usize) else { return };
                if let Some(next) = &reply.next_node {
                    self.tribute_letter(owner, Stage::Talk { gift: *gift, page: next.clone() }, rules);
                } else {
                    if matches!(reply.out_edge, Some(Exit::RewardLoot)) {
                        let (gifts, gold) = self.draw_town_gift(&rules.gift, 0);
                        self.give_town_gifts(owner, &gifts, gold);
                    }
                    self.depart_tribute_camp(owner, cid, rules);
                }
            }
            _ => return,
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
