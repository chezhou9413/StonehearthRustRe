use std::collections::{HashMap, HashSet};

use crate::terrain_vision::{TerrainMode, UndergroundMode};
use glam::IVec3;
use sh_sim::{CHUNK_SIZE, MiningZone, VoxelMaterial, VoxelWorld};

type Rows = HashMap<IVec3, Box<[u16; CHUNK_SIZE * CHUNK_SIZE]>>;

//真实矿区、切层与地下视图共用的可见体素集合。
#[derive(Default)]
pub struct MiningCut {
    stamps: Vec<(u32, usize)>,
    masks: Rows,
    mode: TerrainMode,
    passage: Rows,
    shell: Rows,
    interior_revision: u64,
    pub visibility_revision: u64,
}

impl MiningCut {
    //登记发生视觉变化的分块及其接缝，保留模拟中的原始地形。
    pub fn update(&mut self, terrain: &mut VoxelWorld, zones: &[MiningZone], mode: TerrainMode) {
        self.update_view(terrain, mode);
        if self
            .stamps
            .iter()
            .copied()
            .eq(zones.iter().map(|z| (z.id, z.remaining_count())))
        {
            return;
        }
        self.stamps = zones.iter().map(|z| (z.id, z.remaining_count())).collect();
        let old = std::mem::take(&mut self.masks);
        for cell in zones.iter().flat_map(|z| &z.cells).filter(|c| !c.done) {
            insert(&mut self.masks, cell.cell);
        }
        dirty_neighbors(terrain, &old, &self.masks);
    }

    //用实测洞穴扩出一格洞壁和洞底，平面模式只扩出能站立的低层截面。
    fn update_view(&mut self, terrain: &mut VoxelWorld, mode: TerrainMode) {
        let (interior, revision) = terrain.interior();
        let old_mode = self.mode;
        if old_mode == mode
            && (!matches!(mode, TerrainMode::Underground(_)) || self.interior_revision == revision)
        {
            return;
        }
        self.visibility_revision += 1;
        self.interior_revision = revision;
        self.mode = mode;
        let old_shell = std::mem::take(&mut self.shell);
        self.passage.clear();
        if let TerrainMode::Underground(style) = mode {
            for &cell in interior {
                insert(&mut self.passage, cell);
                if style == UndergroundMode::Flat
                    && (!terrain.get(cell.x, cell.y - 1, cell.z).is_solid()
                        || (1..4).any(|dy| terrain.get(cell.x, cell.y + dy, cell.z).is_solid()))
                {
                    continue;
                }
                for z in -1..=1 {
                    for x in -1..=1 {
                        for y in -1..=0 {
                            insert(&mut self.shell, cell + IVec3::new(x, y, z));
                        }
                    }
                }
            }
        }
        match (old_mode, mode) {
            (TerrainMode::Underground(_), TerrainMode::Underground(_)) => {
                dirty_neighbors(terrain, &old_shell, &self.shell)
            }
            (TerrainMode::Underground(_), _) | (_, TerrainMode::Underground(_)) => {
                terrain.mark_all_dirty()
            }
            (old, new) => {
                let limit = |mode| {
                    if let TerrainMode::Slice(h) = mode {
                        h
                    } else {
                        terrain.size_y() - 1
                    }
                };
                let (a, b) = (limit(old), limit(new));
                let side = CHUNK_SIZE as i32;
                for y in
                    (a.min(b) / side)..=((a.max(b) + 1) / side).min(terrain.chunks_y as i32 - 1)
                {
                    for z in 0..terrain.chunks_z as i32 {
                        for x in 0..terrain.chunks_x as i32 {
                            terrain.invalidate_chunk_mesh(IVec3::new(x, y, z));
                        }
                    }
                }
            }
        }
    }

    //返回当前水平切层最高可见的一格。
    pub fn clip_height(&self) -> Option<i32> {
        if let TerrainMode::Slice(h) = self.mode {
            Some(h)
        } else {
            None
        }
    }

    //普通地面的实体和建筑无需做地下体积筛选。
    pub fn unrestricted(&self) -> bool {
        self.mode == TerrainMode::Normal
    }

    //实体以其脚下的格子判定是否在原版地下空间或水平切面内。
    pub fn entity_visible(&self, cell: IVec3) -> bool {
        match self.mode {
            TerrainMode::Normal => true,
            TerrainMode::Slice(h) => cell.y <= h,
            TerrainMode::Underground(_) => includes(&self.passage, cell),
        }
    }

    //整个分块落在可见体积之外时直接跳过网格生成。
    pub fn chunk_hidden(&self, chunk: IVec3) -> bool {
        match self.mode {
            TerrainMode::Slice(h) => chunk.y * CHUNK_SIZE as i32 > h,
            TerrainMode::Underground(_) => chunk.y > 0 && !self.shell.contains_key(&chunk),
            _ => false,
        }
    }

    //当前剖面、地下视图及矿区共同遮掉的地形。
    pub fn contains(&self, cell: IVec3) -> bool {
        self.hidden_for_pointer(cell, false)
    }

    //减选允许命中尚待挖掘的原始表面，仍受切层和地下视图限制。
    pub fn hidden_for_pointer(&self, cell: IVec3, include_mining: bool) -> bool {
        let hidden = match self.mode {
            TerrainMode::Slice(h) => cell.y > h,
            TerrainMode::Underground(_) => cell.y > 0 && !includes(&self.shell, cell),
            _ => false,
        };
        hidden || (!include_mining && self.designated(cell))
    }

    //所有现存矿区的待挖体素并集。
    pub fn designated(&self, cell: IVec3) -> bool {
        includes(&self.masks, cell)
    }

    //消隐体素后沿用原有网格生成器计算真正露出的侧壁、坑底和环境遮蔽。
    pub fn cut_samples(&self, base: IVec3, samples: &mut [VoxelMaterial]) {
        let side = CHUNK_SIZE as i32;
        let size = side + 2;
        match self.mode {
            TerrainMode::Slice(h) => {
                let first = (h - base.y + 2).clamp(0, size);
                samples[(first * size * size) as usize..].fill(VoxelMaterial::Air);
            }
            TerrainMode::Underground(_) => {
                for (i, mat) in samples.iter_mut().enumerate() {
                    if mat.is_air() {
                        continue;
                    }
                    let i = i as i32;
                    let p = base - IVec3::ONE
                        + IVec3::new(i % size, i / (size * size), (i / size) % size);
                    if p.y > 0 && !includes(&self.shell, p) {
                        *mat = VoxelMaterial::Air;
                    }
                }
            }
            _ => {}
        }
        if self.masks.is_empty() {
            return;
        }
        let coord = base / side;
        for y in -1..=1 {
            for z in -1..=1 {
                for x in -1..=1 {
                    let delta = IVec3::new(x, y, z);
                    let Some(rows) = self.masks.get(&(coord + delta)) else {
                        continue;
                    };
                    let origin = delta * side + IVec3::ONE;
                    let min = (-origin).max(IVec3::ZERO);
                    let max = (IVec3::splat(size) - origin).min(IVec3::splat(side));
                    for ly in min.y..max.y {
                        for lz in min.z..max.z {
                            let mut bits = u32::from(rows[(ly * side + lz) as usize]);
                            bits &= ((1u32 << max.x) - 1) & !((1u32 << min.x) - 1);
                            while bits != 0 {
                                let lx = bits.trailing_zeros() as i32;
                                let p = origin + IVec3::new(lx, ly, lz);
                                samples[((p.y * size + p.z) * size + p.x) as usize] =
                                    VoxelMaterial::Air;
                                bits &= bits - 1;
                            }
                        }
                    }
                }
            }
        }
    }
}

//把一个世界坐标写为该分块相应行上的一位。
fn insert(mask: &mut Rows, cell: IVec3) {
    if cell.min_element() < 0 {
        return;
    }
    let side = CHUNK_SIZE as i32;
    let p = cell % side;
    mask.entry(cell / side)
        .or_insert_with(|| Box::new([0; CHUNK_SIZE * CHUNK_SIZE]))[(p.y * side + p.z) as usize] |=
        1 << p.x;
}

//检查指定格在稀疏分块图中的位标记。
fn includes(mask: &Rows, cell: IVec3) -> bool {
    if mask.is_empty() || cell.min_element() < 0 {
        return false;
    }
    let side = CHUNK_SIZE as i32;
    mask.get(&(cell / side)).is_some_and(|rows| {
        let p = cell % side;
        rows[(p.y * side + p.z) as usize] & (1 << p.x) != 0
    })
}

//变化分块和斜对角邻块共同决定可见表面与顶点遮蔽。
fn dirty_neighbors(terrain: &mut VoxelWorld, old: &Rows, new: &Rows) {
    let mut dirty = HashSet::new();
    for chunk in old.keys().chain(new.keys()) {
        if old.get(chunk) == new.get(chunk) {
            continue;
        }
        for y in -1..=1 {
            for z in -1..=1 {
                for x in -1..=1 {
                    dirty.insert(*chunk + IVec3::new(x, y, z));
                }
            }
        }
    }
    for coord in dirty {
        terrain.invalidate_chunk_mesh(coord);
    }
}
