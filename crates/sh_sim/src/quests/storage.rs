use super::{GameWorld, QuestObjective, QuestRequirementKind as Need};
use crate::storage::CarriedItem;
use glam::IVec3;
use serde::{Deserialize, Serialize};

//联机按城镇保存物资和生产偏好，其他玩家的设置不影响本城。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TownPreferences {
    //所有城镇都可选用的自动采收上限，留空时不按物品总数停工。
    pub inventory_limit: Option<u32>,
    pub use_quest_storage: bool,
    pub auto_enable_quest_storage: bool,
    pub auto_craft_recipe_dependencies: bool,
    pub update_maintain_orders: bool,
    pub auto_queue_medicine: bool,
    pub enable_auto_harvest: bool,
    pub default_pasture_collect_strays: bool,
    pub show_legendary_craft_notification: bool,
    pub show_new_title_notification: bool,
    pub auto_select_new_titles: bool,
    pub highest_renown: bool,
    pub auto_craft_killed_items: bool,
    pub issue_party_commands_when_job_disabled: bool,
    pub auto_remove_mining_zone_ladders: bool,
    pub auto_harvest_tree_stumps: bool,
    pub show_unreachable_ingredients_notification: bool,
    pub show_food_unfindable_notification: bool,
    pub water_signal_update_frequency: u8,
    pub network_data: NetworkData,
    pub merchant_notifications: crate::shop::MarketNotice,
    pub new_title_notification_threshold: u32,
    pub default_fertilizer: i8,
    pub planters: [[bool; 2]; 5],
}

//限制其他玩家附近的非关键姿态更新，指令、聊天和经营数据仍立即处理。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetworkData { Unlimited, Limited, VeryLimited }

impl Default for TownPreferences {
    //沿用 ACE 交货任务的默认启用方式。
    fn default() -> Self {
        Self {
            inventory_limit: None,
            use_quest_storage: true, auto_enable_quest_storage: true,
            auto_craft_recipe_dependencies: true,
            update_maintain_orders: false,
            auto_queue_medicine: true,
            enable_auto_harvest: false,
            default_pasture_collect_strays: true,
            show_legendary_craft_notification: true,
            show_new_title_notification: true,
            auto_select_new_titles: true,
            highest_renown: true,
            auto_craft_killed_items: true,
            issue_party_commands_when_job_disabled: true,
            auto_remove_mining_zone_ladders: true,
            auto_harvest_tree_stumps: false,
            show_unreachable_ingredients_notification: true,
            show_food_unfindable_notification: true,
            water_signal_update_frequency: 10,
            network_data: NetworkData::Limited,
            merchant_notifications: crate::shop::MarketNotice::All,
            new_title_notification_threshold: 0, default_fertilizer: 1,
            planters: [[false, false], [false, true], [true, false], [true, true], [true, true]],
        }
    }
}

impl Need {
    //将任务的计分单位折算成实际件数，金币和达标条件不进仓。
    pub(super) fn delivery_units(&self) -> Option<u32> {
        match *self {
            Self::Wood(n) | Self::Stone(n) | Self::Clay(n) | Self::Fiber(n)
            | Self::Vegetables(n) | Self::PreparedFood(n) => Some(n),
            Self::Food(n) => Some(n.div_ceil(4)),
            Self::OneOf(_) => Some(1),
            Self::CraftedItem { count, .. } | Self::StockGroup { count, .. } => Some(count),
            _ => None,
        }
    }
}

//每行单独保存已经入库的实物和账本货物，保留品质、制作者与过期时间。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct QuestStorage {
    pub owner: u8,
    pub cell: IVec3,
    pub enabled: bool,
    pub(crate) items: Vec<(usize, CarriedItem)>,
    reserve: Vec<(usize, String, u32)>,
}

impl QuestStorage {
    //同一件物资只能抵扣一个交付条件。
    pub fn count(&self, row: usize) -> u32 {
        self.items.iter().filter(|(i, _)| *i == row).count() as u32
            + self.reserve.iter().filter(|(i, _, _)| *i == row).map(|(_, _, n)| *n).sum::<u32>()
    }

    //任务窗口显示已隔离的总件数。
    pub fn total(&self) -> u32 {
        self.items.len() as u32 + self.reserve.iter().map(|(_, _, n)| *n).sum::<u32>()
    }

    //按交付行原样退回实物和账本货物，不动其他行的库存。
    fn unload(&mut self, world: &mut GameWorld, release: impl Fn(usize) -> bool) {
        for (_, item) in self.items.extract_if(.., |(row, _)| release(*row)) {
            crate::scheduler::drop_carried_for(world, self.cell, item, Some(self.owner));
        }
        for (_, key, n) in self.reserve.extract_if(.., |(row, _, _)| release(*row)) {
            world.add_reserve(self.owner, key, n);
        }
    }
}

impl GameWorld {
    //只给需要实际消耗物资的交付任务设仓。金币、达标条件和晋级试炼不预扣。
    pub(super) fn open_quest_storage(&mut self, index: usize) {
        if !self.ace_enabled() { return; }
        let quest = &self.campaigns.active_quests[index];
        let (id, owner) = (quest.id, quest.owner);
        let preferences = self.town(owner).preferences;
        if !preferences.use_quest_storage || self.campaigns.quest_storage.contains_key(&id) { return; }
        let QuestObjective::Deliver { requirements, .. } = &quest.objective else { return };
        if !requirements.iter().any(|r| !r.keep_items && r.kind.delivery_units().is_some()) { return; }
        let camp = self.player_camp(owner).floor().as_ivec3();
        let Some(cell) = self.placement_cells(camp, 2, 6).find(|p| {
            self.terrain.is_walkable(p.x, p.y, p.z) && !self.campaigns.quest_storage.values()
                .any(|d| (d.cell - *p).abs().max_element() < 2)
        }) else { return };
        self.campaigns.quest_storage.insert(id, QuestStorage {
            owner, cell, enabled: preferences.auto_enable_quest_storage, items: Vec::new(), reserve: Vec::new(),
        });
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //卸货后解除任务对这批物资的独占。
    pub(super) fn release_quest_storage(&mut self, id: u32) {
        if let Some(mut depot) = self.campaigns.quest_storage.remove(&id) {
            depot.unload(self, |_| true);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //暂停只停止收货，清空会同时暂停，防止下一拍又收回同一批货。
    pub(crate) fn toggle_quest_storage(&mut self, owner: u8, id: u32, enabled: bool, empty: bool) {
        if self.campaigns.quest_storage.get(&id).is_none_or(|d| d.owner != owner) { return; }
        let mut depot = self.campaigns.quest_storage.remove(&id).unwrap();
        depot.enabled = enabled && !empty;
        if empty { depot.unload(self, |_| true); }
        self.campaigns.quest_storage.insert(id, depot);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //库存上限独立于 ACE。解除满仓时唤醒等候的采收和捕猎任务。
    pub fn apply_town_preferences(&mut self, owner: u8, prefs: TownPreferences) {
        let town = self.town(owner);
        let old = town.preferences;
        let prefs = if self.ace_enabled() {
            if !(-1..=1).contains(&prefs.default_fertilizer) || !(1..=10).contains(&prefs.water_signal_update_frequency) { return; }
            prefs
        } else {
            TownPreferences { inventory_limit: prefs.inventory_limit, ..old }
        };
        if old == prefs { return; }
        let was_full = town.inventory_full();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        self.town_mut(owner).preferences = prefs;
        if was_full && !self.town(owner).inventory_full() {
            let i = owner as usize;
            self.farm_requests[i] = true;
            self.job_requests[i].insert(crate::JobId::Trapper);
            self.labor_requests[i].harvest += self.harvest_index.marked_indices().filter(|&index| {
                let node = &self.harvest_nodes[index];
                node.harvest_owner == Some(owner) && node.auto_harvest && !node.clear_permanently
                    && node.reserved_by.is_none() && node.ready_for_work()
            }).count();
        }
        if old.use_quest_storage == prefs.use_quest_storage { return; }
        for index in 0..self.campaigns.active_quests.len() {
            let q = &self.campaigns.active_quests[index];
            if q.owner != owner { continue; }
            if prefs.use_quest_storage { self.open_quest_storage(index); }
            else { self.release_quest_storage(q.id); }
        }
    }

    //只在装载了 ACE 数据的世界中启用相应玩法。
    pub fn ace_enabled(&self) -> bool {
        self.resources.vanilla.as_ref().is_some_and(|v| v.constants.heatmaps.is_some())
    }

    //归还自带作物的种植箱之前，先让玩家用它种齐同一委托要求的收成。
    fn needed_planters(&self, requirements: &[super::QuestRequirement], rows: &[super::RequirementProgress]) -> Vec<usize> {
        let Some(defs) = &self.crops.planters else { return Vec::new() };
        requirements.iter().enumerate().filter_map(|(i, r)| {
            let Need::CraftedItem { key, .. } = &r.kind else { return None };
            let pot = defs.pots.get(key)?;
            let product = defs.crops[pot.initial?].item;
            (pot.harvest && requirements.iter().zip(rows).any(|(other, row)| {
                !row.met && matches!(&other.kind, Need::CraftedItem { key, .. } if self.resources.find(key) == Some(product))
            })).then_some(i)
        }).collect()
    }

    //逐仓从未被占用的本城库存补货，同一拍的其他委托只能看到余货。
    pub(super) fn step_quest_storage(&mut self) {
        if self.campaigns.quest_storage.is_empty() || self.tick_count % 9 != 0 { return; }
        let ids: Vec<_> = self.campaigns.quest_storage.keys().copied().collect();
        for id in ids {
            let Some(index) = self.campaigns.active_quests.iter().position(|q| q.id == id
                && matches!(q.objective, QuestObjective::Deliver { .. })) else {
                self.release_quest_storage(id);
                continue;
            };
            let depot = self.campaigns.quest_storage.get_mut(&id).unwrap();
            let (owner, cell, enabled) = (depot.owner, depot.cell, depot.enabled);
            let expired: Vec<_> = depot.items.extract_if(.., |(_, item)| item.food.expired(self.tick_count)).collect();
            if !expired.is_empty() {
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                for (_, item) in expired { crate::scheduler::drop_carried_for(self, cell, item, Some(owner)); }
            }
            if !enabled || !self.players.iter().any(|p| p.player_id == owner && p.online) { continue; }
            //各行已备齐时无需再遍历全城库存和所有物品定义。
            let depot = &self.campaigns.quest_storage[&id];
            let quest = &self.campaigns.active_quests[index];
            let QuestObjective::Deliver { requirements, .. } = &quest.objective else { continue };
            if requirements.iter().enumerate().all(|(row, r)| r.keep_items ||
                    r.kind.delivery_units().is_none_or(|n| depot.count(row) >= n)) { continue; }
            let mut plan = self.plan_delivery(owner, quest);
            let held = self.needed_planters(requirements, &plan.rows);
            plan.items.retain(|(row, _, _)| !held.contains(row));
            plan.reserve.retain(|(row, _, _)| !held.contains(row));
            if plan.items.is_empty() && plan.reserve.is_empty() && held.iter().all(|&row| depot.count(row) == 0) { continue; }
            let mut depot = self.campaigns.quest_storage.remove(&id).unwrap();
            if !held.is_empty() { depot.unload(self, |row| held.contains(&row)); }
            for (row, kind, n) in plan.items {
                for _ in 0..n {
                    let Some(item) = self.take_owned_item(owner, kind) else { break };
                    depot.items.push((row, item));
                }
            }
            for (row, key, n) in plan.reserve {
                self.consume_reserve(owner, &key, n);
                depot.reserve.push((row, key, n));
            }
            self.campaigns.quest_storage.insert(id, depot);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }
}
