mod paged;
mod solid;
pub use paged::PagedTerrain;
pub use solid::solid_mesh;

use crate::{GpuMesh, camera::Frustum, mesh::MeshData};
use glam::Vec3;
use ironvoxel::{CHUNK_SIZE, World, WorldId, region::REGION_SIDE};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashSet, VecDeque};

//实际需要几何数据的视图。镜像选水位前先保守保留可能出现在水中的岸边。
#[derive(Clone, Copy)]
pub struct Views<'a> {
    pub scene: &'a Frustum,
    pub shadow: Option<&'a Frustum>,
    pub mirror: bool,
    pub focus: Vec3,
    pub preload_radius: f32,
}

impl Views<'_> {
    //绕焦点旋转时保留各方向的地形，远处沿视野边缘预取一圈。分页地图由订阅范围控制。
    pub fn in_range(&self, low: Vec3, high: Vec3, resident: bool) -> bool {
        if self.preload_radius == 0.0 {
            let margin = if resident { Vec3::splat(CHUNK_SIZE as f32) } else { Vec3::ZERO };
            return self.intersects(low - margin, high + margin);
        }
        let side = (CHUNK_SIZE * REGION_SIDE) as f32;
        let extra = if resident { 2.0 * side } else { 0.0 };
        let offset = (self.focus - self.focus.clamp(low, high)).with_y(0.0);
        let margin = Vec3::new(side + extra, 0.0, side + extra);
        offset.length_squared() <= (self.preload_radius + extra).powi(2)
            || self.intersects(low - margin, high + margin)
    }

    //优先补主画面中心，再处理投影、倒影和外围预取。
    pub fn priority(&self, low: Vec3, high: Vec3) -> (u8, u32) {
        let tier = if self.scene.intersects_aabb(low, high) { 0 }
            else if self.intersects(low, high) { 1 } else { 2 };
        (tier, self.focus.distance_squared((low + high) * 0.5) as u32)
    }

    //镜像高度不超过物体顶面，地面以上的反射位置落在正负顶面之间。
    fn intersects(&self, low: Vec3, high: Vec3) -> bool {
        let min = if self.mirror { low.with_y(low.y.min(-high.y)) } else { low };
        self.scene.intersects_aabb(min, high) || self.shadow.is_some_and(|shadow| shadow.intersects_aabb(low, high))
    }
}

//每帧限制网格生成数量和上传字节数。分页地图的各区域共用同一份额度。
struct UploadBudget {
    chunks: usize,
    bytes: usize,
}

impl UploadBudget {
    const CHUNKS: usize = 96;
    const BYTES: usize = 8 * 1024 * 1024;

    //一次最多生成一个完整区域再加半个区域。
    fn new() -> Self {
        Self { chunks: Self::CHUNKS, bytes: Self::BYTES }
    }
}

//只保存驻留区域里的非空网格。预取不改变主画面和阴影的绘制范围。
#[derive(Default)]
pub struct Terrain {
    world: Option<WorldId>,
    resident: HashSet<[usize; 3]>,
    pending: HashSet<usize>,
    ready: VecDeque<(usize, MeshData, MeshData)>,
    buffer_bytes: u64,
    upload_busy: bool,
    solids: BTreeMap<usize, GpuMesh>,
    water: BTreeMap<usize, GpuMesh>,
}

//地形网格更新时可能复用较大的旧缓冲，按实际分配的字节计数。
fn buffer_bytes(mesh: &GpuMesh) -> u64 {
    mesh.vertex_buffer.size() + mesh.index_buffer.size()
}

impl Terrain {
    //返回常驻的普通地表与水面，不含应用自行管理的剖面。
    pub fn stats(&self) -> ironvoxel::profile::TerrainStats {
        ironvoxel::profile::TerrainStats {
            regions: self.resident.len(),
            meshes: self.solids.len() + self.water.len(),
            buffer_bytes: self.buffer_bytes,
            ..Default::default()
        }
    }

    //切图和全图换材清空旧缓存。未加载区域下次直接从最新体素重建。
    pub fn invalidate<T>(&mut self, world: &World<T>) -> bool {
        if self.world != Some(world.id()) || world.dirty().len() == world.grid().chunk_count() {
            *self = Self { world: Some(world.id()), ..Self::default() };
            return true;
        }
        //尚未上传的旧网格也要失效，防止开挖后的地形被旧数据覆盖。
        if !self.ready.is_empty() && !world.dirty().is_empty() {
            self.ready.retain(|(i, ..)| !world.dirty().contains(i));
        }
        self.pending
            .extend(world.dirty().iter().copied().filter(|&i| self.resident.contains(&world.grid().region_key(i))));
        false
    }

    //视图内的区域在提交绘制前并行生成，视图外的模拟继续运行。
    pub fn sync<T: Sync>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World<T>,
        views: Views<'_>,
        has_surface: impl Fn(&T) -> bool,
        build: impl Fn(usize, &T) -> (MeshData, MeshData) + Sync,
        release: impl FnMut(usize),
    ) {
        let mut budget = UploadBudget::new();
        self.sync_batch(device, queue, world, views, has_surface, build, release, &mut budget);
        self.upload_busy = budget.chunks < UploadBudget::CHUNKS / 2 || budget.bytes < UploadBudget::BYTES / 2;
    }

    //先剔除已离开的区域，再处理当帧可容纳的可见分块。
    fn sync_batch<T: Sync>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: &World<T>,
        views: Views<'_>,
        has_surface: impl Fn(&T) -> bool,
        build: impl Fn(usize, &T) -> (MeshData, MeshData) + Sync,
        mut release: impl FnMut(usize),
        budget: &mut UploadBudget,
    ) {
        if self.world != Some(world.id()) {
            *self = Self { world: Some(world.id()), ..Self::default() };
        }
        let grid = world.grid();
        let mut released = false;
        for region in grid.regions() {
            let key = region.key();
            let (lo, hi) = region.bounds();
            let (lo, hi) = (lo.as_vec3(), hi.as_vec3());
            let resident = self.resident.contains(&key);
            if views.in_range(lo, hi, resident) {
                if !resident {
                    self.resident.insert(key);
                    //只在首次入队时排除空块。已驻留块变空时仍须移除旧网格。
                    self.pending.extend(region.indices().filter(|&i| has_surface(&world[i])));
                }
            } else if resident {
                self.resident.remove(&key);
                released = true;
                for i in region.indices() {
                    self.pending.remove(&i);
                    for mesh in [self.solids.remove(&i), self.water.remove(&i)].into_iter().flatten() {
                        self.buffer_bytes -= buffer_bytes(&mesh);
                    }
                    release(i);
                }
            }
        }
        if released {
            self.ready.retain(|(i, ..)| self.resident.contains(&grid.region_key(*i)));
        }
        if budget.chunks == 0 || budget.bytes == 0 { return; }
        //积压时先消化已生成的网格，限制临时内存。主画面优先于阴影和预加载区域。
        if self.ready.is_empty() && !self.pending.is_empty() {
            let side = Vec3::splat(CHUNK_SIZE as f32);
            let mut batch: Vec<_> = self.pending.iter().map(|&i| {
                let lo = Vec3::from_array(grid.coords(i).map(|n| n as f32)) * side;
                (views.priority(lo, lo + side), i)
            }).collect();
            if batch.len() > budget.chunks {
                batch.select_nth_unstable(budget.chunks);
                batch.truncate(budget.chunks);
            }
            batch.sort_unstable();
            //只剩外围预取时降低生成量，给镜头移动和模型加载留出时间。
            let visible = batch.partition_point(|&((tier, _), _)| tier < 2);
            batch.truncate(visible.max(UploadBudget::CHUNKS / 4));
            for &(_, i) in &batch { self.pending.remove(&i); }
            let rebuilt: Vec<_> = batch.par_iter().map(|&(_, i)| {
                let (solid, water) = build(i, &world[i]);
                (i, solid, water)
            }).collect();
            self.ready.extend(rebuilt);
        }
        while let Some((_, solid, water)) = self.ready.front() {
            let size = |data: &MeshData| std::mem::size_of_val(data.vertices.as_slice()) + std::mem::size_of_val(data.indices.as_slice());
            let bytes = size(solid) + size(water);
            //单个超大分块独占一帧，避免永久排队。地表和水面始终一起提交。
            if budget.chunks == 0 { break; }
            if bytes > budget.bytes && budget.bytes != UploadBudget::BYTES {
                budget.bytes = 0;
                break;
            }
            budget.chunks -= 1;
            budget.bytes = budget.bytes.saturating_sub(bytes);
            let (i, solid, water) = self.ready.pop_front().unwrap();
            for (cache, data, label) in
                [(&mut self.solids, solid, "terrain_chunk"), (&mut self.water, water, "water_chunk")]
            {
                if data.indices.is_empty() {
                    if let Some(old) = cache.remove(&i) {
                        self.buffer_bytes -= buffer_bytes(&old);
                    }
                } else if let Some(mesh) = cache.get_mut(&i) {
                    self.buffer_bytes -= buffer_bytes(mesh);
                    mesh.update(device, queue, &data);
                    self.buffer_bytes += buffer_bytes(mesh);
                } else {
                    let mesh = GpuMesh::allocate(device, &data, label, wgpu::BufferUsages::COPY_DST);
                    self.buffer_bytes += buffer_bytes(&mesh);
                    cache.insert(i, mesh);
                }
            }
        }
    }

    //按当帧实际用量给模型和剖面留出空间，少量外围预取不限制其他资源。
    pub fn upload_busy(&self) -> bool {
        self.upload_busy
    }

    //检查是否仍有未生成或未上传的区块。
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty() || !self.ready.is_empty()
    }

    //进场时只等主视图、投影和倒影所需的网格，外围预取留在后续帧。
    pub fn view_ready<T>(&self, world: &World<T>, views: Views<'_>) -> bool {
        let side = Vec3::splat(CHUNK_SIZE as f32);
        self.pending.iter().chain(self.ready.iter().map(|(i, ..)| i)).all(|&i| {
            let lo = Vec3::from_array(world.grid().coords(i).map(|n| n as f32)) * side;
            !views.intersects(lo, lo + side)
        })
    }

    //按稳定的区块编号提交实体，避免每帧重排。
    pub fn solids(&self) -> &BTreeMap<usize, GpuMesh> {
        &self.solids
    }

    //水面独立生成，供镜像和透明通道复用。
    pub fn water(&self) -> &BTreeMap<usize, GpuMesh> {
        &self.water
    }
}
