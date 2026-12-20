use std::collections::{BTreeMap, VecDeque};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use sh_assets::encounters::Market;
use crate::GameWorld;

//每日只在开市时分配一次摊位。正在路上的商人及抵达间隔随城镇存档。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct MarketDay {
    expected: f32,
    scheduled: u8,
    pub(super) announced: bool,
    cooldowns: BTreeMap<String, u16>,
    day: Option<u32>,
    pending: VecDeque<(String, u32)>,
    wait: f32,
    depart: f32,
}

impl GameWorld {
    //优先招呼视线范围内的炉民，没人经过时面向摊位外侧。
    pub(crate) fn merchant_facing(&mut self, owner: u8, id: u32, pos: Vec3, stall: Vec3) -> Option<f32> {
        let focus = self.resources.encounters.market.as_ref()?.focus_percent;
        let at_stall = self.traders.iter().find(|t| t.id == id)?.stall.is_some();
        let mut look = pos - stall;
        if !at_stall || self.next_rand_u32() % 100 < u32::from(focus) {
            let mut nearby = [Vec3::ZERO; 3];
            let mut count = 0;
            let mut closest = None;
            let mut best = f32::INFINITY;
            for c in self.citizens.iter().filter(|c| c.owner == owner) {
                let distance = pos.distance_squared(c.pos);
                if distance < best {
                    best = distance;
                    closest = Some(c.pos);
                }
                if distance <= 500.0 {
                    nearby[count] = c.pos;
                    count += 1;
                    if count == 3 { break; }
                }
            }
            let target = if count == 3 { Some(nearby[self.next_rand_u32() as usize % 3]) } else { closest };
            if let Some(point) = target && self.terrain.has_line_of_sight(pos + Vec3::Y, point + Vec3::Y) {
                look = point - pos;
            } else if !at_stall { return None; }
        }
        Some(look.x.atan2(look.z))
    }

    //市集名单与客流预估共用权威端的等级、天气和交易额。
    pub fn market_outlook(&self, owner: u8) -> (f32, u8, usize) {
        let Some(market) = &self.resources.encounters.market else { return (0.0, 0, 0) };
        let clock = &self.town(owner).caravans.market;
        if clock.day == Some(self.calendar.total_day()) { (clock.expected, clock.scheduled, clock.pending.len()) }
        else { (self.expected_merchants(owner, market), 0, 0) }
    }

    //按净值和累计成交额的立方根计算客流。
    fn expected_merchants(&self, owner: u8, market: &Market) -> f32 {
        if self.city_tier(owner) < 1 || market.bad_weather.contains(&self.weather) { return 0.0; }
        let town = self.town(owner);
        let trade = &town.town_progression;
        let traded = trade.trade_spent as f32 + trade.trade_earned as f32;
        let sum = town.scores.net_worth() as f32 * f32::from(market.worth_per_mille) + traded * f32::from(market.trade_per_mille);
        let mode = f32::from(market.mode_percent[self.game_mode as usize]) / 100.0;
        (((sum / 1000.0).cbrt() + f32::from(market.adjust_per_mille) / 1000.0) * mode)
            .clamp(0.0, f32::from(market.daily_limit))
    }

    //只在开市时扫描一次摊位，将同种专用摊位和各级普通摊位分开。
    fn plan_market(&mut self, owner: u8, market: &Market, expected: f32) -> VecDeque<(String, u32)> {
        let mut pending = VecDeque::new();
        if expected == 0.0 { return pending; }
        let count = expected as usize + usize::from(self.next_rand_f32() < expected.fract());
        if count == 0 { return pending; }
        let resources = self.resources.clone();
        let merchants = &resources.encounters.merchants;
        let mut specific: BTreeMap<_, Vec<_>> = market.merchants.iter()
            .filter(|(_, m)| m.category.is_none()).filter_map(|(id, _)| Some((merchants[id].stall?, Vec::new()))).collect();
        let mut ordinary = Vec::new();
        let mut has_stalls = false;
        for f in self.furniture.iter().filter(|f| f.owner == owner && f.built && !f.should_restock) {
            let normal = market.stalls.get(&f.uri);
            let special = if normal.is_none() { resources.find(&f.uri).and_then(|id| specific.get_mut(&id)) } else { None };
            if normal.is_none() && special.is_none() || self.dismantling_fixture(f) || self.fixture_relocating(f.id) { continue; }
            has_stalls = true;
            if f.stall_cooldown_hours > 0.0 || self.traders.iter().any(|t| t.stall == Some(f.id)) { continue; }
            if let Some(&tier) = normal { ordinary.push((tier, f.id)); }
            if let Some(group) = special { group.push(f.id); }
        }
        ordinary.sort_unstable();
        if !has_stalls { ordinary.push((1, 0)); }
        let mut pool: Vec<_> = market.merchants.iter().filter_map(|(id, m)| {
            let w = self.market_weight(owner, id)?;
            let stall = if m.category.is_none() { merchants[id].stall } else { None };
            Some((id, m.tier, stall, w))
        }).collect();
        let mut choices = Vec::with_capacity(pool.len());
        //专属商队按权重竞争匹配摊位，普通商人优先使用最高等级。抽中后立即移出候选。
        while pending.len() < count && !pool.is_empty() {
            let before = pending.len();
            for exclusive in [true, false] {
                if pending.len() == count { break; }
                choices.clear();
                let mut total = 0_u64;
                for (i, &(id, min, stall, weight)) in pool.iter().enumerate() {
                    let available = match stall {
                        Some(kind) => exclusive && specific.get(&kind).is_some_and(|s| !s.is_empty()),
                        None => !exclusive && ordinary.last().is_some_and(|&(tier, _)| min <= tier)
                            && (has_stalls || merchants[id].stall.is_none()),
                    };
                    if !available { continue; }
                    total += weight;
                    choices.push((total, i));
                }
                if total == 0 { continue; }
                let roll = u64::from(self.next_rand_u32()) % total;
                let (_, i) = choices.iter().find(|(end, _)| roll < *end).unwrap();
                let (id, _, stall, _) = pool.swap_remove(*i);
                let target = match stall {
                    Some(kind) => specific.get_mut(&kind).unwrap().pop().unwrap(),
                    None => ordinary.pop().unwrap().1,
                };
                let order = self.next_rand_u32() as usize % (pending.len() + 1);
                pending.insert(order, (id.clone(), target));
            }
            if pending.len() == before { break; }
        }
        pending
    }

    //仅自动来访使用玩家的分类偏好、天气、王国和地貌过滤。主动邀请沿用各自的条件。
    pub fn market_weight(&self, owner: u8, id: &str) -> Option<u64> {
        let market = self.resources.encounters.market.as_ref()?;
        let entry = market.merchants.get(id)?;
        let merchant = &self.resources.encounters.merchants[id];
        let state = &self.town(owner).caravans;
        let kingdom = 1_u8 << (self.player_kingdom(owner) as u8);
        if state.market.cooldowns.contains_key(id) || self.city_tier(owner) < merchant.min_tier
            || entry.kingdoms & kingdom == 0 || market.bad_weather.contains(&self.weather)
            || entry.forbidden_weather.contains(&self.weather)
            || entry.forbidden_biomes.contains(&self.resources.biomes[usize::from(self.biome.slot)].id)
            || merchant.offers.is_empty() && merchant.exclusive_offers.is_empty()
            || self.traders.iter().any(|t| t.owner == owner && t.merchant.as_deref() == Some(id)) { return None; }
        let weight = u64::from(entry.weight.get());
        if let Some(category) = &entry.category {
            if market.categories.iter().any(|c| c.id == *category && c.min_tier > self.city_tier(owner)) { return None; }
            match state.preferences.priority(category) {
                super::MarketPriority::Block => None,
                super::MarketPriority::Normal => Some(weight),
                super::MarketPriority::Encourage => Some(weight * u64::from(market.encouraged_weight.get())),
            }
        } else { state.preferences.enabled(id).then_some(weight) }
    }

    //专属摊位面板显示下次抽选前还要跳过的天数。
    pub fn market_cooldown(&self, owner: u8, id: &str) -> u16 {
        self.town(owner).caravans.market.cooldowns.get(id).copied().unwrap_or_default()
    }

    //逐批入场与离场。抵达时重新检查摊位是否已被占用、拆除或搬走。
    pub(super) fn step_market(&mut self, owner: u8, hours: f32) {
        let resources = self.resources.clone();
        let market = resources.encounters.market.as_ref().unwrap();
        let now = self.calendar.hour_f32();
        let [open, close] = market.hours.map(f32::from);
        if !(open..close).contains(&now) { return; }
        let day = self.calendar.total_day();
        if self.town(owner).caravans.market.day != Some(day) {
            if now >= open + 1.0 { return; }
            let expected = self.expected_merchants(owner, market);
            let pending = self.plan_market(owner, market, expected);
            let wait = if pending.is_empty() { 0.0 } else { self.loot_count(market.visit_gap.map(u32::from)) as f32 / 60.0 };
            let queue = &mut self.town_mut(owner).caravans.market;
            //先按昨日记录选商人，再扣减冷却，确保一天的冷却确实跳过一次开市。
            queue.cooldowns.retain(|_, days| { *days -= 1; *days > 0 });
            queue.day = Some(day);
            queue.scheduled = pending.len() as u8;
            queue.expected = expected;
            queue.pending = pending;
            queue.wait = wait;
            queue.depart = 0.0;
        }
        let queue = &mut self.town_mut(owner).caravans.market;
        if queue.pending.is_empty() { return; }
        queue.wait -= hours;
        if queue.wait > 0.0 { return; }
        let (id, stall) = queue.pending.pop_front().unwrap();
        let wait = self.loot_count(market.visit_gap.map(u32::from)) as f32 / 60.0;
        let gap = self.loot_count(market.depart_gap.map(u32::from)) as f32 / 60.0;
        let queue = &mut self.town_mut(owner).caravans.market;
        queue.wait = wait;
        queue.depart += gap;
        let remaining = close - now + queue.depart;
        if self.host_merchant(owner, &id, stall, Some(remaining)).is_some() {
            let mut days = market.merchants[&id].cooldown;
            if self.town(owner).has_banner(crate::campaigns::TownBannerBuff::Cunning) {
                days = (u32::from(days) * u32::from(market.cunning_cooldown_percent)).div_ceil(100) as u16;
            }
            if days > 0 { self.town_mut(owner).caravans.market.cooldowns.insert(id, days); }
        }
    }
}
