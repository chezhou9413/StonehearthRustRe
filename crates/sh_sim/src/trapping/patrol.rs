use glam::IVec3;

use crate::{GameWorld, JobId, TrappingZone};

//区分有活没人、目标被隔开、寻路冷却和区域确实容不下新位置。
#[derive(Clone, Copy)]
pub enum PatrolAccess {
    NoWorker,
    NoRoute(IVec3),
    Retry(IVec3),
    NoSpace,
    InventoryFull,
    Waiting,
    Ready,
}

impl TrappingZone {
    //派工和面板共用候选位置。只在所有工人都到不了时才判定断路。
    pub(super) fn next_patrol(&self, world: &GameWorld, start: IVec3, reachable: impl Fn(IVec3) -> bool)
        -> Result<(u8, IVec3), PatrolAccess>
    {
        if !self.needs_patrol() {
            return Err(if self.surveyed && self.traps.is_empty() { PatrolAccess::NoSpace } else { PatrolAccess::Waiting });
        }
        let mut problem = PatrolAccess::NoSpace;
        let mut available = |p: IVec3| {
            if !crate::scheduler::adjacent_preferred_cells(&world.terrain, p).into_iter().any(&reachable) {
                if matches!(problem, PatrolAccess::NoSpace) { problem = PatrolAccess::NoRoute(p); }
                return false;
            }
            if world.cooldowns.is_cooling(Self::patrol_key(p), world.tick_count) {
                problem = PatrolAccess::Retry(p);
                return false;
            }
            true
        };
        if !self.surveyed {
            let center = self.center_world().floor().as_ivec3();
            if available(center) { return Ok((2, center)); }
            //中心被树木覆盖时，仍可前往区域内同一平面的落脚点勘察。
            for x in self.min_xz.x..=self.max_xz.x {
                for z in self.min_xz.y..=self.max_xz.y {
                    let p = IVec3::new(x, self.floor_y, z);
                    if world.terrain.is_walkable(x, p.y, z) && available(p) { return Ok((2, p)); }
                }
            }
        } else if let Some(p) = self.pending_trap {
            if available(p) { return Ok((2, p)); }
        } else {
            //原版先等城镇库存腾出空间，随后在所有到期猎夹中寻找最近的目标。
            if world.town(self.owner).inventory_full() { return Err(PatrolAccess::InventoryFull); }
            if let Some(site) = self.traps.iter().filter(|t| available(t.cell))
                .min_by_key(|t| (t.cell - start).length_squared()) {
                return Ok((0, site.cell));
            }
        }
        Err(problem)
    }
}

impl GameWorld {
    //按本城当班捕兽者的通路判断，忙完其他工作后能接手的人仍计入。
    pub fn patrol_access(&self, zone: &TrappingZone) -> PatrolAccess {
        if zone.target.is_none() { return PatrolAccess::Waiting; }
        let mut regions = Vec::new();
        for (i, c) in self.citizens.iter().enumerate() {
            if c.owner != zone.owner || c.job != JobId::Trapper
                || !self.animal_worker_ready(c) || !crate::ai::JobCapabilities::for_citizen(self, c).trap { continue; }
            let region = self.departure_cell(i).map_or(0, |p| self.topology.region_of(p));
            if !regions.contains(&region) { regions.push(region); }
        }
        if regions.is_empty() { return PatrolAccess::NoWorker; }
        let center = zone.center_world().floor().as_ivec3();
        match zone.next_patrol(self, center, |p| {
            let region = self.topology.region_of(p);
            region != 0 && regions.contains(&region)
        }) {
            Ok(_) => PatrolAccess::Ready,
            Err(problem) => problem,
        }
    }
}
