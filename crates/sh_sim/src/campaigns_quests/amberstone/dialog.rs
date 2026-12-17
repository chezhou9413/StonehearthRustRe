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
    gifts: Vec<(String, usize)>,
}

//原版头像使用相对于对话文件的路径。
fn portrait_path(uri: &str) -> String {
    let file = uri.rsplit('/').next().unwrap_or(uri).trim_end_matches(')');
    format!("stonehearth/data/gm/campaigns/amberstone/images/{file}")
}

impl GameWorld {
    //以原版剧情入口定位对话、物资表及阵地布局。
    pub(super) fn clan_encounter(&self, name: &str) -> Option<&Value> {
        self.resources.vanilla.as_ref()?.monsters_gm.campaigns.iter().find(|c| c.key == "amberstone")?
            .arcs.iter().flat_map(|a| &a.encounters).find(|e| e.in_edge == name).map(|e| &e.raw)
    }

    //公告翻页只沿着已确认的剧情事件前进。
    pub fn dialog_bulletin(&self, event: u32) -> Option<u32> {
        if event == crate::campaigns_step::EVT_GOBLIN_SHAKEDOWN {
            return self.campaigns.tribute.bulletin;
        }
        if let Some(id) = self.campaigns.tribute.aftermath_bulletin(event) {
            return Some(id);
        }
        if event == crate::campaigns_step::EVT_TITAN_GONG_PROMPT {
            return self.campaigns.titan.gong_page.map(|(id, _)| id);
        }
        self.campaigns.visits.dialog_bulletin(event)
            .or_else(|| self.campaigns.amberstone_progress.dialogs.iter().find(|d| d.event == event).map(|d| d.id))
            .or_else(|| self.campaigns.active_quests.iter().find(|q| match q.objective {
                super::QuestObjective::DispatchSelection { mission } => match mission {
                    ClanDispatch::Borrow(_) => event == EVT_AMBERSTONE_1,
                    ClanDispatch::Study => event == super::relations::STUDY,
                    ClanDispatch::Recipes => event == super::relations::RECIPES,
                    ClanDispatch::Workshop => event == super::relations::WORKSHOP,
                },
                _ => event == EVT_AMBERSTONE_1 && q.tag == "amberstone_delivery",
            }).and_then(|q| q.bulletin_id))
    }

    //剧情节点过期时同时撤回选项和对应的未读提醒。
    pub(crate) fn dismiss_clan_dialog(&mut self, event: u32) {
        let dialogs = &mut self.campaigns.amberstone_progress.dialogs;
        if let Some(index) = dialogs.iter().position(|d| d.event == event) {
            let id = dialogs.remove(index).id;
            if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
                b.resolved = true;
            }
        }
    }

    //氏族只与发起探索的城镇通信，不占用别的战役当天的来访名额。
    pub(super) fn clan_message(&mut self, kind: BulletinKind, title: &str, message: &str, portrait: &str,
        event: Option<u32>, choices: Vec<String>, focus: Option<[f32; 3]>) -> u32 {
        let speaker = match portrait {
            VISITOR => "旅行者",
            P_BUNNY_ENVOY => "萨沙·轻足",
            HOODED => "兜帽旅者",
            _ if portrait.ends_with("_hooded.png") => "兜帽旅者",
            _ => "琥珀石氏族",
        };
        let id = self.push_bulletin(kind, title.into(), message.into(), event, choices);
        let b = &mut self.bulletins[0];
        b.recipient = Some(0);
        b.speaker_name = Some(speaker.into());
        b.portrait_path = Some(portrait.into());
        b.focus_pos = focus;
        id
    }

    //没有后续选择的氏族消息可直接从公告列表定位到城镇中心。
    pub(crate) fn clan_note(&mut self, title: &str, message: &str, portrait: &str) {
        self.clan_message(BulletinKind::Info, title, message, portrait, None, Vec::new(), Some(self.camp_center.to_array()));
    }

    //先抽取完整回礼并保存，只有玩家在有效期内确认才在旗帜旁生成实物。
    pub(crate) fn offer_clan_gift(&mut self, event: u32, encounter: &str, title: &str, message: &str) {
        let mut gifts = self.roll_clan_loot(encounter);
        if self.campaigns.titan_gary == crate::TitanGaryStage::Defeated {
            for (key, _) in &mut gifts {
                if key == crate::campaigns_titan::SLAYER { *key = crate::campaigns_titan::MONUMENT.into(); }
            }
        }
        let Some(info) = self.clan_encounter(encounter).and_then(|e| e.get("donation_dialog_info")) else {
            log::error!("缺少琥珀石赠礼对话 {encounter}");
            return;
        };
        let expires = info["expiration_timeout"].as_str().and_then(sh_assets::vanilla::constants::parse_duration_hours);
        let portrait = if info["use_ctx_portrait"] == true {
            self.campaigns.amberstone_progress.visitor.clone()
        } else { P_BUNNY_ENVOY.into() };
        let label = if let Some(hours) = expires { format!("收下礼物（{hours:.0} 小时内）") } else { "收下礼物".into() };
        let id = self.clan_message(BulletinKind::Quest, title, message, &portrait, Some(event),
            vec![label], Some(self.camp_center.to_array()));
        let p = &mut self.campaigns.amberstone_progress;
        if event == EVT_AMBERSTONE_1 {
            self.campaigns.amberstone = State::HoodedVisitorSent;
            p.gift_expires = expires.map(|hours| self.sim_time + hours * super::HOUR);
        }
        p.dialogs.push(Dialog { event, id, encounter: encounter.into(), portrait, gifts,
            edges: vec![(false, "accept_donation".into())] });
    }

    //客户端按公告编号展示清单，避免并行来信时混用其他任务的物品。
    pub fn clan_gift_items(&self, id: u32) -> &[(String, usize)] {
        self.campaigns.amberstone_progress.dialogs.iter().find(|d| d.id == id)
            .map_or(&[], |d| d.gifts.as_slice())
    }

    //获胜前尚未领取的巨弩也随已部署的巨弩转为纪念碑。
    pub(super) fn convert_clan_slayer_gift(&mut self) {
        for d in &mut self.campaigns.amberstone_progress.dialogs {
            for (key, _) in &mut d.gifts {
                if key == crate::campaigns_titan::SLAYER { *key = crate::campaigns_titan::MONUMENT.into(); }
            }
        }
    }

    //同一对话只抽一次访客头像。对话名和起始页来自本机战役。
    pub(crate) fn begin_clan_dialog(&mut self, event: u32, encounter: &str) {
        let Some(tree) = self.clan_encounter(encounter).and_then(|e| e.get("dialog_tree_info")) else {
            log::error!("缺少琥珀石对话 {encounter}");
            return;
        };
        let page = tree["start_node"].as_str().unwrap_or_default().to_owned();
        let portraits: Vec<_> = tree["choose_ctx_portrait"].as_array().into_iter().flatten()
            .filter_map(Value::as_str).map(portrait_path).collect();
        let portrait = if tree["use_ctx_portrait"] == true && portraits.is_empty() {
            self.campaigns.amberstone_progress.visitor.clone()
        } else if portraits.is_empty() {
            if encounter.starts_with("00") { VISITOR.into() } else { P_BUNNY_ENVOY.into() }
        } else { portraits[self.next_rand_u32() as usize % portraits.len()].clone() };
        if event == EVT_AMBERSTONE_1 { self.campaigns.amberstone_progress.visitor.clone_from(&portrait); }
        let d = Dialog { event, id: 0, encounter: encounter.into(), portrait, edges: Vec::new(), gifts: Vec::new() };
        if self.clan_page(d, &page) && event == EVT_AMBERSTONE_1 {
            self.campaigns.amberstone = State::HoodedVisitorSent;
        }
    }

    //按原版选项编号绑定本地化回复和出口，和平模式只隐藏迎击追兵的选项。
    fn clan_page(&mut self, mut dialog: Dialog, page: &str) -> bool {
        let name = dialog.encounter.as_str();
        let Some(scene) = self.clan_encounter(name) else { return false };
        let b = &scene["dialog_tree_info"]["nodes"][page]["bulletin"];
        let Some(actions) = b["choices"].as_object() else {
            log::error!("琥珀石对话 {name}/{page} 没有选项");
            return false;
        };
        let (title, message, labels) = text::page(name, page, self);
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
                log::error!("缺少琥珀石对话选项 {name}/{page}/{idx}");
                return false;
            };
            choices.push((*label).to_owned());
            dialog.edges.push((next.is_some(), target.into()));
        }
        if let Some(uri) = b["portrait"].as_str().filter(|s| !s.is_empty() && *s != "$ctx") {
            dialog.portrait = portrait_path(uri);
        }
        let focus = if (233..=236).contains(&dialog.event) { self.slayer_position() } else { Some(self.camp_center) };
        dialog.id = self.clan_message(BulletinKind::Quest, title, &message, &dialog.portrait,
            Some(dialog.event), choices, focus.map(|p| p.to_array()));
        self.campaigns.amberstone_progress.dialogs.push(dialog);
        true
    }

    //只有成功翻页或结算后才移除上一页。报名时重新检查居民名额。
    pub(crate) fn answer_clan_dialog(&mut self, event: u32, choice: u8) -> bool {
        let Some(d) = self.campaigns.amberstone_progress.dialogs.iter().find(|d| d.event == event).cloned() else { return false };
        let Some((next, edge)) = d.edges.get(choice as usize).cloned() else { return false };
        let previous = d.id;
        let done = if next { self.clan_page(d, &edge) } else if edge == "accept_donation" {
            for (key, count) in d.gifts { self.clan_gift(&key, count); }
            if event == EVT_AMBERSTONE_1 {
                if d.encounter == "15_crystal_charging_outro" { self.reclaim_crystal(); }
                self.campaigns.amberstone_progress.gift_expires = None;
                self.campaigns.amberstone_progress.reputation += 1;
                self.wait_for_clan(22.0, 28.0);
            } else if event == 238 {
                self.campaigns.titan.workshop = crate::campaigns_titan::TitanWorkshop::Delivered;
            }
            true
        } else { self.clan_edge(event, &edge) };
        if done { self.campaigns.amberstone_progress.dialogs.retain(|d| d.id != previous); }
        done
    }

    //剧情出口分别交给交付、派遣、安置和战后邀请处理。
    fn clan_edge(&mut self, event: u32, edge: &str) -> bool {
        let req = self.campaigns.amberstone_progress.request;
        match edge {
            "" => {}
            "quest_finish" | "00_sighting_wait_if_you_dont_belive" | "01_strange_trading_decline_delay"
                | "23_borrow_crafter_reject" => self.decline_clan_request(),
            "add_reputation_2" => {
                self.campaigns.amberstone_progress.reputation += 2;
                self.campaigns.amberstone_progress.stage = 1;
                self.wait_for_clan(22.0, 28.0);
            }
            "11_shook_down_quest_b" => return self.accept_clan_request(Request::Bandages),
            "14_chase_scene_quest_b" => return self.accept_clan_request(Request::Rescue),
            "12_heirbloom_unlock" => {
                self.unlock_crop_for(0, "heirbloom");
                self.campaigns.amberstone_progress.heirbloom_known = true;
                self.wait_for_clan(22.0, 28.0);
            }
            "12_heirbloom_set_counter_2" => {
                self.campaigns.amberstone_progress.first_harvest = true;
                self.campaigns.amberstone_progress.reputation += 1;
                self.wait_for_clan(22.0, 28.0);
            }
            "01_strange_trading_reward_a" | "01_strange_trading_reward_b" => {
                self.plant_clan_garden(edge.ends_with("_b"));
                self.campaigns.amberstone_progress.reputation += 1;
                self.wait_for_clan(22.0, 28.0);
            }
            "20_partnership_reward" => self.clan_loot(edge),
            "40_grant_recipes_mason" => {
                let ids = self.resources.vanilla.as_ref().unwrap().amberstone.shared_recipes.clone();
                self.unlock_recipes_for(0, ids);
            }
            "add_reputation_1" => {
                self.campaigns.amberstone_progress.reputation += 1;
                self.wait_for_clan(22.0, 28.0);
            }
            "21_residents_reward_a" => self.settle_rabbit_families(),
            "30_geomancy_quest" => self.start_amberstone_dispatch(ClanDispatch::Study),
            "40_recipe_sharing_quest" => self.start_amberstone_dispatch(ClanDispatch::Recipes),
            "50_titan_weapon_quest" | "50_titan_decline_weapon_quest_delay" | "50_titan_completely_decline_delay" =>
                self.answer_clan_workshop(edge),
            "57_grant_bun_geomancer" => self.welcome_clan_settler(true),
            "58_grant_recurring_bun_citizen" if event == SETTLER => {
                if !self.can_host_clan_settler() {
                    self.clan_note("暂时无法迎接新居民", "请确认纪念碑已放置，城镇仍有空余的人口名额。", P_BUNNY_ENVOY);
                    return false;
                }
                self.welcome_clan_settler(false);
            }
            "00_sighting_quest" | "00b_sighting_quest" | "01_strange_trading_quest" | "02a_hello_friend_reward"
            | "11_shook_down_quest_a" | "12_heirbloom_quest" | "12_heirbloom_quest_2" | "14_chase_scene_spawn_a"
            | "15_crystal_charging_spawn" | "21_residents_spawn_a" => return self.accept_clan_request(req),
            _ if edge.starts_with("borrow_quest_") => return self.accept_clan_request(req),
            _ => {
                log::error!("未识别的琥珀石对话出口 {edge}");
                return false;
            }
        }
        true
    }
}
