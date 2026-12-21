use super::*;
use crate::terrain_vision::TerrainMode;
use sh_sim::CHUNK_SIZE;
use std::collections::HashSet;

//剖面独立于地表网格，退出切层直接恢复地表，切换高度时淘汰旧任务。
#[derive(Default)]
pub(super) struct CutMeshes {
    mode: TerrainMode,
    pending: HashSet<usize>,
    chunks: BTreeMap<usize, (Option<GpuMesh>, Option<GpuMesh>)>,
}

impl CutMeshes {
    //空网格也记录为已处理，开挖或水位变化后才需要重新计算。
    pub(super) fn invalidate(&mut self, dirty: &[usize]) {
        if self.mode == TerrainMode::Normal { return; }
        for &i in dirty {
            if self.chunks.remove(&i).is_some() || matches!(self.mode, TerrainMode::Underground(_)) {
                self.pending.insert(i);
            }
        }
    }

    //切面实体参与主视图和投影。
    pub(super) fn solids(&self) -> impl Iterator<Item = &GpuMesh> {
        self.chunks.values().filter_map(|(solid, _)| solid.as_ref())
    }

    //选择反射高度和绘制水面都只看主视锥，镜像中的水不能反过来影响选面。
    pub(super) fn water<'a>(&'a self, regular: &'a BTreeMap<usize, GpuMesh>, world: &'a GameWorld,
        cut: &'a crate::map_marks::MiningCut, view: &'a Frustum) -> impl Iterator<Item = &'a GpuMesh> {
        regular.iter().filter_map(|(&i, mesh)| cut.uses_base(world.terrain.chunks()[i].coord.y).then_some(mesh))
            .chain(self.chunks.values().filter_map(|(_, water)| water.as_ref()))
            .filter(|mesh| view.intersects_aabb(mesh.model_min, mesh.model_max))
    }
}

impl VulkanRenderer {
    //先处理镜头中心，再补边缘和阴影，避免房主一次切层占用整张地图的网格生成时间。
    pub(super) fn sync_cut_meshes(&mut self, world: &GameWorld, assets: &AssetDatabase,
        main: &Frustum, shadow: Option<&Frustum>, target: Vec3) {
        const BATCH: usize = 96;
        let cache = &mut self.cut_meshes;
        let cut = &self.mining_cut;
        let terrain = &world.terrain;
        if cache.mode != cut.mode() {
            cache.mode = cut.mode();
            cache.chunks.clear();
            cache.pending.clear();
            let layer = terrain.chunks_x * terrain.chunks_z;
            match cache.mode {
                TerrainMode::Normal => return,
                TerrainMode::Slice(h) => {
                    let first = h as usize / CHUNK_SIZE * layer;
                    cache.pending.extend(first..(first + layer).min(terrain.chunks().len()));
                }
                TerrainMode::Underground(_) => {
                    cache.pending.extend(terrain.chunks().iter().enumerate()
                        .filter_map(|(i, c)| (!cut.chunk_hidden(c.coord)).then_some(i)));
                }
            }
        }
        if cache.pending.is_empty() { return; }
        let size = Vec3::splat(CHUNK_SIZE as f32);
        let mut visible: Vec<_> = cache.pending.iter().filter_map(|&i| {
            let chunk = &terrain.chunks()[i];
            let lo = chunk.coord.as_vec3() * size;
            let hi = lo + size;
            let onscreen = main.intersects_aabb(lo, hi);
            if !onscreen && !shadow.is_some_and(|f| f.intersects_aabb(lo, hi)) { return None; }
            Some((!onscreen, target.distance_squared(lo + size * 0.5) as u32, i))
        }).collect();
        if visible.len() > BATCH {
            visible.select_nth_unstable(BATCH);
            visible.truncate(BATCH);
        }
        let palette = assets.palette(world.biome, sh_assets::palette::Season::Spring);
        let meshes: Vec<_> = visible.par_iter().map(|&(_, _, i)| {
            let (solid, water) = build_chunk_mesh(world, &terrain.chunks()[i], palette, cut, true);
            (i, solid, water)
        }).collect();
        let upload = |mesh: &MeshData| (!mesh.indices.is_empty()).then(|| GpuMesh::upload(&self.device, mesh, "terrain_cut"));
        for (i, solid, water) in meshes {
            cache.pending.remove(&i);
            cache.chunks.insert(i, (upload(&solid), upload(&water)));
        }
    }
}
