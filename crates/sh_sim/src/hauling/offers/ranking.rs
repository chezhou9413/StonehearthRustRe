use super::{Destination, HaulOffers, Pickup};
use crate::nav::FailureCooldowns;
use crate::pathfinder::FastMap;
use crate::GameWorld;
use glam::IVec3;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

//主货按区域评分上界搜索，顺路取件直接复用同一组下标。
#[derive(Default)]
pub(super) struct PickupGrid {
    cells: FastMap<(u8, i32, i32), usize>,
    areas: Vec<Area>,
    counts: Vec<usize>,
    pub(super) eligible: Vec<[bool; 2]>,
}

//实际货源的包围盒和最高物资分给出本区所有工人的评分上界。
struct Area {
    owner: u8,
    min: IVec3,
    max: IVec3,
    rating: f32,
    entries: Vec<usize>,
}

impl PickupGrid {
    //区域的创建顺序与候选顺序一致，城镇相邻时仍各自派工。
    pub(super) fn build(pickups: &[Pickup], radius: i32, towns: usize) -> Self {
        let mut grid = Self { counts: vec![0; towns], eligible: vec![[false; 2]; towns], ..Self::default() };
        for (i, p) in pickups.iter().enumerate() {
            let key = (p.owner, p.cell.x.div_euclid(radius), p.cell.z.div_euclid(radius));
            let index = grid.cells.entry(key).or_insert_with(|| {
                grid.areas.push(Area { owner: p.owner, min: p.cell, max: p.cell, rating: p.rating, entries: Vec::new() });
                grid.areas.len() - 1
            });
            let area = &mut grid.areas[*index];
            area.min = area.min.min(p.cell);
            area.max = area.max.max(p.cell);
            area.rating = area.rating.max(p.rating);
            area.entries.push(i);
            grid.counts[p.owner as usize] += 1;
            grid.eligible[p.owner as usize][0] |= p.destination == Destination::Storage;
            grid.eligible[p.owner as usize][1] |= p.accepts_input;
        }
        grid
    }

    //顺路货源只访问取货半径覆盖的相邻区域。
    pub(super) fn entries(&self, owner: u8, x: i32, z: i32) -> &[usize] {
        self.cells.get(&(owner, x, z)).map_or(&[], |&i| &self.areas[i].entries)
    }
}

//分值非负，按浮点位序从高到低取出。上界相等时先展开区域，货源同分时先取原下标较小的一件。
#[derive(Default)]
pub(super) struct Ranking {
    pending: BinaryHeap<(u32, bool, Reverse<usize>)>,
    ranked: Vec<(usize, f32)>,
    checked: usize,
}

impl Ranking {
    //先只排区域。居民距离只在同一名工人的两轮查询中复用。
    pub(super) fn start(&mut self, offers: &HaulOffers, world: &GameWorld, feet: IVec3, owner: u8) {
        self.pending.clear();
        self.ranked.clear();
        self.checked = 0;
        let rules = world.resources.hauling;
        for (i, area) in offers.grid.areas.iter().enumerate() {
            if area.owner != owner { continue; }
            let d = (feet - feet.clamp(area.min, area.max)).length_squared() as f32;
            let score = rules.item_weight * area.rating + rules.worker_distance_weight * offers.proximity(d);
            self.pending.push((score.to_bits(), true, Reverse(i)));
        }
        sh_assets::profile::count("sim.hauling.total_number_alternative_sources_removal", offers.grid.counts[owner as usize]);
    }

    //输入箱和普通仓共享排序。连最高分都不能胜出时保留尚未展开的区域供下一轮查询。
    pub(super) fn candidate(&mut self, offers: &HaulOffers, world: &GameWorld, feet: IVec3, n: usize,
                            can_win: impl Fn(f32) -> bool) -> Option<(usize, f32)> {
        if let Some(&item) = self.ranked.get(n) { return can_win(item.1).then_some(item); }
        let rules = world.resources.hauling;
        while let Some(&(bits, area, Reverse(i))) = self.pending.peek() {
            let base = f32::from_bits(bits);
            if !can_win(base) { return None; }
            self.pending.pop();
            if !area {
                self.ranked.push((i, base));
                return Some((i, base));
            }
            let group = &offers.grid.areas[i];
            self.checked += group.entries.len();
            for &idx in &group.entries {
                let p = &offers.pickups[idx];
                if p.available(world, &offers.boxes) == 0
                    || world.cooldowns.is_cooling(FailureCooldowns::pack_id(2, p.source.id()), world.tick_count) { continue; }
                let d = (p.cell - feet).length_squared() as f32;
                let score = rules.item_weight * p.rating + rules.worker_distance_weight * offers.proximity(d);
                self.pending.push((score.to_bits(), false, Reverse(idx)));
            }
        }
        None
    }

    //记录实际展开的货源数，用于和本城候选总数比较。
    pub(super) fn report(&self) {
        sh_assets::profile::count("sim.hauling.number_candidates_removed", self.checked);
    }
}
