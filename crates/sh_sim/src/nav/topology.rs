mod boundaries;
mod corridor;

use boundaries::Boundary;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use glam::IVec3;
use rayon::prelude::*;

use crate::voxel_world::{CHUNK_SIZE, CHUNK_VOLUME, VoxelWorld};

// 10 游戏分钟对应的固定 Tick 冷却（1 游戏小时 = 32.4s，10m = 5.4s = 108 ticks @ 20Hz）
pub const FAILED_TARGET_COOLDOWN_TICKS: u64 = 108;

//分块连通分量与寻路共用，编号零表示无法站立。
#[derive(Clone, Default)]
struct ChunkRegions {
    comp: Arc<[u16]>,
    comp_count: u16,
    base_id: u32,
}

// 全图 3D 可通行拓扑连通域索引（分块并行重算 + 跨块边界并查集，O(1) 判定可达性）
#[derive(Default)]
pub struct TopologyRegions {
    chunks_x: usize,
    chunks_y: usize,
    chunks_z: usize,
    last_nav_revision: u64,
    chunk_data: Vec<ChunkRegions>,
    active: BTreeSet<usize>,
    links: Vec<Vec<Boundary>>,
    global_ids: Vec<u32>,
}

impl TopologyRegions {
    //按变动分块更新站位，只有跨块连通图改变时才重建全图并查集。
    pub fn ensure_fresh(&mut self, world: &mut VoxelWorld) {
        let _timing = sh_assets::profile::subsystem("sim.nav.terrain_connectivity", concat!(module_path!(), "::ensure_fresh"));
        let total = world.chunks_x * world.chunks_y * world.chunks_z;
        let first_build = self.chunk_data.len() != total
            || self.chunks_x != world.chunks_x
            || self.chunks_y != world.chunks_y
            || self.chunks_z != world.chunks_z;
        if first_build {
            self.chunks_x = world.chunks_x;
            self.chunks_y = world.chunks_y;
            self.chunks_z = world.chunks_z;
            self.chunk_data = vec![ChunkRegions::default(); total];
            self.links = vec![Vec::new(); total];
            self.active.clear();
            self.last_nav_revision = 0;
        }
        if !first_build && self.last_nav_revision == world.nav_revision {
            return;
        }

        let dirty = world.take_nav_changes(first_build);
        let computed: Vec<_> = dirty.par_iter().map(|&i| (i, build_chunk_regions(world, i))).collect();
        let mut graph_changed = first_build;
        for (i, mut regions) in computed {
            world.install_stands(i, &regions.comp);
            let old = &self.chunk_data[i];
            if old.comp_count == regions.comp_count {
                //挖低地基后站位可以改变，局部区域数量不变时仍沿用原编号区间。
                regions.base_id = old.base_id;
            } else {
                graph_changed = true;
                if regions.comp_count == 0 {
                    self.active.remove(&i);
                    self.links[i].clear();
                } else if old.comp_count == 0 {
                    self.active.insert(i);
                }
            }
            self.chunk_data[i] = regions;
        }

        let faces = if dirty.len() == total {
            self.active.iter().copied().collect()
        } else {
            self.affected_faces(world, &dirty)
        };
        let changed: Vec<_> = faces.par_iter().map(|&i| (i, self.boundary_links(world, i))).collect();
        for (i, links) in changed {
            if self.links[i] != links {
                self.links[i] = links;
                graph_changed = true;
            }
        }
        if graph_changed { self.rebuild_global_union(); }
        self.last_nav_revision = world.nav_revision;
    }

    //全局连通域用于判定能否到达，零表示不可站立。
    #[inline]
    pub fn region_of(&self, cell: IVec3) -> u32 {
        let Some((chunk, local)) = self.component_at(cell) else { return 0 };
        self.global_ids[(self.chunk_data[chunk].base_id + u32::from(local)) as usize]
    }

    //同一分块中的矿道和山顶可能互不相通，跨块选路时保留局部编号。
    #[inline]
    fn component_at(&self, cell: IVec3) -> Option<(usize, u16)> {
        if cell.x < 0 || cell.y < 0 || cell.z < 0 {
            return None;
        }
        let cx = cell.x as usize / CHUNK_SIZE;
        let cy = cell.y as usize / CHUNK_SIZE;
        let cz = cell.z as usize / CHUNK_SIZE;
        if cx >= self.chunks_x || cy >= self.chunks_y || cz >= self.chunks_z {
            return None;
        }
        let cidx = cx + cz * self.chunks_x + cy * self.chunks_x * self.chunks_z;
        let chunk = &self.chunk_data[cidx];
        if chunk.comp_count == 0 { return None; }
        let lx = cell.x as usize % CHUNK_SIZE;
        let ly = cell.y as usize % CHUNK_SIZE;
        let lz = cell.z as usize % CHUNK_SIZE;
        let local = chunk.comp[lx + lz * CHUNK_SIZE + ly * CHUNK_SIZE * CHUNK_SIZE];
        (local != 0).then_some((cidx, local))
    }

    //只展开含指定连通区的分块。边缘块按实际站位核对，避免隔墙或隔层误判为可达。
    pub(crate) fn touches_box(&self, region: u32, lo: IVec3, hi: IVec3) -> bool {
        self.find_in_box(region, lo, hi, |_| true).is_some()
    }

    //只对连通的站位检查射程、视线等条件，找到一格即可引导远途寻路。
    pub(crate) fn find_in_box(&self, region: u32, lo: IVec3, hi: IVec3, accepts: impl Fn(IVec3) -> bool) -> Option<IVec3> {
        if region == 0 { return None; }
        let side = CHUNK_SIZE as i32;
        let size = IVec3::new(self.chunks_x as i32, self.chunks_y as i32, self.chunks_z as i32) * side;
        let lo = lo.max(IVec3::ZERO);
        let hi = hi.min(size - IVec3::ONE);
        if lo.cmpgt(hi).any() { return None; }
        let first = lo / side;
        let last = hi / side;
        for cy in first.y..=last.y {
            for cz in first.z..=last.z {
                for cx in first.x..=last.x {
                    let i = cx as usize + self.chunks_x * (cz as usize + self.chunks_z * cy as usize);
                    let chunk = &self.chunk_data[i];
                    if chunk.comp_count == 0 { continue; }
                    let base = chunk.base_id as usize;
                    let ids = &self.global_ids[base..=base + chunk.comp_count as usize];
                    if !ids[1..].contains(&region) { continue; }
                    let origin = IVec3::new(cx, cy, cz) * side;
                    let a = (lo - origin).max(IVec3::ZERO);
                    let b = (hi - origin).min(IVec3::splat(side - 1));
                    for y in a.y..=b.y {
                        for z in a.z..=b.z {
                            let row = (y as usize * CHUNK_SIZE + z as usize) * CHUNK_SIZE;
                            for x in a.x..=b.x {
                                let local = chunk.comp[row + x as usize];
                                if local == 0 || ids[local as usize] != region { continue; }
                                let p = origin + IVec3::new(x, y, z);
                                if accepts(p) { return Some(p); }
                            }
                        }
                    }
                }
            }
        }
        None
    }

    //判定两格是否位于同一可通行连通分量内。
    #[inline]
    pub fn are_connected(&self, a: IVec3, b: IVec3) -> bool {
        let ra = self.region_of(a);
        ra != 0 && ra == self.region_of(b)
    }

    // 检查起点是否可达任意一个候选站位格
    pub fn any_connected(&self, start: IVec3, goals: &[IVec3]) -> bool {
        let rs = self.region_of(start);
        if rs == 0 {
            return false;
        }
        goals.iter().any(|&g| self.region_of(g) == rs)
    }

    //从缓存的有效边重新合并，封门和拆梯断开旧通路时也能正确分裂。
    fn rebuild_global_union(&mut self) {
        let mut count = 0u32;
        for &i in &self.active {
            let cr = &mut self.chunk_data[i];
            cr.base_id = count;
            count += u32::from(cr.comp_count);
        }
        let parent = &mut self.global_ids;
        parent.clear();
        parent.extend(0..=count);
        for &i in &self.active {
            let base = self.chunk_data[i].base_id;
            for edge in &self.links[i] {
                let target = self.chunk_data[edge.chunk].base_id;
                uf_union(parent, base + u32::from(edge.from), target + u32::from(edge.to));
            }
        }
        for i in 1..parent.len() {
            parent[i] = uf_find(parent, i as u32);
        }
    }

}

//区域连通和竣工撤离共用台阶的净空要求。
pub(crate) fn can_step_between(world: &VoxelWorld, a: IVec3, b: IVec3) -> bool {
    let dy = b.y - a.y;
    if dy == 0 {
        true
    } else if dy == 1 {
        !world.is_blocked(a.x, a.y + 2, a.z)
    } else if dy == -1 {
        !world.is_blocked(b.x, a.y + 1, b.z)
    } else {
        false
    }
}

//将一个分块的可站立格按平移、台阶和梯子划分局部区域。
fn build_chunk_regions(world: &VoxelWorld, cidx: usize) -> ChunkRegions {
    let ch = &world.chunks()[cidx];
    if ch.fully_solid() || ch.untouched_air() && (ch.coord.y == 0 || world.chunks()[cidx - world.chunks_x * world.chunks_z].untouched_air()) {
        return ChunkRegions::default();
    }
    let wx0 = ch.coord.x * CHUNK_SIZE as i32;
    let wy0 = ch.coord.y * CHUNK_SIZE as i32;
    let wz0 = ch.coord.z * CHUNK_SIZE as i32;

    let mut walkable_mask = [false; CHUNK_VOLUME];
    let mut any_walkable = false;
    for ly in 0..CHUNK_SIZE {
        let wy = wy0 + ly as i32;
        for lz in 0..CHUNK_SIZE {
            let wz = wz0 + lz as i32;
            for lx in 0..CHUNK_SIZE {
                let wx = wx0 + lx as i32;
                if world.is_walkable(wx, wy, wz) {
                    walkable_mask[lx + lz * CHUNK_SIZE + ly * CHUNK_SIZE * CHUNK_SIZE] = true;
                    any_walkable = true;
                }
            }
        }
    }
    if !any_walkable {
        return ChunkRegions::default();
    }

    let mut comp = vec![0u16; CHUNK_VOLUME];
    let mut next_id = 0u16;
    let mut queue: Vec<(usize, usize, usize)> = Vec::with_capacity(64);
    for ly in 0..CHUNK_SIZE {
        for lz in 0..CHUNK_SIZE {
            for lx in 0..CHUNK_SIZE {
                let i = lx + lz * CHUNK_SIZE + ly * CHUNK_SIZE * CHUNK_SIZE;
                if !walkable_mask[i] || comp[i] != 0 {
                    continue;
                }
                next_id = next_id.saturating_add(1);
                comp[i] = next_id;
                queue.clear();
                queue.push((lx, ly, lz));
                let mut head = 0usize;
                while head < queue.len() {
                    let (cx, cy, cz) = queue[head];
                    head += 1;
                    let wx = wx0 + cx as i32;
                    let wy = wy0 + cy as i32;
                    let wz = wz0 + cz as i32;

                    // 块内垂直梯子
                    let cur_ladder = world.is_ladder(wx, wy, wz);
                    for dy in [-1i32, 1] {
                        let nly = cy as i32 + dy;
                        if nly >= 0 && nly < CHUNK_SIZE as i32 {
                            let ni = cx + cz * CHUNK_SIZE + (nly as usize) * CHUNK_SIZE * CHUNK_SIZE;
                            if walkable_mask[ni]
                                && comp[ni] == 0
                                && (cur_ladder || world.is_ladder(wx, wy + dy, wz))
                            {
                                comp[ni] = next_id;
                                queue.push((cx, nly as usize, cz));
                            }
                        }
                    }

                    // 块内四向水平与上下 1 格台阶
                    let up_ok = !world.is_blocked(wx, wy + 2, wz);
                    for (dx, dz) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)] {
                        let nlx = cx as i32 + dx;
                        let nlz = cz as i32 + dz;
                        if nlx < 0 || nlz < 0 || nlx >= CHUNK_SIZE as i32 || nlz >= CHUNK_SIZE as i32 {
                            continue;
                        }
                        let nx = wx + dx;
                        let nz = wz + dz;
                        for (dy, head_ok) in [(0, true), (1, up_ok), (-1, !world.is_blocked(nx, wy + 1, nz))] {
                            if !head_ok {
                                continue;
                            }
                            let nly = cy as i32 + dy;
                            if nly < 0 || nly >= CHUNK_SIZE as i32 {
                                continue;
                            }
                            let ni = (nlx as usize) + (nlz as usize) * CHUNK_SIZE + (nly as usize) * CHUNK_SIZE * CHUNK_SIZE;
                            if walkable_mask[ni] && comp[ni] == 0 {
                                comp[ni] = next_id;
                                queue.push((nlx as usize, nly as usize, nlz as usize));
                            }
                        }
                    }
                }
            }
        }
    }

    ChunkRegions {
        comp: comp.into(),
        comp_count: next_id,
        base_id: 0,
    }
}

//查询区域代表并压缩路径。
fn uf_find(parent: &mut [u32], mut x: u32) -> u32 {
    while parent[x as usize] != x {
        parent[x as usize] = parent[parent[x as usize] as usize];
        x = parent[x as usize];
    }
    x
}

//同一连通域始终选择编号较小的代表。
fn uf_union(parent: &mut [u32], a: u32, b: u32) {
    let ra = uf_find(parent, a);
    let rb = uf_find(parent, b);
    if ra != rb {
        if ra < rb {
            parent[rb as usize] = ra;
        } else {
            parent[ra as usize] = rb;
        }
    }
}

// 目标级寻路失败冷却表（避免全体空闲居民轮流撞同一个不可达目标）
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct FailureCooldowns {
    until_tick: HashMap<u64, u64>,
}

impl FailureCooldowns {
    #[inline]
    pub fn pack_cell(tag: u8, cell: IVec3) -> u64 {
        let t = (tag as u64) << 56;
        let x = ((cell.x as i64 & 0x3FFFF) as u64) << 36;
        let y = ((cell.y as i64 & 0xFFF) as u64) << 24;
        let z = (cell.z as i64 & 0xFFFFFF) as u64;
        t | x | y | z
    }

    #[inline]
    pub fn pack_id(tag: u8, id: u32) -> u64 {
        ((tag as u64) << 56) | (id as u64)
    }

    #[inline]
    pub fn is_cooling(&self, key: u64, current_tick: u64) -> bool {
        self.until_tick.get(&key).is_some_and(|&u| current_tick < u)
    }

    #[inline]
    pub fn mark_failed(&mut self, key: u64, current_tick: u64) {
        self.until_tick.insert(key, current_tick + FAILED_TARGET_COOLDOWN_TICKS);
    }

    //目标条件发生变化时单独解除其寻路等待。
    pub fn forget(&mut self, key: u64) {
        self.until_tick.remove(&key);
    }

    //清理已经到期的失败记录。
    pub fn prune(&mut self, current_tick: u64) {
        if self.until_tick.len() > 256 {
            self.until_tick.retain(|_, &mut u| u > current_tick);
        }
    }
}
