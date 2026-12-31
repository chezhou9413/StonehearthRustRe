use glam::IVec3;

use super::{MINE_SIDES, MiningCell, MiningZone, VoxelWorld};

//合区和裁剪后保留多个长方体工作区，较低的一段不受远处高坡压制。
#[derive(Clone, Debug, Default)]
pub(super) struct WorkFaces {
    sections: Vec<Section>,
    blocks: Vec<Block>,
    destinations: Vec<usize>,
    by_chunk: crate::pathfinder::FastMap<IVec3, Vec<usize>>,
    current: bool,
}

//只缓存当前外露格的可挖面。内层格在邻格开挖后才参与筛选。
#[derive(Clone, Copy, Debug, Default)]
struct Block {
    section: u32,
    sides: u8,
    unsupported: bool,
    selected: bool,
}

//沿各轴记录未挖格数。每次只更新发生变化的三个切片。
#[derive(Clone, Debug)]
struct Section {
    origin: IVec3,
    counts: Vec<[u32; 3]>,
    min: IVec3,
    max: IVec3,
    limit: [i32; 4],
    corners: u32,
    any: bool,
}

impl Section {
    //计算工作区的实际边界。完整实心切片会挡住该方向更深的工作面。
    fn reset(&mut self) {
        self.corners = 0;
        self.any = false;
        self.limit.fill(i32::MIN);
        for axis in 0..3 {
            let Some(first) = self.counts.iter().position(|row| row[axis] > 0) else { return };
            self.min[axis] = self.origin[axis] + first as i32;
            self.max[axis] = self.origin[axis] + self.counts.iter().rposition(|row| row[axis] > 0).unwrap() as i32;
        }
        let size = self.max - self.min + IVec3::ONE;
        for (axis, face) in [(0, 0), (2, 2)] {
            let area = (size.y * size[2 - axis]) as u32;
            for (i, row) in self.counts.iter().enumerate() {
                if row[axis] != area { continue; }
                let at = self.origin[axis] + i as i32;
                self.limit[face] = at;
                self.limit[face + 1] = self.limit[face + 1].max(-at);
            }
        }
    }

    //次高层上方一圈都挖平后再开口，避免零碎的深坑。
    fn top(&self, terrain: &VoxelWorld, p: IVec3) -> bool {
        if p.y == self.max.y { return true; }
        p.y == self.max.y - 1 && ((p.x - 1).max(self.min.x)..=(p.x + 1).min(self.max.x)).all(|x| {
            ((p.z - 1).max(self.min.z)..=(p.z + 1).min(self.max.z)).all(|z| !terrain.get(x, self.max.y, z).is_solid())
        })
    }
}

impl WorkFaces {
    //用选区本身切分长方体，已挖出的空格仍属于原来的工作区。仅在划区或读档后首次派工时执行。
    fn partition(&mut self, min: IVec3, max: IVec3, cells: &[MiningCell]) {
        let size = max - min + IVec3::ONE;
        let width = size.x as usize;
        let plane = width * size.z as usize;
        let mut grid = vec![usize::MAX; plane * size.y as usize];
        for (i, c) in cells.iter().enumerate() {
            let p = c.cell - min;
            //重叠选区和分区索引都保留同一格首次登记的记录。
            let slot = &mut grid[p.y as usize * plane + p.z as usize * width + p.x as usize];
            if *slot == usize::MAX { *slot = i; }
        }
        self.blocks.resize(cells.len(), Block::default());
        for start in 0..grid.len() {
            if grid[start] == usize::MAX { continue; }
            let origin = cells[grid[start]].cell;
            let x = grid[start..start + (max.x - origin.x + 1) as usize].iter()
                .take_while(|&&i| i != usize::MAX).count();
            let row = |offset: usize| !grid[offset..offset + x].contains(&usize::MAX);
            let z = (0..=(max.z - origin.z) as usize).take_while(|&k| row(start + k * width)).count();
            let y = (0..=(max.y - origin.y) as usize)
                .take_while(|&j| (0..z).all(|k| row(start + j * plane + k * width))).count();
            let mut counts = vec![[0; 3]; x.max(y).max(z)];
            for j in 0..y {
                for k in 0..z {
                    let offset = start + j * plane + k * width;
                    for (h, slot) in grid[offset..offset + x].iter_mut().enumerate() {
                        let idx = std::mem::replace(slot, usize::MAX);
                        self.blocks[idx].section = self.sections.len() as u32;
                        if cells[idx].done { continue; }
                        counts[h][0] += 1;
                        counts[j][1] += 1;
                        counts[k][2] += 1;
                    }
                }
            }
            self.sections.push(Section { origin, counts, min: origin, max: origin,
                limit: [0; 4], corners: 0, any: false });
        }
    }

    //地形或预约改变后，在下一次查询时更新工作面。
    pub(super) fn invalidate(&mut self) {
        self.current = false;
    }

    //未派过工的区域尚无切片计数，首次派工从剩余格直接构建。
    pub(super) fn set_pending(&mut self, index: usize, p: IVec3, pending: bool) {
        if !self.blocks.is_empty() { self.count(index, p, pending); }
    }

    //预约和真实开挖共用同一套切片计数。
    fn count(&mut self, index: usize, p: IVec3, add: bool) {
        let section = &mut self.sections[self.blocks[index].section as usize];
        let offset = p - section.origin;
        for axis in 0..3 {
            let n = &mut section.counts[offset[axis] as usize][axis];
            if add { *n += 1; } else { *n -= 1; }
        }
    }
}

impl MiningZone {
    //每个方向只开最外一片，悬空薄层只允许从露出面最多的外角收边。
    pub(crate) fn prepare_faces(&mut self, terrain: &VoxelWorld) {
        if self.faces.current || self.remaining == 0 { return; }
        if self.faces.blocks.is_empty() { self.faces.partition(self.min, self.max, &self.cells); }
        //算边界时排除工人保留的目标及下方承重列，算完即还原计数。
        for add in [false, true] {
            for &index in self.active.values() {
                let p = self.cells[index].cell;
                for y in self.min.y..=p.y {
                    let q = p.with_y(y);
                    if let Some(idx) = self.pending_at(q) { self.faces.count(idx, q, add); }
                }
            }
            if !add { self.faces.sections.iter_mut().for_each(Section::reset); }
        }
        let open = |p: IVec3| !terrain.get(p.x, p.y, p.z).is_solid();
        for &idx in &self.exposed_indices {
            let p = self.cells[idx].cell;
            let free = self.column_free(p);
            let b = &mut self.faces.blocks[idx];
            b.selected = false;
            b.sides = 0;
            b.unsupported = false;
            if !free { continue; }
            let s = &mut self.faces.sections[b.section as usize];
            let top = open(p + IVec3::Y);
            b.selected = top && s.top(terrain, p);
            b.unsupported = top && open(p - IVec3::Y);
            for (i, side) in MINE_SIDES.iter().enumerate() {
                if open(p + *side) {
                    b.sides |= 1 << i;
                    s.limit[i] = s.limit[i].max(side.dot(p));
                }
            }
        }
        for &idx in &self.exposed_indices {
            let b = &mut self.faces.blocks[idx];
            let s = &mut self.faces.sections[b.section as usize];
            b.selected |= MINE_SIDES.iter().enumerate()
                .any(|(i, d)| b.sides & (1 << i) != 0 && d.dot(self.cells[idx].cell) == s.limit[i]);
            if b.selected {
                s.any = true;
                if b.unsupported { s.corners = s.corners.max(b.sides.count_ones().min(3)); }
            }
        }
        self.faces.destinations.clear();
        self.faces.by_chunk.values_mut().for_each(Vec::clear);
        for &idx in &self.exposed_indices {
            let b = &mut self.faces.blocks[idx];
            let s = &self.faces.sections[b.section as usize];
            //整个分区没有顶面或侧面时，允许从其余外露面开通入口。
            b.selected = !s.any || b.selected && (!b.unsupported || b.sides.count_ones() >= s.corners);
            if b.selected {
                self.faces.destinations.push(idx);
                let chunk = self.cells[idx].cell / crate::CHUNK_SIZE as i32;
                self.faces.by_chunk.entry(chunk).or_default().push(idx);
            }
        }
        self.faces.current = true;
    }

    //普通派工只枚举当前工作面。
    pub(crate) fn destinations(&self) -> &[usize] {
        &self.faces.destinations
    }

    //用站位范围到矿工的最短距离排序，保留相同距离的所有候选供高度和下标决胜。
    pub(crate) fn nearby_faces(&self, start: IVec3, heights: &std::ops::RangeInclusive<i32>) -> Vec<(i32, &[usize])> {
        let side = crate::CHUNK_SIZE as i32;
        let mut chunks: Vec<_> = self.faces.by_chunk.iter().filter_map(|(&chunk, cells)| {
            if cells.is_empty() { return None; }
            let base = chunk * side;
            let lo = base - IVec3::new(1, *heights.end(), 1);
            let hi = base + IVec3::splat(side - 1) + IVec3::new(1, -*heights.start(), 1);
            Some(((start.clamp(lo, hi) - start).length_squared(), cells.as_slice()))
        }).collect();
        chunks.sort_unstable_by_key(|c| c.0);
        chunks
    }

    //原地连挖按四个邻柱直接核对相同的工作面。
    pub(crate) fn destination(&self, idx: usize) -> bool {
        self.frontier_slots[idx] != usize::MAX && self.faces.blocks[idx].selected
    }
}
