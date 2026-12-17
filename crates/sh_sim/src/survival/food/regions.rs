use std::collections::BTreeMap;

use glam::IVec3;

use crate::calendar::TICKS_PER_HOUR;
use crate::scheduler::adjacent_or_self_cells;
use crate::GameWorld;

//同一批口粮只结算一次。同一时限先分配只能在本区取得的口粮，再分配共用口粮。
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Access {
    Blocked,
    Local(u32),
    Shared(Vec<u32>),
}

//按每日热量折算本区居民已经能吃多久。
#[derive(Default)]
struct Demand {
    daily: f64,
    days: f64,
}

//只记录本次盘点有居民的连通区域，开门、封路或换床后重新取当前区域编号。
#[derive(Default)]
pub(super) struct MealRegions {
    areas: BTreeMap<u32, Demand>,
}

impl MealRegions {
    //坐卧中的居民从实际离座格出发。没有出口的人仍消耗口粮，但暂时没有可达货源。
    pub(super) fn add(&mut self, world: &GameWorld, i: usize, daily: f32) {
        let region = world.departure_cell(i).map_or(0, |cell| world.topology.region_of(cell));
        self.areas.entry(region).or_default().daily += f64::from(daily);
    }

    //地面食物和营地允许原地取用。全城连通时通常只需查落点本身。
    pub(super) fn ground(&self, world: &GameWorld, cell: IVec3) -> Access {
        if self.areas.len() == 1 {
            let id = world.topology.region_of(cell);
            if id != 0 && self.areas.contains_key(&id) { return Access::Local(id); }
        }
        self.stands(world, adjacent_or_self_cells(&world.terrain, cell))
    }

    //只按居民实际能到的取货格归组，不为盘点额外计算路径。
    pub(super) fn stands(&self, world: &GameWorld, cells: Vec<IVec3>) -> Access {
        let mut ids = cells.into_iter().map(|p| world.topology.region_of(p))
            .filter(|&id| id != 0 && self.areas.contains_key(&id));
        let Some(first) = ids.next() else { return Access::Blocked };
        let Some(other) = ids.find(|&id| id != first) else { return Access::Local(first) };
        let mut shared = vec![first, other];
        shared.extend(ids);
        shared.sort_unstable();
        shared.dedup();
        Access::Shared(shared)
    }

    //各批次共享到期前能消耗的热量，未开领的营地口粮和无期限食物在最后计入。
    pub(super) fn forecast(&mut self, now: u64, batches: BTreeMap<(bool, u64, Access), f64>, supply: &mut super::FoodOutlook) {
        for ((permanent, expires, access), energy) in batches {
            let until = if permanent { f64::INFINITY } else { (expires - now) as f64 / (24 * TICKS_PER_HOUR) as f64 };
            match access {
                Access::Blocked => continue,
                Access::Local(id) => {
                    let area = self.areas.get_mut(&id).unwrap();
                    area.days = (area.days + energy / area.daily).min(until);
                }
                Access::Shared(ids) => self.share(ids, energy, until),
            }
        }
        supply.regions = self.areas.len();
        supply.days = self.areas.values().map(|a| a.days).reduce(f64::min).map(|d| d as f32);
    }

    //尚未找到出口的居民保留在概览中，其他区域的采收无法直接补足这部分需求。
    pub(super) fn shortfalls(self) -> BTreeMap<u32, f32> {
        self.areas.into_iter().filter(|(id, area)| *id != 0 && area.days < 1.0)
            .map(|(id, area)| (id, ((1.0 - area.days) * area.daily) as f32)).collect()
    }

    //共用货柜先补最缺粮的区域，达到相同天数后再按各区日消耗分摊。
    fn share(&mut self, mut ids: Vec<u32>, mut energy: f64, until: f64) {
        ids.sort_by(|a, b| self.areas[a].days.total_cmp(&self.areas[b].days));
        let mut days = 0.0;
        let mut daily = 0.0;
        for id in &ids {
            let area = &self.areas[id];
            let cost = (area.days - days) * daily;
            if cost > energy { break; }
            energy -= cost;
            days = area.days;
            daily += area.daily;
        }
        let target = (days + energy / daily).min(until);
        for id in ids {
            let area = self.areas.get_mut(&id).unwrap();
            area.days = area.days.max(target);
        }
    }
}
