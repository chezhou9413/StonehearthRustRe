use sh_assets::i18n::resolve_text;
use super::{ActiveQuest, GameWorld, QuestObjective, QuestRequirement, QuestRequirementKind, QuestReward};

impl GameWorld {
    //各城独立记录完成过的委托，避免读档或重复触发时再次发奖。
    pub fn delivery_completed(&self, owner: u8, key: &str) -> bool {
        self.town(owner).story.gm.deliveries.contains(key)
    }

    //同城同名委托只保留一个实例。超时或放弃允许剧情再次发起。
    pub fn can_start_delivery(&self, owner: u8, key: &str) -> bool {
        self.resources.encounters.quests.get(key).is_some_and(|d|
            self.players.iter().any(|p| p.player_id == owner && p.is_camp_placed)
            && self.city_tier(owner) >= d.min_tier && (d.repeatable || !self.delivery_completed(owner, key))
            && !self.campaigns.active_quests.iter().any(|q| q.owner == owner && q.tag == key))
    }

    //委托沿用原有公告、逐项交货、时限和奖励结算。
    pub fn start_mod_delivery(&mut self, owner: u8, key: &str) -> Option<u32> {
        if !self.can_start_delivery(owner, key) { return None; }
        let d = &self.resources.encounters.quests[key];
        let requirements = d.requires.iter().map(|&(item, count)| {
            let def = self.resources.get(item);
            QuestRequirement { keep_items: false, kind: QuestRequirementKind::CraftedItem {
                key: def.uri.clone(), label: def.display_name.clone(), count: count.into(),
            }}
        }).collect();
        let items = d.rewards.iter().map(|&(item, count)| (self.resources.get(item).uri.clone(), count.into())).collect();
        let mut rewards = Vec::new();
        if d.gold != 0 { rewards.push(format!("{} 金币", d.gold)); }
        for &(item, count) in &d.rewards { rewards.push(format!("{} × {count}", self.resources.get(item).display_name)); }
        let quest = ActiveQuest {
            id: 0, owner, tag: key.into(), title: resolve_text(&d.title), description: resolve_text(&d.description),
            speaker_name: resolve_text(&d.speaker), portrait_path: String::new(), focus_pos: None,
            objective: QuestObjective::Deliver {
                requirements, deadline_hours: d.deadline_hours.map(f32::from), elapsed_hours: 0.0,
            },
            reward: QuestReward { gold: d.gold, items, talisman_job: None, summary: rewards.join("、") },
            can_abandon: true, bulletin_id: None,
        };
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        Some(self.add_active_quest(quest))
    }

    //处理器排入剧情队列，统一在模拟步结束时调用，不在奖励结算期间重入 DLL。
    pub(super) fn finish_mod_delivery(&mut self, owner: u8, key: &str, completed: bool) {
        let Some(d) = self.resources.encounters.quests.get(key) else { return };
        let next = if completed { &d.on_complete } else { &d.on_failure };
        if let Some(handler) = next { self.mod_state.stories.push((owner, handler.clone())); }
        if completed { self.town_mut(owner).story.gm.deliveries.insert(key.into()); }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
