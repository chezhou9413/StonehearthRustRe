use crate::{GameWorld, ResourceId, buffs::BuffKind, calendar::{FIXED_TICK_DT, SIM_SECONDS_PER_HOUR, TICKS_PER_HOUR},
    campaigns_visitors::VisitorPose, storage::FoodState};
use serde::{Deserialize, Serialize};
use sh_assets::encounters::GuestEffectKind;

//空中来客的批次和落点在事件发生时抽取，读档和中途加入沿用同一场阵雨。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Shower {
    effect: u16,
    pub(super) until: u64,
    drops: Vec<Drop>,
}

//每只来客独立决定下次落脚点，跳跃中断存档仍保留两端坐标。
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Drop {
    at: u64,
    cell: [i32; 2],
    from: [i32; 2],
    jump: u64,
    next: u64,
    variant: u8,
}

const HOP_SECONDS: f32 = 0.5;

//按游戏分钟折算，从同一时刻开始的事件共享模拟时钟。
fn ticks(minutes: u32) -> u64 {
    (TICKS_PER_HOUR * u64::from(minutes)).div_ceil(60)
}

impl GameWorld {
    //只对任务所属城镇施加短期状态。再次遇到同一访客时替换旧状态。
    pub(super) fn apply_guest_effect(&mut self, owner: u8, index: u16) {
        let resources = self.resources.clone();
        let effect = &resources.encounters.guest_effects[index as usize];
        let duration = effect.minutes.map(u32::from);
        if let GuestEffectKind::Shower { models, interval, radius, height, .. } = &effect.effect {
            let mut at = self.tick_count;
            let mut shower = Shower { effect: index, until: at + ticks(self.loot_count(duration)), drops: vec![] };
            let center = self.player_camp(owner).floor().as_ivec3();
            let center = glam::IVec2::new(center.x, center.z);
            let r = i32::from(*radius);
            let mut lo = center - r;
            let mut hi = center + r;
            for point in crate::traveler::departure::territory(self, Some(owner)) {
                lo = lo.min(point);
                hi = hi.max(point);
            }
            let fall_ticks = ((f32::from(*height) / 4.905).sqrt() / FIXED_TICK_DT).ceil() as u64;
            while at < shower.until {
                let x = lo.x + self.loot_count([0, (hi.x - lo.x) as u32]) as i32;
                let z = lo.y + self.loot_count([0, (hi.y - lo.y) as u32]) as i32;
                if self.terrain.surface_y(x, z).is_some() {
                    let variant = (self.next_rand_u32() as usize % models.len()) as u8;
                    shower.drops.push(Drop { at, cell: [x, z], from: [x, z], jump: at,
                        next: at + fall_ticks, variant });
                }
                at += ticks(self.loot_count(interval.map(u32::from)));
            }
            self.town_mut(owner).story.gm.showers.push(shower);
            return;
        }
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            if c.owner != owner || c.golem.is_some() { continue; }
            let variant = match &effect.effect {
                GuestEffectKind::HairDye { .. } if c.race != crate::CitizenRace::Human => continue,
                GuestEffectKind::HairDye { colors } => (self.next_rand_u32() as usize % colors.len()) as u8,
                _ => 0,
            };
            let seconds = self.loot_count(duration) as f32 * (SIM_SECONDS_PER_HOUR / 60.0);
            let buffs = &mut self.citizens[i].buffs;
            buffs.active.retain(|b| !matches!(b.kind, BuffKind::Guest(n, _) if n == index));
            buffs.apply(BuffKind::Guest(index, variant), seconds, 0);
        }
    }

    //落地后在相邻的可走格中游荡，居民靠近时优先朝远处连跳。
    pub(crate) fn step_showers(&mut self, owner: u8) {
        let now = self.tick_count;
        let mut showers = std::mem::take(&mut self.town_mut(owner).story.gm.showers);
        showers.retain(|s| s.until > now);
        for shower in &mut showers {
            for d in shower.drops.iter_mut().take_while(|d| d.at <= now) {
                if now < d.next { continue; }
                d.next = now + u64::from(self.loot_count([1, 6])) * ticks(1);
                let [x, z] = d.cell;
                let Some(y) = self.terrain.surface_y(x, z) else { continue };
                let here = glam::Vec3::new(x as f32 + 0.5, (y + 1) as f32, z as f32 + 0.5);
                let threat = self.citizens.iter().map(|c| here - c.pos).filter(|p| p.length_squared() < 9.0)
                    .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()));
                let start = self.next_rand_u32() as usize;
                let dirs = [[1, 0], [0, 1], [-1, 0], [0, -1]];
                let target = (0..4).map(|i| dirs[(i + start) % 4]).filter(|[dx, dz]| {
                    let (a, b) = (x + dx, z + dz);
                    self.terrain.surface_y(a, b).is_some_and(|h|
                        (h - y).abs() <= 1 && self.terrain.is_walkable(a, h + 1, b))
                }).max_by_key(|[dx, dz]| threat.map_or(0, |p| ((p.x * *dx as f32 + p.z * *dz as f32) * 100.0) as i32));
                if let Some([dx, dz]) = target {
                    d.from = d.cell;
                    d.cell = [x + dx, z + dz];
                    d.jump = now;
                    if threat.is_some() { d.next = now + ticks(1); }
                }
            }
        }
        self.town_mut(owner).story.gm.showers = showers;
    }

    //地形在阵雨期间仍可开挖，落地与蹦跳以当前顶面为准，不占据可通行格。
    pub(crate) fn shower_poses(&self) -> impl Iterator<Item = (Option<u32>, VisitorPose<'_>)> {
        self.towns.iter().flat_map(|t| &t.story.gm.showers).filter(|s| self.tick_count < s.until).flat_map(move |s| {
            let GuestEffectKind::Shower { models, height, scale_percent, .. } =
                &self.resources.encounters.guest_effects[s.effect as usize].effect else { unreachable!() };
            s.drops.iter().take_while(|d| d.at <= self.tick_count).filter_map(move |d| {
                let ground = |[x, z]: [i32; 2]| self.terrain.surface_y(x, z).map(|h|
                    glam::Vec3::new(x as f32 + 0.5, (h + 1) as f32, z as f32 + 0.5));
                let from = ground(d.from)?;
                let to = ground(d.cell)?;
                let t = (self.tick_count - d.at) as f32 * FIXED_TICK_DT;
                let fall = (f32::from(*height) - 4.905 * t * t).max(0.0);
                let hop = ((self.tick_count - d.jump) as f32 * FIXED_TICK_DT / HOP_SECONDS).min(1.0);
                let mut position = from.lerp(to, hop);
                position.y += if d.from == d.cell { fall } else { 1.6 * hop * (1.0 - hop) };
                let yaw = (from.x - to.x).atan2(from.z - to.z);
                Some((None, VisitorPose { qb: &models[d.variant as usize], position: position.to_array(), outfit: None,
                    scale: f32::from(*scale_percent) / 100.0, yaw: Some(yaw), moving: fall > 0.0 || hop < 1.0, gesturing: false,
                    action: None, celebration: None, time: t }))
            })
        })
    }

    //地上和柜内的肉逐件抽取。先推进到变质阶段，再以一半概率直接腐坏。
    pub(super) fn age_meat(&mut self, owner: u8, chance: u8) {
        for i in 0..self.dropped_items.len() {
            let d = &self.dropped_items[i];
            if self.drop_owner(d) != Some(owner) { continue; }
            if let Some(expiry) = self.aged_meat_expiry(d.kind, d.food, chance) {
                self.dropped_items[i].food.expires_at = expiry;
            }
        }
        for i in 0..self.furniture.len() {
            if self.furniture[i].owner != owner { continue; }
            let Some(storage) = &mut self.furniture[i].storage else { continue };
            let mut items = std::mem::take(&mut storage.items);
            for item in &mut items {
                if let Some(expiry) = self.aged_meat_expiry(item.resource_id(), item.food, chance) {
                    item.food.expires_at = expiry;
                }
            }
            self.furniture[i].storage.as_mut().unwrap().items = items;
        }
        crate::survival_tasks::spoil_food(self);
    }

    //保质期按整点折算，永久保存和非肉类材料跳过。
    fn aged_meat_expiry(&mut self, kind: ResourceId, food: FoodState, chance: u8) -> Option<u64> {
        use sh_assets::vanilla::MaterialMask;
        if food.expires_at <= self.tick_count || !self.resources.get(kind).meta.material_mask
            .intersects(MaterialMask(MaterialMask::MEAT)) || self.loot_count([1, 100]) > u32::from(chance) { return None; }
        let rate = self.decay_per_hour();
        if let Some(trigger) = self.resources.get(kind).meta.decay.as_ref()?.trigger
            && rate > 0.0 && !food.decaying(self.tick_count, rate, trigger) && self.loot_count([1, 200]) > u32::from(chance) {
            let hours = (trigger as f32 / rate).floor() as u64;
            return Some(((self.tick_count / TICKS_PER_HOUR + hours) * TICKS_PER_HOUR).max(1));
        }
        Some(self.tick_count.max(1))
    }
}
