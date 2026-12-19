use serde_json::Value;
use super::{GameWorld, Request, EVT_AMBERSTONE_1};

impl GameWorld {
    //赠送的搬运石虫也作为实物交付，玩家可以选择部署位置。
    pub(super) fn clan_gift(&mut self, owner: u8, key: &str, count: usize) {
        let Some(id) = self.resources.find(key) else {
            log::warn!("琥珀石礼物未登记，{key}");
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

    //按原版 loot_table 逐组结算，整套发放和按权重抽取使用相同的物品数量规则。
    pub(super) fn roll_clan_loot(&mut self, encounter: &str) -> Vec<(String, usize)> {
        let Some(entries) = self.clan_encounter(encounter).and_then(|e| {
            let info = format!("{}_info", e["encounter_type"].as_str()?);
            e[info]["loot_table"]["entries"].as_object()
        }).cloned() else {
            log::error!("缺少琥珀石回礼表 {encounter}");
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
                2 => ("01_strange_trading_outro_c", "旅者留下了金片。"),
                3 => ("01_strange_trading_outro_e", "旅者留下了精力药水。"),
                _ => ("01_strange_trading_outro_f", "旅者带来了鲜花和种子。"),
            },
            Request::Heirbloom => ("12_heirbloom_outro_repeated", "氏族送来了手工制作的家居用品。"),
            Request::Relief => ("11_shook_down_outro_a", "氏族以金片感谢你提供的木门。"),
            Request::Bandages => ("11_shook_down_outro_b", "氏族以金片感谢你提供的药水。"),
            Request::Rescue | Request::Pursuit => ("14_chase_scene_reward_b", "逃亡者已经安全回到地洞。请收下追兵留下的战利品。"),
            Request::Crystal => ("15_crystal_charging_outro", "水晶已经充满。氏族准备取回基座，把这些家具留给你们。"),
            _ => unreachable!(),
        };
        self.offer_clan_gift(owner, EVT_AMBERSTONE_1, entry, "琥珀石氏族的回礼", message);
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
