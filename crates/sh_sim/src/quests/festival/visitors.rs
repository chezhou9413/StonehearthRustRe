use super::GameWorld;
use sh_assets::encounters::festival::Arrival;

impl GameWorld {
    //按出发时的进度判断。预约成功后即使天气改变也沿用已抽到的到访时间。
    pub(super) fn can_receive_visitor(&self, owner: u8, a: &Arrival) -> bool {
        let hour = self.calendar.hour as u8;
        let town = &self.town(owner).story;
        let minutes = u64::from(self.calendar.elapsed_days.saturating_sub(town.settled_day)) * 1440
            + (self.calendar.hour * 60.0) as u64;
        if minutes < u64::from(town.gm.settled_minute) + u64::from(a.after_minutes) { return false; }
        if a.hours.is_some_and(|[lo, hi]| hour < lo || hour > hi)
            || (a.non_hard && self.game_mode == crate::GameModeKind::Hard)
            || a.exclude.as_deref().is_some_and(|k| self.kingdom_id(owner) == Some(k)) { return false; }
        if a.clear_weather || !a.forbidden_weather.is_empty() {
            let weather = self.weather_definition(self.weather);
            if (a.clear_weather && weather.bad_weather) || a.forbidden_weather.contains(&weather.uri) { return false; }
        }
        if a.group.as_deref().is_some_and(|g| self.visitor_group_busy(owner, g)) { return false; }
        if !a.jobs.is_empty() && !self.citizens.iter().any(|c| c.owner == owner && a.jobs.iter().any(|(job, level)|
            c.job_level >= *level && c.job.alias(&self.resources) == job.as_str())) { return false; }
        a.stock.as_ref().is_none_or(|key| self.count_quest_item(owner, key) > 0)
    }

    //同组的剧情预约和已经到访的委托人共用本城名额。
    pub(crate) fn visitor_group_busy(&self, owner: u8, group: &str) -> bool {
        self.has_guest_group(owner, group) || self.town(owner).story.gm.festivals.iter().any(|(key, state)| {
            state.visiting && self.resources.encounters.festivals[key].arrival.as_ref().and_then(|r| r.group.as_deref()) == Some(group)
        })
    }

    //赠礼包含多个独立抽取组，空签只跳过当前这一抽。
    pub(super) fn draw_gift<'a>(&mut self, items: &'a [String], weights: &[u16], miss: u16) -> Option<&'a str> {
        let roll = self.next_rand_u32();
        if weights.is_empty() { return Some(&items[roll as usize % items.len()]); }
        let total = miss + weights.iter().sum::<u16>();
        let mut pick = (roll % u32::from(total)) as u16;
        for (&weight, item) in weights.iter().zip(items) {
            if pick < weight { return Some(item); }
            pick -= weight;
        }
        None
    }
}
