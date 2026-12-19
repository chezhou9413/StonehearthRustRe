use std::collections::BTreeMap;

use glam::IVec3;

use super::Patrol;
use crate::ai::JobCapabilities;
use crate::nav::FailureCooldowns;
use crate::{Citizen, CitizenTask, GameWorld, PartyOrder};

//原领队仍在值勤时优先保留，否则按居民编号稳定选人。
fn select_leader(candidates: impl Iterator<Item = u32>, incumbent: Option<u32>) -> Option<u32> {
    let mut first: Option<u32> = None;
    for id in candidates {
        if incumbent == Some(id) { return Some(id); }
        first = Some(first.map_or(id, |current| current.min(id)));
    }
    first
}

impl GameWorld {
    //自由值勤和接应队友都要让位于明确指令、城镇警戒和居民当前的负担。
    pub(crate) fn free_for_duty(&self, c: &Citizen) -> bool {
        c.conversation.is_none() && !c.is_incapacitated() && c.carrying.is_none()
            && !self.campaigns.titan.snared(c.id) && !c.buffs.has(crate::buffs::BuffKind::Lightning)
            && !self.town(c.owner).town_alert && self.current_order(c).0 == PartyOrder::None
    }

    //吃饭、休息和暂停本职期间不能占着领队名额。
    pub(crate) fn available_for_patrol(&self, c: &Citizen) -> bool {
        matches!(c.task, CitizenTask::Idle | CitizenTask::PatrolDuty { .. }) && self.free_for_duty(c)
            && JobCapabilities::for_citizen(self, c).patrol
    }

    //同一小队只由领队预约路线。清理已经开始其他工作的居民留下的预约。
    pub(super) fn refresh_patrols(&mut self) {
        for player in &self.players {
            let owner = player.player_id;
            let town = &self.towns[owner as usize];
            let leaders = town.parties.each_ref().map(|party| {
                let candidates = self.citizens.iter().filter(|c| c.owner == owner && c.party == Some(party.index)
                    && self.available_for_patrol(c)).map(|c| c.id);
                select_leader(candidates, party.patrol_leader)
            });
            let town = &mut self.towns[owner as usize];
            for (party, leader) in town.parties.iter_mut().zip(leaders) {
                party.patrol_leader = leader;
            }
            town.orders.patrols.retain(|&id, _| !town.town_alert && town.work_enabled.job
                && self.citizens.iter().any(|c| c.id == id && c.owner == owner && c.work_orders.job
                    && c.party.is_none_or(|p| leaders[p as usize] == Some(id))
                    && !c.is_incapacitated() && matches!(c.task, CitizenTask::Idle | CitizenTask::PatrolDuty { .. })));
        }
    }

    //单独值勤的居民自行带路，已编队的成员等到选出领队再出发。
    fn patrol_leader(&self, c: &Citizen) -> Option<u32> {
        match c.party {
            Some(p) => self.town(c.owner).parties[p as usize].patrol_leader,
            None => Some(c.id),
        }
    }

    //途中收到新指令或领队交还路线时结束本段任务。
    pub(crate) fn patrol_active(&self, c: &Citizen, leader: u32) -> bool {
        let town = self.town(c.owner);
        c.work_orders.job && town.work_enabled.job && !town.town_alert
            && self.current_order(c).0 == PartyOrder::None && self.patrol_leader(c) == Some(leader)
            && town.orders.patrols.contains_key(&leader)
    }

    //同行者的路径失败不会取消整队预约。
    pub(crate) fn release_patrol(&mut self, index: usize, failed: bool) {
        self.finish_protection(index);
        let c = &self.citizens[index];
        if let Some(route) = self.towns[c.owner as usize].orders.patrols.remove(&c.id) && failed {
            let key = route.object.map_or_else(|| FailureCooldowns::pack_id(17, c.id), |id| FailureCooldowns::pack_id(14, id));
            self.cooldowns.mark_failed(key, self.tick_count);
        }
    }

    //抵达末个路点就登记一次访问，避免下一轮派工先把领队叫走而丢失记录。
    pub(crate) fn finish_patrol_leg(&mut self, index: usize) {
        let c = &self.citizens[index];
        let orders = &mut self.towns[c.owner as usize].orders;
        let Some(route) = orders.patrols.get_mut(&c.id) else {
            //跟随者没有个人路线，追上领队即结束这段巡逻。
            self.finish_protection(index);
            return;
        };
        if route.corners.last() != Some(&c.cell_pos()) { return; }
        route.corners.pop();
        if !route.corners.is_empty() { return; }
        if let Some(id) = route.object { orders.visited.insert(id, self.tick_count); }
        orders.patrols.remove(&c.id);
        self.finish_protection(index);
    }

    //同行者只跟随已有路线的领队，领队按访问间隔和距离选择地点。
    pub(crate) fn patrol_waypoint(&mut self, index: usize) -> Option<(u32, IVec3)> {
        let c = &self.citizens[index];
        if !self.available_for_patrol(c) { return None; }
        let (owner, id, start) = (c.owner, c.id, c.cell_pos());
        let leader = self.patrol_leader(c)?;
        if leader != id {
            self.town(owner).orders.patrols.get(&leader)?;
            let lead = self.citizens.iter().find(|l| l.id == leader && l.owner == owner)?;
            return (lead.pos.distance_squared(c.pos) > 16.0).then(|| (leader, lead.cell_pos()));
        }
        let orders = &self.towns[owner as usize].orders;
        if let Some(route) = orders.patrols.get(&id) {
            return route.corners.last().map(|&goal| (id, goal));
        }
        if let Some(party) = c.party && !orders.routes[party as usize].is_empty() {
            return self.start_ordered_patrol(owner, id, party, start);
        }
        let orders = &mut self.towns[owner as usize].orders;
        let mut bounds = BTreeMap::new();
        for zone in self.stockpile_zones.iter().filter(|z| z.owner == owner) {
            for slot in self.stockpile_slots.iter().filter(|s| s.zone_id == zone.id) {
                let b = bounds.entry(zone.id).or_insert((slot.cell, slot.cell));
                b.0 = b.0.min(slot.cell);
                b.1 = b.1.max(slot.cell);
            }
        }
        for f in self.furniture.iter().filter(|f| f.owner == owner && f.built) {
            if self.resources.find(&f.uri).is_some_and(|kind| self.resources.get(kind).meta.auto_patrol) {
                bounds.insert(f.id, (f.cell, f.cell));
            }
        }
        orders.visited.retain(|object, _| bounds.contains_key(object));
        orders.patrols.retain(|_, route| route.object.is_none_or(|object| bounds.contains_key(&object)));
        let mut candidates: Vec<_> = bounds.into_iter().filter(|(obj, _)|
            !self.cooldowns.is_cooling(FailureCooldowns::pack_id(14, *obj), self.tick_count)
                && !orders.patrols.values().any(|p| p.object == Some(*obj))).map(|(obj, (lo, hi))| {
                let elapsed = self.tick_count.saturating_sub(*orders.visited.get(&obj).unwrap_or(&0)).max(1);
                let mid = (lo + hi).as_vec3() * 0.5;
                (elapsed as f32 / (start.as_vec3().distance_squared(mid) + 256.0), obj, lo, hi)
            }).collect();
        candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, object, lo, hi) in candidates {
            let (a, b, c, d) = (lo.x - 2, hi.x + 2, lo.z - 2, hi.z + 2);
            let mut corners = Vec::new();
            for (x, z) in [(a, c), (a, d), (b, d), (b, c)] {
                if let Some(y) = self.terrain.surface_y(x, z)
                    && self.terrain.is_walkable(x, y + 1, z)
                    && self.topology.are_connected(start, IVec3::new(x, y + 1, z))
                {
                    corners.push(IVec3::new(x, y + 1, z));
                }
            }
            if corners.len() < 2 { continue; }
            let nearest = corners.iter().enumerate().min_by_key(|(_, p)| (**p - start).length_squared()).unwrap().0;
            corners.rotate_left(nearest);
            corners.reverse();
            if corners.last() == Some(&start) { corners.pop(); }
            let goal = *corners.last().unwrap();
            orders.patrols.insert(id, Patrol { object: Some(object), corners });
            return Some((id, goal));
        }
        None
    }
}
