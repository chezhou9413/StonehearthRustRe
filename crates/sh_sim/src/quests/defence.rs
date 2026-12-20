use sh_assets::i18n as lang;
use super::{ActiveQuest, BulletinKind, GameWorld, upsert_thought};
use crate::{GameModeKind, gm::runner::Defence};
use glam::Vec3;

//时段允许跨过午夜。冷却在白天结束时，公告显示下一次可出发的时刻。
pub(super) fn next_open(now: u64, hours: Option<[u8; 2]>) -> u64 {
    let Some([lo, hi]) = hours else { return now };
    let h = (now % 24) as u8;
    let open = if lo <= hi { (lo..=hi).contains(&h) } else { h >= lo || h <= hi };
    if open { now } else { now + u64::from((24 + lo - h) % 24) }
}

impl GameWorld {
    //按城镇保管前哨与本轮敌军，地图切换时沿用同一组实体编号。
    pub fn quest_defence(&self, owner: u8, quest: &str) -> Option<&Defence> {
        self.town(owner).story.gm.defences.get(quest)
    }

    //入口交付后布置前哨。和平模式按已兑现的访客请求折算进度。
    pub(super) fn advance_defence(&mut self, owner: u8, key: &str) {
        self.set_defence(owner, key, self.game_mode == GameModeKind::Peaceful, false);
    }

    //同一条防线允许玩家在和平世界主动选择迎战。
    pub(super) fn set_defence(&mut self, owner: u8, key: &str, peaceful: bool, planning: bool) {
        let resources = self.resources.clone();
        let quest = &resources.encounters.quests[key];
        if let Some(def) = &quest.defence {
            let start = (u64::from(self.calendar.total_day()) + 1) * 24;
            let mut state = Defence { start, peaceful, due: start + u64::from(self.loot_count(def.interval_hours.map(u32::from))),
                ..Default::default() };
            state.due = next_open(state.due, def.invasion_hours);
            if !planning && let Some(placed) = self.town_mut(owner).story.gm.defences.remove(key) {
                state.markers = placed.markers;
            }
            for range in def.ranges.iter().skip(state.markers.len()) {
                let site = self.outside_town(owner, range.map(i32::from), 4, |w, p, _| {
                    (-1..=1).all(|x| (-1..=1).all(|z| w.terrain.surface_y(p.x+x, p.z+z) == Some(p.y-1)))
                }).unwrap_or_else(|| self.landing_cells(owner, [8, 20]).into_iter().find(|p|
                    state.markers.iter().all(|&prev| Vec3::from_array(prev).distance_squared(p.as_vec3()) > 25.0))
                    .unwrap_or_else(|| self.player_camp(owner).as_ivec3()));
                state.markers.push((site.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array());
            }
            if planning {
                state.start = u64::MAX;
                self.town_mut(owner).story.gm.defences.insert(key.into(), state);
                return;
            }
            let text = if peaceful { lang::message("sim.quests.start_midnight_finish_visitor_s", &[format_args!("{}", def.peaceful_points)]) }
                else { lang::message("sim.quests.we_re_alert_midnight_all", &[format_args!("{}", def.waves)]) };
            state.notice = self.push_bulletin_for(owner, BulletinKind::Info, def.title.clone(), text, None, Vec::new());
            self.bulletins[0].focus_pos = Some(state.markers[0]);
            self.town_mut(owner).story.gm.defences.insert(key.into(), state);
        } else if let Some(arrival) = &quest.arrival && arrival.defended == Some(false)
            && let Some(prev) = &arrival.after
            && let Some(state) = self.town_mut(owner).story.gm.defences.get_mut(prev) && state.peaceful {
            let def = resources.encounters.quests[prev].defence.as_ref().unwrap();
            state.cleared = state.cleared.saturating_add(def.peaceful_points).min(def.waves);
            if state.cleared == def.waves { state.markers.clear(); }
        }
    }

    //每小时更新倒计时。上一波全部离场后才启动冷却，和平模式只更新进度。
    pub(super) fn step_defences(&mut self, owner: u8, now: u64) {
        let resources = self.resources.clone();
        let mut states = std::mem::take(&mut self.town_mut(owner).story.gm.defences);
        for (key, state) in &mut states {
            let def = resources.encounters.quests[key].defence.as_ref().unwrap();
            if state.cleared >= def.waves || state.start == u64::MAX { continue; }
            let peaceful = state.peaceful;
            if !state.hostiles.is_empty() {
                state.hostiles.retain(|id| self.hostiles.iter().any(|h| h.id == *id && h.hp > 0.0));
                if state.hostiles.is_empty() {
                    state.cleared += 1;
                    state.due = now + u64::from(def.cooldown_hours) + u64::from(self.loot_count(def.interval_hours.map(u32::from)));
                    state.due = next_open(state.due, def.invasion_hours);
                    if let Some(text) = def.briefings.get(&state.cleared) {
                        self.push_bulletin_for(owner, BulletinKind::Info, def.title.clone(), text.clone(), None, Vec::new());
                    }
                    if state.cleared == def.waves { state.markers.clear(); }
                    self.rev_world_state = self.rev_world_state.wrapping_add(1);
                }
            }
            if state.hostiles.is_empty() && now >= state.due {
                state.due = next_open(now, def.invasion_hours);
            }
            if !peaceful && state.hostiles.is_empty() && now >= state.due && state.cleared < def.waves {
                let parties: Vec<_> = def.parties.iter().filter(|p| (p.cleared[0]..=p.cleared[1]).contains(&state.cleared)).collect();
                let party = parties[self.next_rand_u32() as usize % parties.len()];
                let site = state.markers[self.next_rand_u32() as usize % state.markers.len()];
                let origin = Vec3::from_array(site).floor().as_ivec3();
                for (entity, count) in &party.members {
                    for _ in 0..self.loot_count(count.map(u32::from)) {
                        let Some(cell) = self.encounter_site(owner, origin, entity) else { break };
                        self.spawn_encounter(owner, cell, entity, None);
                        state.hostiles.push(self.hostiles.last().unwrap().id);
                    }
                }
                if !state.hostiles.is_empty() {
                    let title = if state.cleared + 1 == def.waves { lang::message("sim.quests.final_duel", &[format_args!("{}", def.title)]) }
                        else { lang::message("sim.quests.i_don_t_think_so", &[format_args!("{}", def.title), format_args!("{}", state.cleared + 1)]) };
                    state.notice = self.push_bulletin_for(owner, BulletinKind::Info, title, String::new(), None, Vec::new());
                    self.bulletins[0].focus_pos = Some(site);
                }
            }
            if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == state.notice) {
                let tail = if state.cleared == def.waves { "i18n(sim.quests.guards_have_succeeded)".to_owned() }
                    else if now < state.start { lang::message("sim.quests.s_still_until_midnight_hours", &[format_args!("{}", state.start - now)]) }
                    else if peaceful { lang::message("sim.quests.each_visitor_delivers_further_wave", &[format_args!("{}", def.peaceful_points)]) }
                    else if state.hostiles.is_empty() { lang::message("sim.quests.next_wave_hours", &[format_args!("{}", state.due.saturating_sub(now))]) }
                    else { lang::message("sim.quests.we_ve_got_more_than", &[format_args!("{}", state.hostiles.len())]) };
                b.message = lang::message("sim.quests.completed_wave", &[format_args!("{}", state.cleared), format_args!("{}", def.waves), format_args!("{tail}")]);
            }
        }
        self.town_mut(owner).story.gm.defences = states;
    }

    //逾期和主动拒绝都由本次来客执行惩罚，其他城镇不受影响。
    pub(super) fn guest_trick(&mut self, q: &ActiveQuest) {
        let Some(guest) = self.resources.encounters.quests.get(&q.tag)
            .and_then(|d| d.guests.iter().find(|g| g.portrait == q.portrait_path)) else { return };
        let Some(trick) = guest.trick.clone() else { return };
        if let Some(index) = trick.effect_index {
            self.apply_guest_effect(q.owner, index);
        }
        if trick.mood != 0 {
            for citizen in self.citizens.iter_mut().filter(|c| c.owner == q.owner && c.golem.is_none()) {
                upsert_thought(citizen, &q.tag, &trick.label, i32::from(trick.mood), f32::from(trick.hours.get()));
            }
        }
        if trick.wither_percent > 0 {
            use crate::farming::FarmPlotState;
            for i in 0..self.farm_plots.len() {
                let plot = &self.farm_plots[i];
                if plot.owner != q.owner || plot.reserved_by.is_some() { continue; }
                if let FarmPlotState::Growing { crop, .. } | FarmPlotState::Mature { crop, .. } = plot.state
                    && self.loot_count([1, 100]) <= u32::from(trick.wither_percent) {
                    self.farm_plots[i].state = FarmPlotState::Withered { crop };
                    self.farm_requests[q.owner as usize] = true;
                }
            }
        }
        if trick.spoil_meat_percent > 0 { self.age_meat(q.owner, trick.spoil_meat_percent); }
        let text = trick.effect.map_or_else(|| "i18n(sim.quests.guests_didn_t_get_present)".to_owned(), |e| e.label);
        self.push_bulletin_for(q.owner, BulletinKind::Info, trick.label, text, None, Vec::new());
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
