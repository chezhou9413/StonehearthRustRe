use sh_assets::i18n::ExpectText as _;
use sh_assets::i18n::{resolve_text, t};

use super::{GameWorld, Letter, Rules};
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::{BulletinItem, BulletinKind, SimEvent, TributeProgress};

impl BulletinItem {
    //回复时客户端跟随本封信关联的下一页，不会误开另一座城镇的对话。
    pub fn is_forest_letter(&self) -> bool {
        self.forest_letter.is_some()
    }

    //回礼与建城礼共享物品行和限时领取规则。
    pub(crate) fn forest_gifts(&self) -> Option<&[crate::treasure::Gift]> {
        match self.forest_letter.as_deref()? {
            Letter::Gift { items, .. } => Some(items),
            _ => None,
        }
    }

    //交付页展示当前可领库存，追缴页只展示已经被取走的数量。
    pub fn collection_progress(&self, world: &GameWorld) -> Option<TributeProgress> {
        let (items, due) = match self.forest_letter.as_deref() {
            Some(Letter::Due(demand)) => {
                let stock = world.physical_stock(self.recipient.expect_text("sim.campaigns_raids.letter_tree_genie_name_town"));
                (demand.items.iter().map(|&(id, n)| (id, stock[id.0 as usize], n)).collect(), true)
            }
            Some(Letter::Taken(taken)) => (taken.iter().map(|&(id, n)| (id, 0, n)).collect(), false),
            Some(_) => return None,
            None => return world.tribute_progress(self.recipient?, self.id),
        };
        Some(TributeProgress { items, preparing_hours: None, due, round: None })
    }
}

impl GameWorld {
    //来信按节点播放，文字和赠礼在发出时确定。
    pub(super) fn forest_page(&mut self, owner: u8, previous: Option<u32>, letter: Letter, rules: &Rules) {
        let page = match &letter {
            Letter::Introduction(_) => "introduction",
            Letter::Due(_) => "collection_due",
            Letter::Paid(_) => "collection_success",
            Letter::Refused(_) => "collection_failed",
            Letter::Taken(_) => "revenge",
            Letter::Gift { .. } => "simple_message",
        };
        let choices = match &letter {
            Letter::Due(_) => vec![t("stonehearth.ui.game.bulletin.collection_quest.pay"),
                t("stonehearth.ui.game.bulletin.collection_quest.cancel")],
            Letter::Gift { .. } => vec![t(&rules.gift_choice.replace(':', "."))],
            _ => vec![t("stonehearth.ui.game.common.ok")],
        };
        let node = &rules.letters[page].bulletin;
        let index = self.loot_count([0, node.message.len() as u32 - 1]) as usize;
        let town = &self.players.iter().find(|p| p.player_id == owner).expect_text("sim.campaigns_raids.recipient_letter_encamped").town_name;
        let text = |line: &str| resolve_text(line).replace("[str(i18n_data.town_name)]", town);
        let speaker = text(&node.dialog_title);
        self.push_bulletin(BulletinKind::Quest, text(&node.title), text(&node.message[index]), None, choices);
        let b = &mut self.bulletins[0];
        b.recipient = Some(owner);
        b.continued_from = previous;
        b.portrait_path = Some(node.portrait.trim_start_matches('/').to_owned());
        b.speaker_name = (!speaker.is_empty()).then_some(speaker);
        if matches!(letter, Letter::Gift { .. }) {
            b.expires_at = Some(self.sim_time + rules.gift_timeout * SIM_SECONDS_PER_HOUR);
        }
        b.forest_letter = Some(Box::new(letter));
    }

    //前一页已经从公告板取出，迟到或重复的答复无法二次扣货或领取赠礼。
    pub(crate) fn answer_forest(&mut self, owner: u8, mut current: BulletinItem, choice: u8) {
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_raids.genie_dialogue_requires_rules_battle");
        let rules = &data.raid_parties.forest;
        let previous = current.id;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        let next = match *current.forest_letter.take().expect_text("sim.campaigns_raids.letter_confirmed_tree_sperm") {
            Letter::Introduction(demand) => Letter::Due(demand),
            Letter::Due(demand) if choice != 0 => Letter::Refused(demand),
            Letter::Due(demand) => {
                if !self.pay_physical_items(owner, &demand.items) {
                    //传输途中物品被预约时重新打开原清单，旧答复随公告编号失效。
                    current.id = self.alloc_entity_id();
                    current.continued_from = Some(previous);
                    current.shown_to = Default::default();
                    current.forest_letter = Some(Box::new(Letter::Due(demand)));
                    self.bulletins.insert(0, current);
                    return;
                }
                self.events.push(SimEvent::QuestCompleted {
                    owner, quest_id: previous, pos: self.player_camp(owner), is_epic: false,
                });
                Letter::Paid(demand.gold)
            }
            Letter::Paid(value) => {
                let (items, gold) = self.draw_town_gift(&rules.gift, value);
                Letter::Gift { items, gold }
            }
            Letter::Gift { items, gold } => {
                self.give_town_gifts(owner, &items, gold);
                return;
            }
            Letter::Refused(demand) => Letter::Taken(self.reclaim_logs(owner, demand, rules)),
            Letter::Taken(_) => {
                let delay = self.forest_delay(rules.wait);
                self.town_mut(owner).forest.wrath.push(delay);
                return;
            }
        };
        self.forest_page(owner, Some(previous), next, rules);
    }
}
