use sh_assets::i18n as lang;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::relations::SETTLER;
use super::{BulletinKind, ClanDispatch, EVT_AMBERSTONE_1, GameWorld, HOODED, P_BUNNY_ENVOY, Request, State, VISITOR, text};

//不同支线可以同时来信，翻页时沿用同一名来客，记录实际显示的选项顺序。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Dialog {
    pub(super) event: u32,
    id: u32,
    encounter: String,
    portrait: String,
    edges: Vec<(bool, String)>,
    gifts: Vec<crate::treasure::Gift>,
}

//头像路径相对于对话文件解析。
fn portrait_path(uri: &str) -> String {
    let file = uri.rsplit('/').next().unwrap_or(uri).trim_end_matches(')');
    format!("stonehearth/data/gm/campaigns/amberstone/images/{file}")
}

impl GameWorld {
    //以剧情入口定位对话、物资表及阵地布局。
    pub(super) fn clan_encounter(&self, name: &str) -> Option<&Value> {
        self.resources.vanilla.as_ref()?.monsters_gm.campaigns.iter().find(|c| c.key == "amberstone")?
            .arcs.iter().flat_map(|a| &a.encounters).find(|e| e.in_edge == name).map(|e| &e.raw)
    }

    //公告翻页只沿着已确认的剧情事件前进。
    pub fn dialog_bulletin(&self, owner: u8, event: u32) -> Option<u32> {
        if event == crate::campaigns_step::EVT_GOBLIN_SHAKEDOWN {
            return self.towns[owner as usize].story.tribute.bulletin;
        }
        if let Some(id) = self.towns[owner as usize].story.tribute.aftermath_bulletin(event) {
            return Some(id);
        }
        if event == crate::campaigns_step::EVT_TITAN_GONG_PROMPT {
            return self.towns[owner as usize].story.titan.gong_page.map(|(id, _)| id);
        }
        self.towns[owner as usize].story.visits.dialog_bulletin(event)
            .or_else(|| self.towns[owner as usize].story.amberstone_progress.dialogs.iter().find(|d| d.event == event).map(|d| d.id))
            .or_else(|| self.campaigns.active_quests.iter().find(|q| q.owner == owner && match q.objective {
                super::QuestObjective::DispatchSelection { mission } => match mission {
                    ClanDispatch::Borrow(_) => event == EVT_AMBERSTONE_1,
                    ClanDispatch::Study => event == super::relations::STUDY,
                    ClanDispatch::Recipes => event == super::relations::RECIPES,
                    ClanDispatch::Workshop => event == super::relations::WORKSHOP,
                    ClanDispatch::Mod { .. } => false,
                },
                _ => event == EVT_AMBERSTONE_1 && q.tag == "amberstone_delivery",
            }).and_then(|q| q.bulletin_id))
    }

    //剧情节点过期时同时撤回选项和对应的未读提醒。
    pub(crate) fn dismiss_clan_dialog(&mut self, owner: u8, event: u32) {
        let dialogs = &mut self.towns[owner as usize].story.amberstone_progress.dialogs;
        if let Some(index) = dialogs.iter().position(|d| d.event == event) {
            let id = dialogs.remove(index).id;
            if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
                b.resolved = true;
            }
        }
    }

    //氏族只与发起探索的城镇通信，不占用别的战役当天的来访名额。
    pub(super) fn clan_message(&mut self, owner: u8, kind: BulletinKind, title: &str, message: &str, portrait: &str,
        event: Option<u32>, choices: Vec<String>, focus: Option<[f32; 3]>) -> u32 {
        let speaker = match portrait {
            VISITOR => "i18n(sim.campaigns_quests.travellers)",
            P_BUNNY_ENVOY => "i18n(sim.campaigns_quests.sasha_swiftfoot)",
            HOODED => "i18n(sim.campaigns_quests.hood_traveler)",
            _ if portrait.ends_with("_hooded.png") => "i18n(sim.campaigns_quests.hood_traveler)",
            _ => "i18n(sim.campaigns_quests.amberstone_clan)",
        };
        let id = self.push_bulletin_for(owner, kind, title.into(), message.into(), event, choices);
        let b = &mut self.bulletins[0];
        b.speaker_name = Some(speaker.into());
        b.portrait_path = Some(portrait.into());
        b.focus_pos = focus;
        id
    }

    //没有后续选择的氏族消息可直接从公告列表定位到城镇中心。
    pub(crate) fn clan_note(&mut self, owner: u8, title: &str, message: &str, portrait: &str) {
        self.clan_message(owner, BulletinKind::Info, title, message, portrait, None, Vec::new(), Some(self.player_camp(owner).to_array()));
    }

    //先抽取完整回礼并保存，只有玩家在有效期内确认才在旗帜旁生成实物。
    pub(crate) fn offer_clan_gift(&mut self, owner: u8, event: u32, encounter: &str, title: &str, message: &str) {
        let mut gifts: Vec<_> = self.roll_clan_loot(encounter).into_iter()
            .map(|(key, n)| (key, n, crate::storage::ItemQuality::Normal)).collect();
        if self.titan_stage(owner) == crate::TitanGaryStage::Defeated {
            for (key, _, _) in &mut gifts {
                if key == crate::campaigns_titan::SLAYER { *key = crate::campaigns_titan::MONUMENT.into(); }
            }
        }
        let Some(info) = self.clan_encounter(encounter).and_then(|e| e.get("donation_dialog_info")) else {
            log::error!("{}", lang::trf("sim.campaigns_quests.lack_amber_stone_gift_dialogue", &[format_args!("{encounter}")]));
            return;
        };
        let expires = info["expiration_timeout"].as_str().and_then(sh_assets::vanilla::constants::parse_duration_hours);
        let portrait = if info["use_ctx_portrait"] == true {
            self.towns[owner as usize].story.amberstone_progress.visitor.clone()
        } else { P_BUNNY_ENVOY.into() };
        let label = if let Some(hours) = expires { lang::message("sim.campaigns_quests.take_present_within_hour", &[format_args!("{hours:.0}")]) } else { "i18n(sim.campaigns_quests.take_present)".into() };
        let id = self.clan_message(owner, BulletinKind::Quest, title, message, &portrait, Some(event),
            vec![label], Some(self.player_camp(owner).to_array()));
        let story = &mut self.towns[owner as usize].story;
        let p = &mut story.amberstone_progress;
        if event == EVT_AMBERSTONE_1 {
            story.amberstone = State::HoodedVisitorSent;
            p.gift_expires = expires.map(|hours| self.sim_time + hours * super::HOUR);
        }
        p.dialogs.push(Dialog { event, id, encounter: encounter.into(), portrait, gifts,
            edges: vec![(false, "accept_donation".into())] });
    }

    //客户端按公告编号展示清单，避免并行来信时混用其他任务的物品。
    pub fn clan_gift_items(&self, owner: u8, id: u32) -> &[crate::treasure::Gift] {
        self.towns[owner as usize].story.amberstone_progress.dialogs.iter().find(|d| d.id == id)
            .map_or(&[], |d| d.gifts.as_slice())
    }

    //获胜前尚未领取的巨弩也随已部署的巨弩转为纪念碑。
    pub(super) fn convert_clan_slayer_gift(&mut self, owner: u8) {
        for d in &mut self.towns[owner as usize].story.amberstone_progress.dialogs {
            for (key, _, _) in &mut d.gifts {
                if key == crate::campaigns_titan::SLAYER { *key = crate::campaigns_titan::MONUMENT.into(); }
            }
        }
    }

    //同一对话只抽一次访客头像，起始页取自战役定义。
    pub(crate) fn begin_clan_dialog(&mut self, owner: u8, event: u32, encounter: &str) {
        let Some(tree) = self.clan_encounter(encounter).and_then(|e| e.get("dialog_tree_info")) else {
            log::error!("{}", lang::trf("sim.campaigns_quests.lack_amberstone_dialogue", &[format_args!("{encounter}")]));
            return;
        };
        let page = tree["start_node"].as_str().unwrap_or_default().to_owned();
        let portraits: Vec<_> = tree["choose_ctx_portrait"].as_array().into_iter().flatten()
            .filter_map(Value::as_str).map(portrait_path).collect();
        let portrait = if tree["use_ctx_portrait"] == true && portraits.is_empty() {
            self.towns[owner as usize].story.amberstone_progress.visitor.clone()
        } else if portraits.is_empty() {
            if encounter.starts_with("00") { VISITOR.into() } else { P_BUNNY_ENVOY.into() }
        } else { portraits[self.next_rand_u32() as usize % portraits.len()].clone() };
        if event == EVT_AMBERSTONE_1 { self.towns[owner as usize].story.amberstone_progress.visitor.clone_from(&portrait); }
        let d = Dialog { event, id: 0, encounter: encounter.into(), portrait, edges: Vec::new(), gifts: Vec::new() };
        if self.clan_page(owner, d, &page) && event == EVT_AMBERSTONE_1 {
            self.towns[owner as usize].story.amberstone = State::HoodedVisitorSent;
        }
    }

    //按选项编号绑定本地化回复和出口，和平模式只隐藏迎击追兵的选项。
    fn clan_page(&mut self, owner: u8, mut dialog: Dialog, page: &str) -> bool {
        let name = dialog.encounter.as_str();
        let Some(scene) = self.clan_encounter(name) else { return false };
        let b = &scene["dialog_tree_info"]["nodes"][page]["bulletin"];
        let Some(actions) = b["choices"].as_object() else {
            log::error!("{}", lang::trf("sim.campaigns_quests.amber_stone_dialogue_options", &[format_args!("{name}"), format_args!("{page}")]));
            return false;
        };
        let (title, message, labels) = text::page(name, page, self, owner);
        let message = self.clan_profile(owner).and_then(|p| p.dialogue.get(name)?.get(page)).cloned().unwrap_or(message);
        let mut choices = Vec::new();
        let mut entries: Vec<_> = actions.iter().collect();
        entries.sort_by_key(|(key, _)| *key);
        dialog.edges.clear();
        for (idx, (_, a)) in entries.into_iter().enumerate() {
            let next = a["next_node"].as_str();
            let target = next.or_else(|| a["out_edge"].as_str())
                .or_else(|| a["out_edge"]["out_edges"][0].as_str()).unwrap_or_default();
            if target == "14_chase_scene_spawn_a" && self.game_mode == crate::GameModeKind::Peaceful { continue; }
            let Some(label) = labels.get(idx) else {
                log::error!("{}", lang::trf("sim.campaigns_quests.lack_amberstone_dialogue_options", &[format_args!("{name}"), format_args!("{page}"), format_args!("{idx}")]));
                return false;
            };
            choices.push((*label).to_owned());
            dialog.edges.push((next.is_some(), target.into()));
        }
        if let Some(uri) = b["portrait"].as_str().filter(|s| !s.is_empty() && *s != "$ctx") {
            dialog.portrait = portrait_path(uri);
        }
        let focus = if (233..=236).contains(&dialog.event) { self.slayer_position(owner) } else { Some(self.player_camp(owner)) };
        let previous = dialog.id;
        dialog.id = self.clan_message(owner, BulletinKind::Quest, title, &message, &dialog.portrait,
            Some(dialog.event), choices, focus.map(|p| p.to_array()));
        self.bulletins[0].continued_from = (previous != 0).then_some(previous);
        self.towns[owner as usize].story.amberstone_progress.dialogs.push(dialog);
        true
    }

    //只有成功翻页或结算后才移除上一页。报名时重新检查居民名额。
    pub(crate) fn answer_clan_dialog(&mut self, owner: u8, event: u32, choice: u8) -> bool {
        let Some(d) = self.towns[owner as usize].story.amberstone_progress.dialogs.iter().find(|d| d.event == event).cloned() else { return false };
        let Some((next, edge)) = d.edges.get(choice as usize).cloned() else { return false };
        let previous = d.id;
        let done = if next { self.clan_page(owner, d, &edge) } else if edge == "accept_donation" {
            self.give_town_gifts(owner, &d.gifts, 0);
            if event == EVT_AMBERSTONE_1 {
                if d.encounter == "15_crystal_charging_outro" { self.reclaim_crystal(owner); }
                self.towns[owner as usize].story.amberstone_progress.gift_expires = None;
                self.towns[owner as usize].story.amberstone_progress.reputation += 1;
                self.wait_for_clan(owner, 22.0, 28.0);
            } else if event == 238 {
                self.towns[owner as usize].story.titan.workshop = crate::campaigns_titan::TitanWorkshop::Delivered;
            }
            true
        } else { self.clan_edge(owner, event, &edge) };
        if done { self.towns[owner as usize].story.amberstone_progress.dialogs.retain(|d| d.id != previous); }
        done
    }

    //剧情出口分别交给交付、派遣、安置和战后邀请处理。
    fn clan_edge(&mut self, owner: u8, event: u32, edge: &str) -> bool {
        let req = self.towns[owner as usize].story.amberstone_progress.request;
        match edge {
            "" => {}
            "quest_finish" | "00_sighting_wait_if_you_dont_belive" | "01_strange_trading_decline_delay"
                | "23_borrow_crafter_reject" => self.decline_clan_request(owner),
            "add_reputation_2" => {
                self.towns[owner as usize].story.amberstone_progress.reputation += 2;
                self.towns[owner as usize].story.amberstone_progress.stage = 1;
                self.wait_for_clan(owner, 22.0, 28.0);
            }
            "11_shook_down_quest_b" => return self.accept_clan_request(owner, Request::Bandages),
            "14_chase_scene_quest_b" => return self.accept_clan_request(owner, Request::Rescue),
            "12_heirbloom_unlock" => {
                self.unlock_crop_for(owner, "heirbloom");
                self.towns[owner as usize].story.amberstone_progress.heirbloom_known = true;
                self.wait_for_clan(owner, 22.0, 28.0);
            }
            "12_heirbloom_set_counter_2" => {
                self.towns[owner as usize].story.amberstone_progress.first_harvest = true;
                self.towns[owner as usize].story.amberstone_progress.reputation += 1;
                self.wait_for_clan(owner, 22.0, 28.0);
            }
            "01_strange_trading_reward_a" | "01_strange_trading_reward_b" => {
                self.plant_clan_garden(owner, edge.ends_with("_b"));
                self.towns[owner as usize].story.amberstone_progress.reputation += 1;
                self.wait_for_clan(owner, 22.0, 28.0);
            }
            "20_partnership_reward" => self.clan_loot(owner, edge),
            "40_grant_recipes_mason" => {
                let ids = self.clan_recipes(owner).to_vec();
                self.unlock_recipes_for(owner, ids);
            }
            "add_reputation_1" => {
                self.towns[owner as usize].story.amberstone_progress.reputation += 1;
                self.wait_for_clan(owner, 22.0, 28.0);
            }
            "21_residents_reward_a" => self.settle_rabbit_families(owner),
            "30_geomancy_quest" => self.start_amberstone_dispatch(owner, ClanDispatch::Study),
            "40_recipe_sharing_quest" => self.start_amberstone_dispatch(owner, ClanDispatch::Recipes),
            "50_titan_weapon_quest" | "50_titan_decline_weapon_quest_delay" | "50_titan_completely_decline_delay" =>
                self.answer_clan_workshop(owner, edge),
            "57_grant_bun_geomancer" => self.welcome_clan_settler(owner, true),
            "58_grant_recurring_bun_citizen" if event == SETTLER => {
                if !self.can_host_clan_settler(owner) {
                    self.clan_note(owner, "i18n(sim.campaigns_quests.i_t_see_new_hearthlings)", "i18n(sim.campaigns_quests.please_confirm_memorial_placed_still)", P_BUNNY_ENVOY);
                    return false;
                }
                self.welcome_clan_settler(owner, false);
            }
            "00_sighting_quest" | "00b_sighting_quest" | "01_strange_trading_quest" | "02a_hello_friend_reward"
            | "11_shook_down_quest_a" | "12_heirbloom_quest" | "12_heirbloom_quest_2" | "14_chase_scene_spawn_a"
            | "15_crystal_charging_spawn" | "21_residents_spawn_a" => return self.accept_clan_request(owner, req),
            _ if edge.starts_with("borrow_quest_") => return self.accept_clan_request(owner, req),
            _ => {
                log::error!("{}", lang::trf("sim.campaigns_quests.unidentified_amberstone_dialogue_exit", &[format_args!("{edge}")]));
                return false;
            }
        }
        true
    }
}
