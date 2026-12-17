use std::collections::{BTreeMap, HashMap, HashSet};

use glam::IVec3;

use super::draft::{BuildingDraft, DraftSnapshot};
use super::layout::Layout;

//同层四邻方向，只认共边相邻，对角相接不连通。
const TILE_NEIGHBORS: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];

//计算草图与待提交快照中尚未占用的结构号，避免新拆出的房间与既有或新建构件撞号。
pub(super) fn next_structure_id(before: &BuildingDraft, next: &DraftSnapshot) -> u32 {
    //新画的房间和联动拆分的邻室此时只写入了方格表。
    before.next_structure().max(next.layout.tiles.values().copied().max().unwrap_or(0) + 1)
}

impl Layout {
    //按同层共边关系拆分断开的房间方格。最大块保留原号，同面积按最小坐标排序，其余块依次分配新号。
    pub(super) fn split_disconnected(
        &mut self,
        y: i32,
        next_id: &mut u32,
        origins: &mut HashMap<u32, u32>,
    ) {
        let mut by_owner = BTreeMap::<u32, HashSet<IVec3>>::new();
        for (&p, &id) in &self.tiles {
            if p.y == y {
                by_owner.entry(id).or_default().insert(p);
            }
        }
        for (owner, mut remaining) in by_owner {
            if remaining.len() < 2 { continue; }
            let starts: Vec<_> = remaining.iter().copied().collect();
            let mut components = Vec::<(IVec3, Vec<IVec3>)>::new();
            let mut pending = Vec::new();
            for start in starts {
                if !remaining.remove(&start) { continue; }
                let mut cells = Vec::new();
                let mut min_cell = start;
                pending.push(start);
                while let Some(p) = pending.pop() {
                    if (p.y, p.z, p.x) < (min_cell.y, min_cell.z, min_cell.x) {
                        min_cell = p;
                    }
                    cells.push(p);
                    for dir in TILE_NEIGHBORS {
                        let q = p + dir;
                        if remaining.remove(&q) { pending.push(q); }
                    }
                }
                components.push((min_cell, cells));
            }
            if components.len() <= 1 { continue; }
            components.sort_unstable_by_key(|(min_cell, cells)| {
                (std::cmp::Reverse(cells.len()), min_cell.y, min_cell.z, min_cell.x)
            });
            let origin = origins.get(&owner).copied().unwrap_or(owner);
            for (_, cells) in components.into_iter().skip(1) {
                let id = *next_id;
                *next_id += 1;
                origins.insert(id, origin);
                for p in cells {
                    self.tiles.insert(p, id);
                }
            }
        }
    }
}
