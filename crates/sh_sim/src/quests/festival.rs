use super::{ActiveQuest, BulletinKind, GameWorld};
use serde::{Deserialize, Serialize};
use sh_assets::encounters::festival::{Condition, Festival, Music, Page, Stage};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

mod orders;
mod search;
mod visitors;

//每座城镇分别保留谈话、等待、交货和寻物进度，联机重连不会重发赠礼。
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Progress {
    active: bool,
    offered: bool,
    returning: bool,
    lock_season: bool,
    participating: bool,
    visiting: bool,
    pending: BTreeMap<u32, String>,
    orders: BTreeMap<u32, String>,
    waiting: BTreeMap<u32, u64>,
    due: BTreeMap<String, u64>,
    counts: BTreeMap<String, u16>,
    camp: Option<(String, [i32; 2])>,
    hunt: Option<search::Search>,
}

//游戏分钟按日历换算，睡眠和倍速不影响到访间隔。
fn now(world: &GameWorld) -> u64 {
    u64::from(world.calendar.total_day()) * 1440 + (world.calendar.hour * 60.0) as u64
}

//把词典中的段落与强调转为公告支持的标记，按钮和任务说明只保留纯文本。
fn message(raw: &str, rich: bool) -> String {
    let translated = sh_assets::i18n::resolve_text(raw);
    if !translated.contains('<') { return translated; }
    let mut out = String::with_capacity(translated.len());
    let mut rest = translated.as_str();
    let mut bold = false;
    while let Some((text, tag)) = rest.split_once('<') {
        out.push_str(text);
        let Some((style, tail)) = tag.split_once('>') else { out.push('<'); out.push_str(tag); rest = ""; break };
        rest = tail;
        match style {
            "br" | "br/" | "br /" => out.push('\n'),
            "p" => out.push_str("\n\n"),
            "span class='minor'" | "span class='major'" | "strong" if rich && !bold => {
                bold = true;
                out.push_str("<strong>");
            }
            "/span" | "/strong" if bold => {
                bold = false;
                out.push_str("</strong>");
            }
            _ => {}
        }
    }
    out.push_str(rest);
    if bold { out.push_str("</strong>"); }
    out
}

//标题、按钮和纯文本窗口共用同一词典。
fn resolve_text(raw: &str) -> String { message(raw, false) }

impl GameWorld {
    //按分支查询仍可应答的来信，允许多条剧情在同一城镇同时进行。
    pub fn festival_prompt(&self, owner: u8, festival: &str, page: &str) -> Option<u32> {
        self.town(owner).story.gm.festivals.get(festival)?.pending.iter()
            .find_map(|(&id, current)| (current == page).then_some(id))
    }

    //季节锁定只延迟自然换季，最后一个庆典结束后恢复当前日期的季节。
    pub(crate) fn festival_weather_locked(&self) -> bool {
        self.towns.iter().any(|t| t.story.gm.festivals.values().any(|s| s.lock_season))
    }

    //只让本城已接受的节庆切换音乐。昼夜曲让位给战斗、庆典和乐器。
    pub fn festival_music(&self, owner: u8, night: bool) -> Option<(usize, Music)> {
        let gm = &self.town(owner).story.gm;
        self.resources.encounters.festivals.values().enumerate().filter_map(|(n, event)| {
            let state = gm.festivals.get(&event.id)?;
            if !state.participating { return None; }
            let cue = if let Some(guard) = &event.defence && let Some(d) = gm.defences.get(guard)
                && !d.hostiles.is_empty() {
                let goal = self.resources.encounters.quests[guard].defence.as_ref().unwrap().waves;
                if d.cleared + 1 == goal { Music::Boss } else { Music::Invasion }
            } else if self.town_celebrating(owner) { Music::Celebration }
            else if state.hunt.is_some() { Music::EggHunt }
            else if night { Music::Night } else { Music::Day };
            event.music.contains_key(&cue).then_some((n, cue))
        }).max_by_key(|&(_, cue)| cue)
    }

    //返回本王国在这批卷轴中能学习的配方。
    fn festival_recipes<'a>(&'a self, owner: u8, event: &Festival) -> impl Iterator<Item = &'a String> {
        event.scroll.as_deref().and_then(|uri| self.resources.find(uri))
            .into_iter().flat_map(|scroll| self.resources.encounters.scrolls[&scroll].iter().flatten())
            .filter(move |id| self.learnable_recipe_job(owner, id).is_some())
    }

    //图纸收集情况决定首次、回访和集齐后能进入的剧情分支。
    fn festival_entry<'a>(&self, owner: u8, event: &'a Festival) -> Option<(&'a String, bool)> {
        let mut known = false;
        let mut full = event.scroll.is_some();
        for recipe in self.festival_recipes(owner, event) {
            if self.can_learn_mod_recipe(owner, recipe) { full = false; } else { known = true; }
            if known && !full { break; }
        }
        let key = if full { event.repeat.as_ref()? } else if known { event.returning.as_ref()? } else { &event.first };
        Some((key, known))
    }

    //手动邀请沿用季节、城镇等级、作物和每季一次的限制。
    fn manual_entry<'a>(&self, owner: u8, event: &'a Festival) -> Option<(&'a String, bool)> {
        if !event.manual || event.season != Some(self.season) || self.city_tier(owner) < event.tier
            || event.crop.as_ref().is_some_and(|key| !self.crop_known(owner, key))
            || self.town(owner).story.gm.festivals.get(&event.id).is_some_and(|s| s.offered || s.active) { return None; }
        self.festival_entry(owner, event)
    }

    //面板读取本城是否可以发出邀请。
    pub fn can_invite_festival(&self, owner: u8, key: &str) -> bool {
        self.resources.encounters.festivals.get(key).and_then(|event| self.manual_entry(owner, event)).is_some()
    }

    //房主执行前再次检查，避免同一帧内重复发放。
    pub fn invite_festival(&mut self, owner: u8, key: &str) -> bool {
        let resources = self.resources.clone();
        let Some(event) = resources.encounters.festivals.get(key) else { return false };
        let Some((start, returning)) = self.manual_entry(owner, event) else { return false };
        let mut state = Progress { active: true, offered: true, returning, ..Default::default() };
        self.play_festival(owner, event, &mut state, std::slice::from_ref(start), None);
        self.town_mut(owner).story.gm.festivals.insert(key.into(), state);
        true
    }

    //只对正在等待的分支重新检查条件，离季后允许下一季再次邀请。
    pub(crate) fn step_festivals(&mut self, owner: u8, hourly: bool) {
        if self.resources.encounters.festivals.is_empty() { return; }
        let resources = self.resources.clone();
        let minute = now(self);
        for (id, event) in &resources.encounters.festivals {
            let in_season = event.season.is_none_or(|season| self.season == season);
            if let Some(s) = self.town(owner).story.gm.festivals.get(id) {
                if s.active && s.hunt.is_none() && s.waiting.values().chain(s.due.values()).all(|&at| at > minute) { continue; }
                if !s.active && (s.offered == in_season || event.manual && in_season) { continue; }
            } else if !in_season || event.manual { continue; }
            if let Some(arrival) = &event.arrival && !self.town(owner).story.gm.festivals.contains_key(id)
                && (!hourly || self.city_tier(owner) < event.tier || !self.can_receive_visitor(owner, arrival)) { continue; }
            let mut state = self.town_mut(owner).story.gm.festivals.remove(id).unwrap_or_default();
            if !in_season { state.offered = false; }
            let mut run = Vec::new();
            if !state.active && !state.offered && in_season && self.city_tier(owner) >= event.tier
                && event.crop.as_ref().is_none_or(|key| self.crop_known(owner, key)) {
                state = Progress { offered: true, visiting: event.arrival.is_some(), ..Default::default() };
                if let Some((key, returning)) = self.festival_entry(owner, event) {
                    state.active = true;
                    state.returning = returning;
                    run.push(key.clone());
                }
            }
            if state.active {
                if !state.waiting.is_empty() { self.buyers_return(event, &mut state, minute); }
                state.due.retain(|key, time| {
                    if *time > minute { return true; }
                    run.push(key.clone());
                    false
                });
                if let Some(hunt) = &mut state.hunt && minute < hunt.end {
                    self.step_search(owner, event, hunt, minute);
                }
                if state.hunt.as_ref().is_some_and(|h| minute >= h.end || h.items.is_empty()) {
                    run.push(self.finish_search(owner, event, &mut state));
                }
                self.play_festival(owner, event, &mut state, &run, None);
            }
            self.town_mut(owner).story.gm.festivals.insert(id.clone(), state);
        }
    }

    //剧情控制、卷轴和职业门槛沿用当前城镇的状态。
    fn festival_condition(&self, owner: u8, event: &Festival, state: &Progress, test: &Condition) -> bool {
        match test {
            Condition::Returning => state.returning,
            Condition::Peaceful => self.game_mode == crate::GameModeKind::Peaceful,
            Condition::Finished => !self.festival_recipes(owner, event).any(|k| self.can_learn_mod_recipe(owner, k)),
            Condition::Job { alias, level } => self.citizens.iter().any(|c| c.owner == owner
                && c.job.alias(&self.resources) == alias.as_str() && c.job_level >= *level),
            Condition::Unlearned { recipes } => !recipes.iter().any(|recipe| self.town(owner).unlocked_recipes.contains(recipe)),
            Condition::Count { flag, minimum } => state.counts.get(flag).is_some_and(|n| n >= minimum),
            Condition::Crop { key } => self.crop_known(owner, key),
        }
    }

    //同一条边可同时开启对话、计时与委托，答复后只走被选中的分支。
    fn play_festival(&mut self, owner: u8, event: &Festival, state: &mut Progress, edges: &[String], previous: Option<u32>) {
        if edges.is_empty() { return; }
        let minute = now(self);
        let mut run = VecDeque::from_iter(edges.iter());
        let mut fired = BTreeSet::new();
        while let Some(key) = run.pop_front() {
            if !fired.insert(key) { continue; }
            let next = match &event.stages[key] {
                Stage::Dialog { page } => {
                    let id = self.festival_page(owner, page, previous);
                    if state.visiting { self.bind_guest_notice(owner, &event.id, id); }
                    state.pending.insert(id, key.clone());
                    continue;
                }
                Stage::Wait { minutes, next } => {
                    let at = minute + u64::from(self.loot_count(minutes.map(u32::from)));
                    for stage in next { state.due.insert(stage.clone(), at); }
                    continue;
                }
                Stage::Branch { test, yes, no } => {
                    run.push_back(if self.festival_condition(owner, event, state, test) { yes } else { no });
                    continue;
                }
                Stage::Draw { options, filters } => {
                    let pool: Vec<_> = options.iter().filter(|name| !filters.get(*name).is_some_and(|conditions|
                        conditions.iter().any(|test| self.festival_condition(owner, event, state, test)))).collect();
                    run.push_back(pool[self.next_rand_u32() as usize % pool.len()]);
                    continue;
                }
                Stage::Quest { key: quest, .. } => {
                    state.participating = true;
                    let id = self.begin_mod_delivery(owner, quest);
                    state.orders.insert(id, key.clone());
                    continue;
                }
                Stage::Request { order } => {
                    state.participating = true;
                    self.offer_festival_order(owner, event, state, key, order);
                    continue;
                }
                Stage::Gift { items, rolls, next, weights, miss } => {
                    for _ in 0..self.loot_count(rolls.map(u32::from)) {
                        let Some(item) = self.draw_gift(items, weights, *miss) else { continue };
                        self.mod_supplies(owner, self.resources.find(item).unwrap(), 1);
                    }
                    next
                }
                Stage::Unlock { recipes, next } => {
                    self.unlock_recipes_for(owner, recipes.iter().cloned());
                    next
                }
                Stage::Regional { recipes } => {
                    let biome = &self.resources.biomes[usize::from(self.biome.slot)].id;
                    if let Some(keys) = recipes.get(biome) { self.unlock_recipes_for(owner, keys.iter().cloned()); }
                    *state = Progress { offered: true, ..Default::default() };
                    break;
                }
                Stage::Visit { model, next } => {
                    let group = event.arrival.as_ref().unwrap().group.as_deref().unwrap();
                    self.welcome_guest(owner, &event.id, group, model);
                    next
                }
                Stage::Dismiss { next } => {
                    self.finish_guest_stays(owner, Some(&event.id));
                    self.bulletins.retain(|b| !state.pending.contains_key(&b.id));
                    state.pending.clear();
                    state.visiting = false;
                    state.camp = None;
                    next
                }
                Stage::Guard { key, peaceful, planning, next } => {
                    self.set_defence(owner, key, *peaceful, *planning);
                    next
                }
                Stage::Victory { key: guard, waves, all_recipes, next } => {
                    if self.quest_defence(owner, guard).is_none_or(|d| d.cleared < *waves)
                        || (*all_recipes && !self.festival_condition(owner, event, state, &Condition::Finished)) {
                        state.due.insert(key.clone(), minute + 1);
                        continue;
                    }
                    next
                }
                Stage::Search { hunt } => {
                    self.begin_search(owner, state, key, hunt);
                    continue;
                }
                Stage::Weather => {
                    state.lock_season = true;
                    self.set_season(event.season.unwrap());
                    continue;
                }
                Stage::Camp { distance, next, .. } => {
                    let p = self.outside_town(owner, distance.map(i32::from), 4, |_, _, _| true)
                        .unwrap_or_else(|| self.player_camp(owner).floor().as_ivec3());
                    state.camp = Some((key.clone(), [p.x, p.z]));
                    next
                }
                Stage::Depart => { state.camp = None; continue; }
                Stage::Celebrate { ceremony, next } => {
                    self.start_festival_party(owner, ceremony);
                    next
                }
                Stage::Count { flag, next } => {
                    let n = state.counts.entry(flag.clone()).or_default();
                    *n = n.saturating_add(1);
                    next
                }
                Stage::Close => {
                    if state.visiting { self.finish_guest_stays(owner, Some(&event.id)); }
                    if state.lock_season && !self.festival_weather_locked() {
                        self.set_season(crate::calendar::season_for_day_in_year(self.calendar.day_in_year, self.season_starts()));
                    }
                    self.bulletins.retain(|b| !state.pending.contains_key(&b.id));
                    *state = Progress { offered: true, ..Default::default() };
                    break;
                }
            };
            run.extend(next);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //沿用城镇公告的头像、说话人和连续对话窗口。
    fn festival_page(&mut self, owner: u8, page: &Page, previous: Option<u32>) -> u32 {
        let choices = page.choices.iter().map(|(text, _)| resolve_text(text)).collect();
        let id = self.push_bulletin_for(owner, BulletinKind::Quest, resolve_text(&page.title),
            message(&page.message, true), None, choices);
        let b = &mut self.bulletins[0];
        b.portrait_path.clone_from(&page.portrait);
        b.speaker_name = Some(resolve_text(&page.speaker));
        b.continued_from = previous;
        if let Some(n) = page.focus {
            let pos = self.town(owner).story.gm.defences.values().find_map(|d| d.markers.get(n).copied());
            self.bulletins[0].focus_pos = pos;
        }
        id
    }

    //选糖果时立即按库存交货，缺糖或主动拒绝都执行同一位访客的恶作剧。
    pub(crate) fn reply_festival(&mut self, owner: u8, id: u32, choice: u8) -> bool {
        let resources = self.resources.clone();
        if let Some(q) = self.campaigns.active_quests.iter().find(|q| q.owner == owner && q.bulletin_id == Some(id))
            && resources.encounters.quests.get(&q.tag).is_some_and(|d| d.guests.iter().any(|g| g.greeting.is_some())) {
            let qid = q.id;
            if choice != 0 || !self.complete_active_quest(owner, qid) { self.abandon_active_quest(owner, qid); }
            return true;
        }
        let Some((event, _)) = resources.encounters.festivals.iter().find(|(key, _)|
            self.town(owner).story.gm.festivals.get(*key).is_some_and(|s| s.pending.contains_key(&id))) else { return false };
        let mut state = self.town_mut(owner).story.gm.festivals.remove(event).unwrap();
        let stage = state.pending.remove(&id).unwrap();
        let def = &resources.encounters.festivals[event];
        let Stage::Dialog { page } = &def.stages[&stage] else { unreachable!() };
        self.play_festival(owner, def, &mut state, &page.choices[choice as usize].1, Some(id));
        self.town_mut(owner).story.gm.festivals.insert(event.clone(), state);
        true
    }

    //先展示本次来客的问候及选择，时限仍由委托控制。
    pub(super) fn greet_guest(&mut self, page: &Page) {
        let b = &mut self.bulletins[0];
        b.title = resolve_text(&page.title);
        b.message = message(&page.message, true);
        b.speaker_name = Some(resolve_text(&page.speaker));
        b.portrait_path.clone_from(&page.portrait);
        b.choices = page.choices.iter().map(|(text, _)| resolve_text(text)).collect();
    }

    //收糖后的对话只出现一次，实物奖励由委托账本发放。
    pub(super) fn thank_guest(&mut self, q: &ActiveQuest) {
        let resources = self.resources.clone();
        if let Some(page) = resources.encounters.quests.get(&q.tag)
            .and_then(|d| d.guests.iter().find(|g| g.portrait == q.portrait_path)).and_then(|g| g.thanks.as_ref()) {
            self.festival_page(q.owner, page, q.bulletin_id);
        }
    }
}
