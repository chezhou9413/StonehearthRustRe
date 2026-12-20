use sh_assets::i18n::{self as lang, ExpectText as _};
use sh_assets::i18n::resolve_text;
use super::{ActiveQuest, GameWorld, QuestObjective, QuestRequirement, QuestRequirementKind, QuestReward};

impl GameWorld {
    //按世界日历整点记下到访时刻，读档后沿用已抽取的时长。
    fn wait_mod_arrival(&mut self, owner: u8, key: &str, [lo, hi]: [u16; 2]) {
        let extra = if hi == lo { 0 } else { self.next_rand_u32() % (u32::from(hi - lo) + 1) };
        let now = u64::from(self.calendar.total_day()) * 24 + self.calendar.hour as u64;
        self.town_mut(owner).story.gm.arrivals.insert(key.into(), now + u64::from(lo) + u64::from(extra));
    }

    //出发时检查时段，抵达前核对库存和人选，避免让已失去条件的城镇接到委托。
    pub fn step_mod_arrivals(&mut self, owner: u8) {
        let resources = self.resources.clone();
        let today = self.calendar.total_day();
        let hour = self.calendar.hour as u8;
        let day = self.calendar.elapsed_days.saturating_sub(self.town(owner).story.settled_day);
        let now = u64::from(today) * 24 + u64::from(hour);
        self.finish_guest_stays(owner, None);
        self.step_defences(owner, now);
        self.step_festivals(owner, true);
        for (key, d) in &resources.encounters.quests {
            if resources.encounters.directed.contains(key) { continue; }
            let Some(a) = &d.arrival else { continue };
            if a.kingdom.as_deref().is_some_and(|id| self.kingdom_id(owner) != Some(id)) { continue; }
            if let Some(done) = a.defended {
                let prev = a.after.as_ref().unwrap();
                let Some(state) = self.town(owner).story.gm.defences.get(prev) else { continue };
                if now < state.start { continue; }
                let guard = resources.encounters.quests[prev].defence.as_ref().unwrap();
                let finished = state.cleared >= guard.waves
                    && !guard.recipes.iter().any(|r| self.can_learn_mod_recipe(owner, r));
                if finished != done { continue; }
                if !done && super::defence::next_open(now, guard.guest_hours) != now { continue; }
            }
            let due = self.town(owner).story.gm.arrivals.get(key).copied();
            if day < a.min_day || due.is_some_and(|t| now < t)
                || (a.min_worth > 0 && self.town(owner).scores.net_worth() < a.min_worth)
                || (due.is_none() && a.hours.is_some_and(|[start, end]| hour < start || hour > end))
                || a.season.is_some_and(|s| self.season as u8 != s)
                || a.group.as_deref().is_some_and(|g| self.visitor_group_busy(owner, g))
                || a.after.as_ref().is_some_and(|prev| !self.delivery_completed(owner, prev))
                || !self.delivery_available(owner, key, d)
                || matches!(self.weather, crate::WeatherKind::Thunderstorm | crate::WeatherKind::Sandstorm
                    | crate::WeatherKind::Blizzard | crate::WeatherKind::Titanstorm)
                || a.job.as_ref().is_some_and(|seat| !self.citizens.iter().any(|c| c.owner == owner
                    && Some(c.job.alias(&resources)) == seat.job.as_deref() && c.job_level >= seat.job_level))
                || (a.require_stock && d.requires.iter().any(|&(id, n)|
                    self.count_quest_item(owner, &resources.get(id).uri) < u32::from(n))) {
                continue;
            }
            if due.is_none() {
                self.wait_mod_arrival(owner, key, a.delay_hours);
                if self.town(owner).story.gm.arrivals[key] > now { continue; }
            }
            if a.after.is_none() {
                if !self.can_offer_story(owner) { continue; }
                self.town_mut(owner).story.last_story_offer_day = today;
            }
            self.begin_mod_delivery(owner, key);
        }
        self.step_trade_campaigns(owner);
    }

    //各城独立记录完成过的委托，避免读档或重复触发时再次发奖。
    pub fn delivery_completed(&self, owner: u8, key: &str) -> bool {
        self.town(owner).story.gm.deliveries.contains(key)
    }

    //同城同名委托只保留一个实例。
    fn delivery_available(&self, owner: u8, key: &str, d: &sh_assets::encounters::Quest) -> bool {
        self.players.iter().any(|p| p.player_id == owner && p.is_camp_placed)
            && self.city_tier(owner) >= d.min_tier && (d.repeatable || !self.delivery_completed(owner, key))
            && !self.campaigns.active_quests.iter().any(|q| q.owner == owner && q.tag == key)
    }

    //带到访条件的委托由城镇时钟发起，不能通过面板提前领取。
    pub fn can_start_delivery(&self, owner: u8, key: &str) -> bool {
        !self.resources.encounters.directed.contains(key)
            && self.resources.encounters.quests.get(key).is_some_and(|d| d.arrival.is_none() && self.delivery_available(owner, key, d))
    }

    //委托沿用原有公告、逐项交货、时限和奖励结算。
    pub fn start_mod_delivery(&mut self, owner: u8, key: &str) -> Option<u32> {
        self.can_start_delivery(owner, key).then(|| self.begin_mod_delivery(owner, key))
    }

    //主动邀请和按日历到访的客人使用相同的落脚点和任务进度。
    pub(super) fn begin_mod_delivery(&mut self, owner: u8, key: &str) -> u32 {
        let resources = self.resources.clone();
        let d = &resources.encounters.quests[key];
        if !d.welcome.is_empty() && self.town_mut(owner).story.gm.welcomed.insert(key.into()) {
            for &(kind, n) in &d.welcome { self.mod_supplies(owner, kind, n.into()); }
        }
        let guest = (!d.guests.is_empty()).then(|| &d.guests[self.next_rand_u32() as usize % d.guests.len()]);
        let id = self.alloc_entity_id();
        let focus_pos = self.arrive_quest_visitors(owner, id, key, d, guest);
        let mut requirements: Vec<_> = d.requires.iter().map(|&(item, count)| {
            let def = self.resources.get(item);
            QuestRequirement { keep_items: d.keep_items, kind: QuestRequirementKind::CraftedItem {
                key: def.uri.clone(), label: def.display_name.clone(), count: count.into(),
            }}
        }).collect();
        if !d.one_of.is_empty() {
            requirements.push(QuestRequirement { keep_items: d.keep_items, kind: QuestRequirementKind::OneOf(d.one_of.clone()) });
        }
        if d.wood != 0 {
            requirements.push(QuestRequirement { keep_items: d.keep_items, kind: QuestRequirementKind::Wood(d.wood.into()) });
        }
        if d.prepared_food != 0 {
            requirements.push(QuestRequirement { keep_items: d.keep_items, kind: QuestRequirementKind::PreparedFood(d.prepared_food.into()) });
        }
        for old in d.placed.into_iter().chain(d.upgrade.map(|pair| pair[0])) {
            let item = resources.get(old);
            requirements.push(QuestRequirement { keep_items: true, kind: QuestRequirementKind::Monument {
                uri: item.uri.clone(), name: item.display_name.clone(),
            }});
        }
        let mut items: Vec<_> = d.rewards.iter().map(|&(item, count)| (self.resources.get(item).uri.clone(), count.into())).collect();
        let mut rewards = Vec::new();
        if d.recruit { rewards.push("i18n(sim.quests.new_hearthlings)".into()); }
        if d.gold != 0 { rewards.push(lang::message("sim.quests.gold", &[format_args!("{}", d.gold)])); }
        for &(item, count) in &d.rewards { rewards.push(format!("{} × {count}", self.resources.get(item).display_name)); }
        if let Some(g) = guest {
            let unique = resources.find(&g.reward).expect_text("sim.quests.visitor_s_gift_verified");
            let mut gifts = Vec::new();
            if d.guest_gifts.is_empty() { gifts.push((unique, 1)); }
            for group in &d.guest_gifts {
                let n = group.items.len() + usize::from(group.include_guest);
                for _ in 0..self.loot_count(group.rolls.map(u32::from)) {
                    let slot = self.next_rand_u32() as usize % n;
                    let gift = group.items.get(slot).copied().unwrap_or(unique);
                    if let Some((_, count)) = gifts.iter_mut().find(|(id, _)| *id == gift) { *count += 1; }
                    else { gifts.push((gift, 1)); }
                }
            }
            for (id, count) in gifts {
                let item = resources.get(id);
                rewards.push(format!("{} × {count}", item.display_name));
                items.push((item.uri.clone(), count));
            }
        }
        let quest = ActiveQuest {
            id, owner, tag: key.into(), title: resolve_text(&d.title), description: resolve_text(&d.description),
            speaker_name: resolve_text(guest.map_or(&d.speaker, |g| &g.speaker)),
            portrait_path: guest.map(|g| &g.portrait).or(d.portrait.as_ref()).cloned().unwrap_or_default(), focus_pos,
            objective: QuestObjective::Deliver {
                requirements, deadline_hours: d.deadline_hours.map(f32::from), elapsed_hours: 0.0,
            },
            reward: QuestReward { gold: d.gold, items, talisman_job: None, summary: rewards.join(lang::tr("ui.common.list_separator")) },
            can_abandon: true, bulletin_id: None,
        };
        self.town_mut(owner).story.gm.arrivals.remove(key);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        let id = self.add_active_quest(quest);
        if let Some(page) = guest.and_then(|g| g.greeting.as_ref()) {
            self.greet_guest(page);
        }
        id
    }

    //收齐补给后保留委托和公告，返乡前不标记完成。
    pub(super) fn request_mod_dispatch(&mut self, index: usize) -> bool {
        let q = &mut self.campaigns.active_quests[index];
        let Some(task) = self.resources.encounters.quests.get(&q.tag).and_then(|d| d.dispatch.as_ref()) else {
            return false;
        };
        let mission = crate::ClanDispatch::Mod { quest_id: q.id, xp: task.xp };
        q.objective = QuestObjective::DispatchSelection { mission };
        q.can_abandon = false;
        let [lo, hi] = task.hours;
        let job = crate::JobId::by_alias(&self.resources, task.seat.job.as_deref().unwrap()).expect_text("sim.quests.qualified_job_assignment");
        q.description = lang::message("sim.quests.please_choose_one_above_level", &[format_args!("{}", task.seat.job_level),
            format_args!("{}", job.localized_label()),
            format_args!("{lo}"),
            format_args!("{hi}")]);
        q.reward.summary = lang::message("sim.quests.getting_back_home_just_little", &[format_args!("{}", task.xp)]);
        if let Some(b) = self.bulletins.iter_mut().find(|b| b.quest_id == Some(q.id)) {
            b.message = q.description.clone();
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        true
    }

    //处理器排入剧情队列，统一在模拟步结束时调用，不在奖励结算期间重入 DLL。
    pub(super) fn finish_mod_delivery(&mut self, owner: u8, id: u32, key: &str, completed: bool) {
        self.resolve_quest_visitors(owner, id, key, completed);
        let directed = self.finish_festival_order(owner, id, completed);
        let Some(d) = self.resources.encounters.quests.get(key) else { return };
        let next = if completed { &d.on_complete } else { &d.on_failure };
        if let Some(handler) = next { self.mod_state.stories.push((owner, handler.clone())); }
        if completed {
            if let Some([old, new]) = d.upgrade {
                let id = self.trial_monument(owner, &self.resources.get(old).uri).expect_text("sim.quests.delivery_verified_target_facilities").id;
                let f = self.furniture.iter_mut().find(|item| item.id == id).unwrap();
                let item = self.resources.get(new);
                f.sync_occupancy(&mut self.terrain, &self.resources, false);
                f.uri = item.uri.clone();
                f.blocks_walk = item.meta.furniture.as_ref().unwrap().blocks_walk;
                if item.tracked_object && f.component_id.is_none() {
                    f.component_id = std::num::NonZeroU32::new(f.id);
                }
                f.init_storage(&self.resources);
                f.sync_occupancy(&mut self.terrain, &self.resources, true);
                self.ledger.mark_dirty();
            }
            self.town_mut(owner).story.gm.deliveries.insert(key.into());
            if !directed { self.advance_defence(owner, key); }
        } else if !directed && let Some(a) = &d.arrival {
            let retry = a.retry_hours;
            self.wait_mod_arrival(owner, key, retry);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
