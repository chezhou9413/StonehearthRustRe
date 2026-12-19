use super::Patrol;
use crate::{GameWorld, PARTY_COUNT, nav::FailureCooldowns};
use glam::IVec3;
use serde::{Deserialize, Serialize};

//地面路点保存脚下坐标，实体路点保存旗帜编号，避免将阻挡寻路的旗帜中心当落脚点。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Waypoint {
    Cell(IVec3),
    Furniture(u32),
}

//小队路线独立于临时队令，警戒解除后仍可继续值勤。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PatrolRoute(Vec<Waypoint>);

impl PatrolRoute {
    //空路线恢复原版仓库和设施巡逻。
    pub(super) fn is_empty(&self) -> bool { self.0.is_empty() }
}

impl GameWorld {
    //权威端只接受本城已建旗帜和地图内的可行走格，拒绝单点与相邻重复点。
    pub fn parse_patrol_route(&self, owner: u8, party: usize, text: &str) -> Option<PatrolRoute> {
        if owner as usize >= self.towns.len() || party >= PARTY_COUNT || text.len() > 4096 { return None; }
        let route: PatrolRoute = serde_json::from_str(text).ok()?;
        if route.is_empty() { return Some(route); }
        if !(2..=64).contains(&route.0.len()) || route.0.windows(2).any(|pair| pair[0] == pair[1]) {
            return None;
        }
        for point in &route.0 {
            match *point {
                Waypoint::Cell(p) => {
                    if !self.terrain.in_bounds(p.x, p.y, p.z) || !self.terrain.is_walkable(p.x, p.y, p.z) { return None; }
                }
                Waypoint::Furniture(id) => { self.patrol_flag(owner, id)?; }
            }
        }
        Some(route)
    }

    //旗帜进入收起、搬迁或拆除流程后不能再指派。
    fn patrol_flag(&self, owner: u8, id: u32) -> Option<&crate::PlacedFurniture> {
        self.furniture.iter().find(|f| f.id == id && f.owner == owner && f.built && !f.should_restock
            && !self.dismantling_fixture(f) && !self.fixture_relocating(id))
    }

    //提交新路线时取消旧的值勤预约。明确的攻击、集合等命令优先。
    pub fn set_patrol_route(&mut self, owner: u8, party: usize, route: PatrolRoute) {
        let town = &mut self.towns[owner as usize];
        town.orders.routes[party] = route;
        if let Some(id) = town.parties[party].patrol_leader {
            town.orders.patrols.remove(&id);
            self.cooldowns.forget(FailureCooldowns::pack_id(17, id));
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //删除旗帜时整条路线失效，避免绕过被删的检查点或引用新实体。
    pub(crate) fn remove_patrol_flag(&mut self, owner: u8, id: u32) {
        for slot in 0..PARTY_COUNT {
            if self.town(owner).orders.routes[slot].0.contains(&Waypoint::Furniture(id)) {
                self.set_patrol_route(owner, slot, PatrolRoute::default());
            }
        }
    }

    //读取小队原始路点数，领队更替和临时命令不改变该值。
    pub fn patrol_point_count(&self, owner: u8, party: usize) -> usize {
        self.town(owner).orders.routes[party].0.len()
    }

    //地图预览显示旗帜位置，实际路径使用领队可达的相邻站位。
    pub fn patrol_point(&self, owner: u8, party: usize, index: usize) -> Option<(IVec3, Option<u32>)> {
        match *self.town(owner).orders.routes[party].0.get(index)? {
            Waypoint::Cell(p) => Some((p, None)),
            Waypoint::Furniture(id) => Some((self.furniture.iter().find(|f| f.owner == owner && f.id == id)?.cell, Some(id))),
        }
    }

    //每轮只解析一次全队路线。旗帜站位等距时按坐标确定顺序。
    fn patrol_stops(&self, owner: u8, party: u8, start: IVec3) -> Option<Vec<IVec3>> {
        let points = &self.town(owner).orders.routes[party as usize].0;
        let mut stops = Vec::with_capacity(points.len());
        let mut prev = start;
        for point in points {
            let next = match *point {
                Waypoint::Cell(p) => {
                    if !self.terrain.is_walkable(p.x, p.y, p.z) || !self.topology.are_connected(prev, p) { return None; }
                    p
                }
                Waypoint::Furniture(id) => self.installation_stands(self.patrol_flag(owner, id)?)
                    .into_iter().filter(|&p| self.topology.are_connected(prev, p))
                    .min_by_key(|&p| ((p - prev).length_squared(), p.to_array()))?,
            };
            if prev != next { stops.push(next); }
            prev = next;
        }
        stops.reverse();
        (!stops.is_empty()).then_some(stops)
    }

    //失联的路点先进入冷却，等待地形或门禁变化，避免每步重复寻路。
    pub(super) fn start_ordered_patrol(&mut self, owner: u8, leader: u32, party: u8, start: IVec3) -> Option<(u32, IVec3)> {
        let key = FailureCooldowns::pack_id(17, leader);
        if self.cooldowns.is_cooling(key, self.tick_count) { return None; }
        let Some(corners) = self.patrol_stops(owner, party, start) else {
            self.cooldowns.mark_failed(key, self.tick_count);
            return None;
        };
        let goal = *corners.last()?;
        self.town_mut(owner).orders.patrols.insert(leader, Patrol { object: None, corners });
        Some((leader, goal))
    }
}
