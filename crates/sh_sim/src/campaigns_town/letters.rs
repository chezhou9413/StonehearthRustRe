use sh_assets::i18n as lang;
use crate::{BulletinItem, BulletinKind, GameWorld};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sh_assets::i18n::{resolve_text, t};
use sh_assets::vanilla::shop::CARAVAN_GIFT;

const DONATION: &str = "town_founding_food_donation";

//公告携带当前页和已经抽出的贺礼，存档或关窗不会重抽。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct TownLetter {
    scene: String,
    page: String,
    portrait_offset: i32,
    gifts: Vec<crate::treasure::Gift>,
    gold: u32,
}

impl BulletinItem {
    //赠礼横幅会自动收起，清单留在公告板等待回复。
    pub(crate) fn is_town_donation(&self) -> bool {
        self.town_letter.as_ref().is_some_and(|l| matches!(l.scene.as_str(), DONATION | CARAVAN_GIFT))
    }

    //读取本封信的头像偏移量。
    pub fn portrait_offset(&self) -> i32 {
        self.town_letter.as_ref().map_or(0, |letter| letter.portrait_offset)
    }

    //城镇升级入口和连续剧情只跟踪城镇主线，商队赠礼由公告板单独处理。
    pub fn is_town_letter(&self) -> bool {
        self.town_letter.as_ref().is_some_and(|letter| letter.scene != CARAVAN_GIFT)
    }

    //各城镇的赠礼共用逐行显现和物品图标。
    pub fn letter_gifts<'a>(&'a self, world: &'a GameWorld) -> &'a [crate::treasure::Gift] {
        if let Some(gifts) = self.forest_gifts() { return gifts; }
        match &self.town_letter {
            Some(l) => &l.gifts,
            None => self.recipient.map_or(&[], |owner| world.clan_gift_items(owner, self.id)),
        }
    }
}

impl GameWorld {
    //从对应王国的战役索引读取实际挂载节点，跳过包内未接入的旧节点。
    pub fn town_encounter(&self, owner: u8, scene: &str) -> Option<&Value> {
        let data = self.resources.vanilla.as_ref()?;
        if scene == CARAVAN_GIFT {
            return data.monsters_gm.campaigns[data.caravans.rayya.campaign_index].encounter_by_edge(scene);
        }
        let rules = &data.town_trials[self.player_kingdom(owner) as usize];
        data.monsters_gm.campaigns[rules.campaign_index].encounter(scene)
    }

    //替换信中的远征编号和已确认的城名。
    fn town_text(&self, owner: u8, text: &str) -> String {
        let player = self.players.iter().find(|p| p.player_id == owner).unwrap();
        let serial = self.town(owner).serial;
        let suffix = match (serial % 100, serial % 10) {
            (11..=13, _) => "th", (_, 1) => "st", (_, 2) => "nd", (_, 3) => "rd", _ => "th",
        };
        resolve_text(text).replace("[str(i18n_data.town_serial_number)]", &serial.to_string())
            .replace("[str(i18n_data.english_town_ordinal_suffix)]", suffix)
            .replace("[str(i18n_data.town_name)]", &player.town_name)
    }

    //读取本王国的起始页，赠礼对话使用独立的单页节点。
    pub(crate) fn begin_town_letter(&mut self, owner: u8, scene: &str) {
        let Some(data) = self.town_encounter(owner, scene) else {
            log::error!("{}", lang::trf("sim.campaigns_town.town_lack_battle_nodes", &[format_args!("{owner}"), format_args!("{scene}")]));
            return;
        };
        let page = if matches!(scene, DONATION | CARAVAN_GIFT) { "simple_message" }
            else { data["dialog_tree_info"]["start_node"].as_str().unwrap() }.to_owned();
        self.post_town_page(owner, scene, page, None);
    }

    //用同一份排序生成选项和响应。译文只影响显示，不影响剧情去向。
    fn post_town_page(&mut self, owner: u8, scene: &str, page: String, previous: Option<u32>) {
        let data = self.town_encounter(owner, scene).unwrap();
        let donation = matches!(scene, DONATION | CARAVAN_GIFT);
        let info = &data[if donation { "donation_dialog_info" } else { "dialog_tree_info" }];
        let bulletin = &info["nodes"][&page]["bulletin"];
        let Some(choices) = bulletin["choices"].as_object() else {
            log::error!("{}", lang::trf("sim.campaigns_town.town_s_letter_missing_options", &[format_args!("{owner}"), format_args!("{scene}"), format_args!("{page}")]));
            return;
        };
        let text = |field: &str| self.town_text(owner, bulletin[field].as_str().unwrap());
        let title = text("title");
        let speaker = text("dialog_title");
        let portrait = bulletin["portrait"].as_str().map(|v| v.trim_start_matches('/').to_owned());
        let portrait_offset = bulletin["portrait_offset"].as_i64().unwrap_or(0) as i32;
        let labels = choices.keys().map(|key| {
            if key.starts_with("i18n(") { resolve_text(key) } else { t(&key.replace(':', ".")) }
        }).collect();
        let (message, gifts, gold, expires_at) = if donation {
            let data = self.resources.vanilla.clone().unwrap();
            let gift = if scene == CARAVAN_GIFT { &data.caravans.gift }
                else { &data.town_trials[self.player_kingdom(owner) as usize].gifts.founding };
            let index = self.loot_count([0, gift.messages.len() as u32 - 1]);
            let message = self.town_text(owner, &gift.messages[index as usize]);
            let (items, gold) = self.draw_town_gift(&gift.table, gift.gold);
            let expires = gift.active_hours.map(|hours| self.sim_time + hours * crate::calendar::SIM_SECONDS_PER_HOUR);
            (message, items, gold, expires)
        } else {
            (text("message"), Vec::new(), 0, None)
        };
        let kind = if scene == "reembark_dialog" { BulletinKind::Reembark } else { BulletinKind::Quest };
        self.push_bulletin(kind, title, message, None, labels);
        let b = &mut self.bulletins[0];
        b.town_letter = Some(TownLetter { scene: scene.into(), page, portrait_offset, gifts, gold });
        b.recipient = Some(owner);
        b.portrait_path = portrait;
        b.speaker_name = Some(speaker);
        b.continued_from = previous;
        b.expires_at = expires_at;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //把本城的战役赠礼送到自己的营地，金币直接入账。
    pub(crate) fn give_town_gifts(&mut self, owner: u8, gifts: &[crate::treasure::Gift], gold: u32) {
        let data = self.resources.vanilla.as_ref().unwrap();
        let mut lots = Vec::new();
        for (key, count, quality) in gifts {
            if key == &data.treasure.currency { continue; }
            if let Some(id) = self.resources.find(key) {
                lots.push((id, *count, *quality));
            } else {
                log::error!("{}", lang::trf("sim.campaigns_town.town_letter_gift_short_supplies", &[format_args!("{owner}"), format_args!("{key}")]));
            }
        }
        self.land_supplies(owner, data.embark.gift_radius, &lots);
        if gold > 0 { self.set_player_gold(owner, self.shop_gold(owner).saturating_add(gold)); }
        self.ledger.mark_dirty();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //炉火预告的赠礼无需再确认，三国各有自己的物品表。
    pub(super) fn give_hearth_gift(&mut self, owner: u8) {
        let data = self.resources.vanilla.clone().unwrap();
        let gifts = &data.town_trials[self.player_kingdom(owner) as usize].gifts;
        let (items, gold) = self.draw_town_gift(&gifts.hearth, 0);
        self.give_town_gifts(owner, &items, gold);
    }

    //按原节点的下一页和出口执行，跳过说明和完整阅读汇合于同一选择界面。
    pub(crate) fn reply_town_letter(&mut self, owner: u8, b: &BulletinItem, index: u8) {
        let letter = b.town_letter.as_ref().unwrap();
        let scene = &letter.scene;
        if b.is_town_donation() {
            let data = self.resources.vanilla.as_ref().unwrap();
            let (gift, next) = if scene == CARAVAN_GIFT {
                (&data.caravans.gift, None)
            } else {
                let gifts = &self.town_trials(owner).gifts;
                (&gifts.founding, Some(gifts.departure.clone()))
            };
            if gift.accept[index as usize] {
                self.give_town_gifts(owner, &letter.gifts, letter.gold);
            }
            if let Some(next) = next { self.begin_town_letter(owner, &next); }
            return;
        }
        let data = self.town_encounter(owner, scene).unwrap();
        let page = &data["dialog_tree_info"]["nodes"][&letter.page]["bulletin"];
        let choice = page["choices"].as_object().unwrap().values().nth(index as usize).unwrap();
        if let Some(next) = choice["next_node"].as_str() {
            self.post_town_page(owner, scene, next.to_string(), Some(b.id));
            return;
        }
        let edge = choice["out_edge"].clone();
        if let Some(name) = edge.as_str() {
            self.advance_town_story(owner, name, b.id);
        } else if let Some(names) = edge["out_edges"].as_array() {
            for name in names {
                self.advance_town_story(owner, name.as_str().unwrap(), b.id);
            }
        }
    }
}
