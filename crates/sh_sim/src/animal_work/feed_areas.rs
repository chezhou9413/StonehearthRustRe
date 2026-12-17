use glam::{IVec3, Vec3};

use super::{FeedPile, LivestockAnimal, PastureZone};
use crate::VoxelWorld;

impl FeedPile {
    //牲畜只能从同层的饲料格或正交邻格取食。
    pub(super) fn near(self, p: IVec3) -> bool {
        p.y == self.cell.y && (p.x - self.cell.x).abs() + (p.z - self.cell.z).abs() <= 1
    }
}

//牧羊人能绕到栏外，牲畜只能在本栏同层移动。零号区表示不可站立。
pub(super) struct FeedAreas {
    min: IVec3,
    width: usize,
    cells: Vec<u16>,
    covered: Vec<bool>,
    piles: Vec<(Vec<usize>, u32)>,
}

impl FeedAreas {
    //索引只在送料、交接和盘点时生成，按本次地形和饲料位置计算。
    pub(super) fn new(p: &PastureZone, terrain: &VoxelWorld) -> Self {
        let width = (p.max_xz[0] - p.min_xz[0] + 1) as usize;
        let height = (p.max_xz[1] - p.min_xz[1] + 1) as usize;
        let min = IVec3::new(p.min_xz[0], p.center.y, p.min_xz[1]);
        let mut map = Self { min, width, cells: vec![0; width * height], covered: vec![false], piles: Vec::new() };
        //斜走也要求两侧空格畅通，四向遍历即可确定所有能互通的栏内格。
        let mut pending = Vec::new();
        for z in 0..height {
            for x in 0..width {
                let start = min + IVec3::new(x as i32, 0, z as i32);
                let index = z * width + x;
                if map.cells[index] != 0 || !terrain.is_walkable(start.x, start.y, start.z) { continue; }
                let id = map.covered.len() as u16;
                map.covered.push(false);
                map.cells[index] = id;
                pending.push(start);
                while let Some(cell) = pending.pop() {
                    for step in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                        let next = cell + step;
                        if !p.contains(next) { continue; }
                        let index = map.index(next);
                        if map.cells[index] != 0 || !terrain.is_walkable(next.x, next.y, next.z) { continue; }
                        map.cells[index] = id;
                        pending.push(next);
                    }
                }
            }
        }
        for pile in &p.feed_piles {
            let mut areas = Vec::new();
            for offset in [IVec3::ZERO, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                let cell = pile.cell + offset;
                if !p.contains(cell) { continue; }
                let id = map.area(cell);
                if id != 0 && !areas.contains(&id) {
                    map.covered[id] = true;
                    areas.push(id);
                }
            }
            if !areas.is_empty() { map.piles.push((areas, u32::from(pile.servings))); }
        }
        map
    }

    //传入的格子已由牧场边界检查确认在栏内。
    fn index(&self, cell: IVec3) -> usize {
        let d = cell - self.min;
        d.z as usize * self.width + d.x as usize
    }

    //在整栏的紧凑数组中查询区域编号。
    pub(super) fn area(&self, cell: IVec3) -> usize {
        usize::from(self.cells[self.index(cell)])
    }

    //同一区域还留有散料时，牧羊人先给其他区域送料。
    pub(super) fn supplied(&self, cell: IVec3) -> bool {
        self.covered[self.area(cell)]
    }

    //先分配只有一个区域可取的余料，多个区域共用的料堆只扣一次。
    pub(super) fn bags(mut self, hungry: &[IVec3], servings: u8) -> u32 {
        let mut need = vec![0u32; self.covered.len()];
        for &cell in hungry { need[self.area(cell)] += 1; }
        self.piles.sort_by_key(|(areas, _)| areas.len());
        for (areas, mut portions) in self.piles {
            for id in areas {
                let take = need[id].min(portions);
                need[id] -= take;
                portions -= take;
                if portions == 0 { break; }
            }
        }
        need.into_iter().map(|n| n.div_ceil(u32::from(servings))).sum()
    }
}

impl PastureZone {
    //空栏或全栏无料时无需检查地形，只有同时存在饥饿牲畜和散料才查通路。
    pub(crate) fn needs_delivery(&self, terrain: &VoxelWorld, herd: &[LivestockAnimal], resources: &sh_assets::defs::ResourceCatalog) -> bool {
        let mut areas = None;
        herd.iter().filter(|a| self.waiting_for_feed(a, resources)).any(|a| {
            self.feed_piles.is_empty() || !areas.get_or_insert_with(|| FeedAreas::new(self, terrain))
                .supplied(Vec3::from_array(a.pos).floor().as_ivec3())
        })
    }
}
