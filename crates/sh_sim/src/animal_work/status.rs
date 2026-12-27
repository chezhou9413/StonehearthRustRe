use glam::{IVec3, Vec3};
use std::collections::HashMap;

use super::feed_areas::FeedAreas;

use super::{Action, AnimalWork};
use crate::ai::JobCapabilities;
use crate::nav::FailureCooldowns;
use crate::work_supplies::{PickupTarget, visit_sources};
use crate::{AnimState, Citizen, CitizenTask, GameWorld, JobId, PastureZone, ResourceId};

//只把能领到整袋且能到达牲畜的货源计入这块牧场的可用数量。
#[derive(Clone, Copy, Default)]
pub struct FeedAccess {
    pub workers: usize,
    pub town_bags: u32,
    pub needs_delivery: bool,
    pub stock: u32,
    pub stock_portions: u32,
    pub reachable: u32,
    pub blocked_supply: Option<IVec3>,
    pub blocked_animal: Option<Vec3>,
    pub retry: Option<IVec3>,
}

impl PastureZone {
    //详情栏显示所有投喂点的实际剩余份数。
    pub fn feed_portions(&self) -> u32 {
        self.feed_piles.iter().map(|f| u32::from(f.servings)).sum()
    }
}

impl GameWorld {
    //每栏的散料只能在本栏消耗。把缺少的份数分别折成整袋，再合计本城同种饲料的需求。
    pub(crate) fn town_feed_bags(&self, owner: u8, feed: ResourceId) -> u32 {
        let mut fields = HashMap::new();
        for p in self.pasture_zones.iter().filter(|p| p.owner == owner) {
            let Some(def) = p.definition(&self.resources).filter(|d| d.feed_resource == Some(feed)) else { continue };
            fields.insert(p.id, (p, def.feeds[&feed].servings, Vec::new(), false));
        }
        for a in &self.livestock {
            if let Some((p, _, hungry, _)) = fields.get_mut(&a.pasture_id) && p.waiting_for_feed(a, &self.resources) {
                hungry.push(Vec3::from_array(a.pos).floor().as_ivec3());
            }
        }
        //取料预约已经从可领库存剔除，送到一半的整袋也不会再被普通搬运统计。
        for c in self.citizens.iter().filter(|c| c.owner == owner) {
            if let Some(id) = c.feed_destination() && let Some((_, _, _, delivery)) = fields.get_mut(&id) {
                *delivery = true;
            }
        }
        fields.into_values().map(|(p, per_bag, hungry, delivery)| {
            if hungry.is_empty() { return 0; }
            let bags = FeedAreas::new(p, &self.terrain).bags(&hungry, per_bag);
            bags.saturating_sub(u32::from(delivery))
        }).fold(0, u32::saturating_add)
    }

    //排除被控制、已倒地或有其他指令的居民。忙完当前工作后能接单的人仍计入。
    pub(crate) fn animal_worker_ready(&self, c: &Citizen) -> bool {
        !self.town(c.owner).town_alert && !c.is_incapacitated() && !self.campaigns.titan.snared(c.id)
            && !c.buffs.has(crate::buffs::BuffKind::Lightning) && self.current_order(c).0 == crate::PartyOrder::None
    }

    //用连通域对照取料站位和投喂目的地，面板查询不消耗派工寻路预算。
    pub fn feed_access(&self, p: &PastureZone, feed: ResourceId) -> FeedAccess {
        let mut out = FeedAccess { town_bags: self.town_feed_bags(p.owner, feed), ..FeedAccess::default() };
        let mut regions = Vec::new();
        for (i, c) in self.citizens.iter().enumerate() {
            if c.owner != p.owner || c.job != JobId::Shepherd || !self.animal_worker_ready(c)
                || !JobCapabilities::for_citizen(self, c).herd { continue; }
            out.workers += 1;
            let region = self.departure_cell(i).map_or(0, |cell| self.topology.region_of(cell));
            if region != 0 && !regions.contains(&region) { regions.push(region); }
        }
        let mut waiting = Vec::new();
        let mut feeding = None;
        for a in self.livestock.iter().filter(|a| p.waiting_for_feed(a, &self.resources)) {
            let pos = Vec3::from_array(a.pos);
            let cell = pos.floor().as_ivec3();
            if !p.feed_piles.is_empty() && feeding.get_or_insert_with(|| FeedAreas::new(p, &self.terrain)).supplied(cell) {
                continue;
            }
            out.needs_delivery = true;
            let region = self.topology.region_of(cell);
            if !waiting.contains(&region) { waiting.push(region); }
            if !regions.contains(&region) { out.blocked_animal.get_or_insert(pos); }
        }
        if !waiting.is_empty() { regions.retain(|r| waiting.contains(r)); }
        let def = p.definition(&self.resources).unwrap();
        visit_sources(self, p.owner, false, |kind, _| def.feeds.contains_key(&kind), |offer| {
            out.stock += offer.units;
            out.stock_portions += offer.units * u32::from(def.feeds[&offer.kind].servings);
            if !offer.stands(self).iter().any(|&cell| regions.contains(&self.topology.region_of(cell))) {
                out.blocked_supply.get_or_insert(offer.cell);
            } else if self.cooldowns.is_cooling(FailureCooldowns::pack_id(8, offer.id()), self.tick_count) {
                out.retry.get_or_insert(offer.cell);
            } else {
                out.reachable += offer.units;
            }
            false
        });
        out
    }
}

impl AnimalWork {
    //牧场标识不随牧羊人走出围栏而改变。
    pub fn pasture_id(self) -> u32 { self.pasture }

    //从领料任务取实际的箱柜或实物编号。
    pub fn feed_pickup(self) -> Option<(ResourceId, PickupTarget)> {
        let Action::Fetch { source, feed } = self.action else { return None; };
        Some((feed, source.target()))
    }
}

impl Citizen {
    //从预约到送达都由同一个牧场占用这一袋。
    pub fn feed_destination(&self) -> Option<u32> {
        match self.task {
            CitizenTask::AnimalWork(w) if w.fetching_feed() => Some(w.pasture),
            CitizenTask::TendPasture { pasture_id, .. } => Some(pasture_id),
            _ => None,
        }
    }

    //勘察播放完整观察动作，布设和收取在操作响应帧交接。
    pub(crate) fn patrol_seconds(&self, resources: &sh_assets::defs::ResourceCatalog, survey: bool) -> f32 {
        if survey { self.care_clips(resources).survey.end } else { self.fiddle_seconds(resources) }
    }

    //行走和等待动物归栏时不显示虚假的读条。
    pub fn animal_progress(&self, world: &GameWorld) -> Option<f32> {
        if !self.path.is_empty() { return None; }
        let rules = &world.resources.animal_work;
        let fraction = match self.task {
            CitizenTask::AnimalWork(work) => match (work.action, self.anim_state) {
                (Action::Fetch { .. }, AnimState::CarryPickup) => self.anim_time / rules.pickup_seconds,
                (Action::Shear(_) | Action::Butcher(_) | Action::Settle(_), AnimState::Fiddle) =>
                    self.anim_time / self.fiddle_seconds(&world.resources),
                (Action::Whistle(_), AnimState::Whistle)
                | (Action::Search, AnimState::LookAround) => self.anim_time / rules.action_seconds(),
                _ => return None,
            },
            CitizenTask::TendPasture { remaining, .. } => 1.0 - remaining / self.fiddle_seconds(&world.resources),
            CitizenTask::TrapPatrol { remaining, survey, .. } =>
                1.0 - remaining / self.patrol_seconds(&world.resources, survey),
            _ => return None,
        };
        Some(fraction.clamp(0.0, 1.0))
    }
}
