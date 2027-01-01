use std::cmp::Reverse;

use glam::IVec3;

use super::{MiningCell, MiningZone, SIDES};
use crate::{CitizenTask, GameWorld, scheduler::interrupt_citizen_task};

//选区裁掉空气和不可开挖的岩床后，以实际矿格确定边界。
fn bounds(cells: &[MiningCell]) -> Option<(IVec3, IVec3)> {
    let first = cells.first()?.cell;
    Some(cells.iter().fold((first, first), |(min, max), c| (min.min(c.cell), max.max(c.cell))))
}

impl MiningZone {
    //裁剪后的边界同时用于合区、选中轮廓和派工。
    pub(crate) fn fit_bounds(&mut self) {
        if let Some((min, max)) = bounds(&self.cells) {
            self.min = min;
            self.max = max;
        }
    }
}

impl GameWorld {
    //两种挖掘工具使用同一用途。先填相邻矿区内部的空缺，再合并共面的选区。
    pub(crate) fn merge_mining_cells(&mut self, owner: u8, mut cells: Vec<MiningCell>, is_tunnel: bool) -> Option<u32> {
        let (min, max) = bounds(&cells)?;
        let mut adjacent = Vec::new();
        for (i, zone) in self.mining_zones.iter().enumerate() {
            if zone.owner != owner || zone.min.cmpgt(max + IVec3::ONE).any() || zone.max.cmplt(min - IVec3::ONE).any() {
                continue;
            }
            cells.retain(|c| !zone.index.contains_key(&c.cell));
            if cells.is_empty() { return None; }
            if !zone.paused { adjacent.push(i); }
        }
        let limit = MiningZone::face_limit(max - min + IVec3::ONE, self.resources.construction_rules());
        self.labor_requests[owner as usize].mine += cells.len().min(limit);
        adjacent.retain(|&i| {
            let zone = &self.mining_zones[i];
            cells.iter().any(|c| SIDES.iter().any(|&d| zone.index.contains_key(&(c.cell + d))))
        });
        adjacent.sort_by_key(|&i| Reverse(self.mining_zones[i].cells.len()));
        let mut filled = None;
        for &i in &adjacent {
            let zone = &mut self.mining_zones[i];
            let before = cells.len();
            cells.retain(|c| {
                if c.cell.cmplt(zone.min).any() || c.cell.cmpgt(zone.max).any() { return true; }
                zone.cells.push(c.clone());
                false
            });
            if cells.len() != before {
                filled.get_or_insert(zone.id);
                zone.refresh_frontier(&self.terrain);
                if cells.is_empty() { return filled; }
            }
        }

        //保留较低的矿区，同高度时保留较大的。每吸收一块都重新检查三个轴的跨度。
        let (mut min, mut max) = bounds(&cells)?;
        let limit = self.resources.construction_rules().mine_max_length;
        adjacent.sort_by_key(|&i| self.mining_zones[i].min.y);
        let mut survivor = None;
        let mut absorbed = Vec::new();
        for i in adjacent {
            let z = &self.mining_zones[i];
            let (lo, hi) = (min.min(z.min), max.max(z.max));
            if (hi - lo).max_element() >= limit { continue; }
            if survivor.is_none() && z.min.y <= min.y {
                survivor = Some(z.id);
            } else {
                absorbed.push(z.id);
            }
            (min, max) = (lo, hi);
        }
        let id = survivor.unwrap_or_else(|| self.alloc_entity_id());
        if !absorbed.is_empty() {
            //临时梯跟随合并后的矿区，完工时仍由原城镇安排拆除。
            for ladder in &mut self.standalone_ladders {
                if ladder.mining_zone.is_some_and(|old| absorbed.contains(&old)) {
                    ladder.mining_zone = Some(id);
                }
            }
            //被合并的矿区不再接单，先归还旧预约，避免同一列出现两个工人。
            for i in 0..self.citizens.len() {
                if let CitizenTask::MineWork { zone_id, .. } = self.citizens[i].task
                    && absorbed.contains(&zone_id) {
                    interrupt_citizen_task(self, i, false);
                }
            }
            self.mining_zones.retain_mut(|zone| {
                if !absorbed.contains(&zone.id) { return true; }
                cells.append(&mut zone.cells);
                false
            });
        }
        if survivor.is_some() {
            let zone = self.mining_zones.iter_mut().find(|z| z.id == id).unwrap();
            (zone.min, zone.max) = (min, max);
            zone.cells.extend(cells);
            zone.refresh_frontier(&self.terrain);
            return Some(id);
        }
        let mut zone = MiningZone {
            owner, id, min, max, is_tunnel, paused: false, cells,
            exposed_indices: Vec::new(), index: Default::default(), remaining: 0, frontier_slots: Vec::new(),
            active: Default::default(), faces: Default::default(), pending_chunks: Default::default(),
        };
        zone.refresh_frontier(&self.terrain);
        self.mining_zones.push(zone);
        Some(id)
    }
}
