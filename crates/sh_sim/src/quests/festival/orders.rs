use sh_assets::i18n as lang;
use super::{ActiveQuest, BulletinKind, Festival, GameWorld, Progress, Stage, now, resolve_text};
use crate::quests::{QuestObjective, QuestRequirement, QuestRequirementKind, QuestReward};
use sh_assets::encounters::festival::Order;

//把回购信中承诺的数量、物品和报酬替换为本轮实际抽取结果。
fn order_text(raw: &str, needs: &[QuestRequirement], reward: &QuestReward, resources: &sh_assets::defs::ResourceCatalog) -> String {
    let mut text = resolve_text(raw);
    if let Some(QuestRequirement { kind: QuestRequirementKind::CraftedItem { label, count, .. }, .. }) = needs.first() {
        text = text.replace("[str(i18n_data.want_item)]", label).replace("[str(i18n_data.want_number)]", &count.to_string());
    }
    if let Some((key, n)) = reward.items.first() {
        let name = &resources.get(resources.find(key).unwrap()).display_name;
        text = text.replace("[str(i18n_data.reward_item)]", name).replace("[str(i18n_data.reward_number)]", &n.to_string());
    }
    text
}

impl GameWorld {
    //普通交货需要全部材料，回购商人只抽取一项并先留出备货天数。
    pub(super) fn offer_festival_order(&mut self, owner: u8, event: &Festival, state: &mut Progress, key: &str, order: &Order) {
        let id = self.alloc_entity_id();
        let days = order.return_days.map(|range| self.loot_count(range.map(u32::from)));
        let demands = if let Some(days) = days {
            state.waiting.insert(id, now(self) + 1440 * u64::from(days));
            std::slice::from_ref(&order.demands[self.next_rand_u32() as usize % order.demands.len()])
        } else { &order.demands };
        let requirements: Vec<_> = demands.iter().map(|d| {
            let count = self.loot_count(d.amount.map(u32::from));
            let ids: Vec<_> = d.items.iter().map(|uri| self.resources.find(uri).unwrap()).collect();
            let item = self.resources.get(ids[0]);
            let kind = if ids.len() == 1 {
                QuestRequirementKind::CraftedItem { key: item.uri.clone(), label: item.display_name.clone(), count }
            } else {
                let label = d.label.clone().unwrap_or_else(|| ids.iter().map(|&id|
                    self.resources.get(id).display_name.as_str()).collect::<Vec<_>>().join("i18n(sim.quests.or)"));
                QuestRequirementKind::StockGroup { items: ids, label, count }
            };
            QuestRequirement { kind, keep_items: false }
        }).collect();
        let focus_pos = state.camp.as_ref().and_then(|(_, [x, z])| self.terrain.surface_y(*x, *z)
            .map(|y| [*x as f32 + 0.5, (y + 1) as f32, *z as f32 + 0.5]));
        let deadline_hours = order.hours.filter(|_| order.return_days.is_none()).map(f32::from);
        let mut reward = QuestReward::default();
        if !order.rewards.is_empty() {
            let (uri, rolls) = &order.rewards[self.next_rand_u32() as usize % order.rewards.len()];
            let count = self.loot_count(rolls.map(u32::from));
            let item = self.resources.get(self.resources.find(uri).unwrap());
            reward.summary = format!("{} × {count}", item.display_name);
            reward.items.push((uri.clone(), count));
        }
        let mut description = order_text(&order.message, &requirements, &reward, &self.resources);
        if let Some(days) = days {
            description = description.replace("[str(i18n_data.num，_days)]", &days.to_string())
                .replace("[str(i18n_data.num_days)]", &days.to_string());
            description.push_str(&lang::message("sim.quests.yes_please_we_ll_have", &[format_args!("{days}")]));
        }
        self.add_active_quest(ActiveQuest {
            id, owner, tag: format!("{}:{key}", event.id), title: resolve_text(&order.title),
            description, speaker_name: resolve_text(&order.speaker), portrait_path: order.portrait.clone().unwrap_or_default(),
            focus_pos, objective: QuestObjective::Deliver { requirements, deadline_hours, elapsed_hours: 0.0 },
            reward, can_abandon: true, bulletin_id: None,
        });
        state.orders.insert(id, key.into());
    }

    //返程前不能交货，等待期间备齐的物品继续保留在原库存。
    pub(in crate::quests) fn awaiting_buyer(&self, owner: u8, id: u32) -> bool {
        self.town(owner).story.gm.festivals.values().any(|s| s.waiting.contains_key(&id))
    }

    //商人到访时更新原委托及公告，避免同时出现两份交货入口。
    pub(super) fn buyers_return(&mut self, event: &Festival, state: &mut Progress, minute: u64) {
        state.waiting.retain(|id, due| {
            if minute < *due { return true; }
            let Stage::Request { order } = &event.stages[&state.orders[id]] else { unreachable!() };
            let Some(q) = self.campaigns.active_quests.iter_mut().find(|q| q.id == *id) else { return false };
            if let QuestObjective::Deliver { requirements, deadline_hours, elapsed_hours } = &mut q.objective {
                *deadline_hours = order.hours.map(f32::from);
                *elapsed_hours = 0.0;
                if let Some(text) = &order.return_text {
                    q.description = order_text(text, requirements, &q.reward, &self.resources);
                }
            }
            if let Some(title) = &order.return_title { q.title = resolve_text(title); }
            if let Some(b) = self.bulletins.iter_mut().find(|b| b.quest_id == Some(*id)) {
                b.kind = BulletinKind::Quest;
                b.title.clone_from(&q.title);
                b.message.clone_from(&q.description);
                b.handled_by = Default::default();
                b.shown_to = Default::default();
            }
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
            false
        });
    }

    //只有实际完成或取消的那份委托能推进剧情。
    pub(in crate::quests) fn finish_festival_order(&mut self, owner: u8, id: u32, completed: bool) -> bool {
        let Some(key) = self.town(owner).story.gm.festivals.iter()
            .find_map(|(k, s)| s.orders.contains_key(&id).then(|| k.clone())) else { return false };
        let resources = self.resources.clone();
        let event = &resources.encounters.festivals[&key];
        let mut state = self.town_mut(owner).story.gm.festivals.remove(&key).unwrap();
        state.waiting.remove(&id);
        let stage = state.orders.remove(&id).unwrap();
        let next = match &event.stages[&stage] {
            Stage::Quest { success, failure, .. } | Stage::Request { order: Order { success, failure, .. } } =>
                if completed { success } else { failure },
            _ => unreachable!(),
        };
        self.play_festival(owner, event, &mut state, next, None);
        self.town_mut(owner).story.gm.festivals.insert(key, state);
        true
    }
}
