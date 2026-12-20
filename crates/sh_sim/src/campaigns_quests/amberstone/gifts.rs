use sh_assets::i18n as lang;
use serde_json::Value;
use super::{GameWorld, Request, EVT_AMBERSTONE_1};

impl GameWorld {
    //赠送的搬运石虫也作为实物交付，玩家可以选择部署位置。
    pub(super) fn clan_gift(&mut self, owner: u8, key: &str, count: usize) {
        let Some(id) = self.resources.find(key) else {
            log::warn!("{}", lang::trf("sim.campaigns_quests.amber_s_gift_registered", &[format_args!("{key}")]));
            return;
        };
        let radius = self.resources.vanilla.as_ref().unwrap().embark.gift_radius;
        self.land_supplies(owner, radius, &[(id, count, crate::storage::ItemQuality::Normal)]);
    }

    //物资组和组内单件都可能指定固定数量或闭区间。
    fn clan_rolls(&mut self, count: &Value) -> usize {
        if let Some(n) = count.as_u64() { return n as usize; }
        let Some(lo) = count["min"].as_u64() else { return 1 };
        let hi = count["max"].as_u64().unwrap_or(lo);
        (lo + u64::from(self.next_rand_u32()) % (hi - lo + 1)) as usize
    }

    //按 loot_table 逐组结算，整套发放和按权重抽取使用相同的物品数量规则。
    pub(super) fn roll_clan_loot(&mut self, encounter: &str) -> Vec<(String, usize)> {
        let Some(entries) = self.clan_encounter(encounter).and_then(|e| {
            let info = format!("{}_info", e["encounter_type"].as_str()?);
            e[info]["loot_table"]["entries"].as_object()
        }).cloned() else {
            log::error!("{}", lang::trf("sim.campaigns_quests.lack_amberstone_returns", &[format_args!("{encounter}")]));
            return Vec::new();
        };
        self.roll_donation(&entries)
    }

    //按琥珀石回礼表指定的数量与权重合并同类物资。
    fn roll_donation(&mut self, entries: &serde_json::Map<String, Value>) -> Vec<(String, usize)> {
        let mut result = std::collections::BTreeMap::new();
        for entry in entries.values() {
            let Some(items) = entry["items"].as_object() else { continue };
            let all = entry["roll_type"] == "each_of";
            let weight = |item: &Value| item["weight"].as_u64().unwrap_or(1);
            let total: u64 = items.values().map(weight).sum();
            if total == 0 { continue; }
            for _ in 0..self.clan_rolls(&entry["num_rolls"]) {
                let mut roll = if all { 0 } else { u64::from(self.next_rand_u32()) % total };
                for item in items.values() {
                    if !all && roll >= weight(item) { roll -= weight(item); continue; }
                    if let Some(uri) = item["uri"].as_str().filter(|u| !u.is_empty()) {
                        let count = self.clan_rolls(&item["num_rolls"]);
                        *result.entry(uri.to_owned()).or_insert(0) += count;
                    }
                    if !all { break; }
                }
            }
        }
        result.into_iter().collect()
    }

    //没有确认页的剧情赠礼立即放在营地旁。
    pub(super) fn clan_loot(&mut self, owner: u8, encounter: &str) {
        for (item, count) in self.roll_clan_loot(encounter) { self.clan_gift(owner, &item, count); }
    }

    //普通委托的回礼在收到时抽取，重新打开公告不会改变清单。
    pub(super) fn clan_thanks(&mut self, owner: u8, req: Request) {
        let (entry, message) = match req {
            Request::Trade => match self.next_rand_u32() % 5 {
                n @ 0..=1 => {
                    let scene = if n == 0 { "01_strange_trading_outro_a" } else { "01_strange_trading_outro_b" };
                    return self.begin_clan_dialog(owner, EVT_AMBERSTONE_1, scene);
                }
                2 => ("01_strange_trading_outro_c", "i18n(sim.campaigns_quests.travelers_left_gold_chips)"),
                3 => ("01_strange_trading_outro_e", "i18n(sim.campaigns_quests.travelers_left_source_energy_medicine)"),
                _ => ("01_strange_trading_outro_f", "i18n(sim.campaigns_quests.travelers_bring_flowers_seeds)"),
            },
            Request::Heirbloom => ("12_heirbloom_outro_repeated", "i18n(sim.campaigns_quests.clan_brought_homemade_household_goods)"),
            Request::Relief => ("11_shook_down_outro_a", "i18n(sim.campaigns_quests.clan_thanks_gold_tablet)"),
            Request::Bandages => ("11_shook_down_outro_b", "i18n(sim.campaigns_quests.clan_thanks_tablets)"),
            Request::Rescue | Request::Pursuit => ("14_chase_scene_reward_b", "i18n(sim.campaigns_quests.escapees_have_returned_safely_cave)"),
            Request::Crystal => ("15_crystal_charging_outro", "i18n(sim.campaigns_quests.crystals_full_clans_ready_take)"),
            _ => unreachable!(),
        };
        self.offer_clan_gift(owner, EVT_AMBERSTONE_1, entry, "i18n(sim.campaigns_quests.return_amber_stone_clan)", message);
    }

    //重复的传家花赠礼只保留六个游戏小时。
    pub(super) fn expire_clan_gift(&mut self, owner: u8) {
        if self.towns[owner as usize].story.amberstone_progress.gift_expires.is_some_and(|t| self.sim_time >= t) {
            self.towns[owner as usize].story.amberstone_progress.gift_expires = None;
            self.dismiss_clan_dialog(owner, EVT_AMBERSTONE_1);
            self.wait_for_clan(owner, 22.0, 28.0);
        }
    }
}
