use std::{collections::HashMap, sync::Arc};
use glam::Vec3;
use sh_assets::{AssetDatabase, palette::{BiomeKind, Season}};
use sh_sim::{GameWorld, HarvestKind, HarvestNode};

use super::{GpuMesh, ModelCache, harvest_bucket};

//固定批次放当季外观，过渡期间只有模型不同的植株才会用到上一季批次。
pub(super) struct Landscape {
    key: Option<(BiomeKind, Season)>,
    meshes: Vec<Option<Arc<GpuMesh>>>,
    far_trees: HashMap<String, Arc<GpuMesh>>,
    distant: Vec<Option<Arc<GpuMesh>>>,
    previous: Vec<usize>,
    surfaces: HashMap<String, Arc<[Vec3]>>,
    batches: Vec<Option<Arc<[Vec3]>>>,
    revision: u64,
    threshold: u32,
    seed: u32,
    progress: f32,
    colors: [[f32; 4]; 6],
}

impl Landscape {
    //切换地图前也保留各基础批次，供鼠标命中查询。
    pub(super) fn new(count: usize) -> Self {
        Self { surfaces: HashMap::new(), batches: vec![None; count], key: None, meshes: vec![None; count], previous: (0..count).collect(),
            far_trees: HashMap::new(), distant: vec![None; count],
            revision: 0, threshold: u32::MAX, seed: 0, progress: 0.0, colors: [[0.0; 4]; 6] }
    }

    //相同地图和实体在所有客户端使用同一切换时点，不消耗模拟随机数。
    fn batch(&self, node: &HarvestNode) -> usize {
        let base = harvest_bucket(node.kind, node.depleted);
        if self.threshold == u32::MAX || self.previous[base] == base { return base; }
        let mut x = (node.id ^ self.seed).wrapping_mul(0x9e37_79b9);
        x = (x ^ (x >> 16)).wrapping_mul(0x85eb_ca6b);
        if (x ^ (x >> 13)) <= self.threshold { base } else { self.previous[base] }
    }
}

//地形随刷新逐渐变色，树木只在夜间换叶，过渡结束时全部完成。
fn transition(world: &GameWorld, assets: &AssetDatabase) -> (f32, u32) {
    let c = &assets.vanilla.constants;
    let rules = c.season_transition;
    let start = assets.vanilla.ecology.biome(world.biome).season_config(world.season).start_day;
    let date = &world.calendar;
    let days = (date.day_in_year + sh_sim::calendar::DAYS_PER_YEAR - start) % sh_sim::calendar::DAYS_PER_YEAR;
    let hour = f64::from(date.hour);
    let duration = f64::from(rules.duration);
    if f64::from(days) * 24.0 + hour >= duration { return (1.0, u32::MAX); }
    //用同一条时间轴上的整次刷新计算树色，避免逐帧减余数时在日出边界反复切换。
    let interval = f64::from(rules.interval);
    let start_hour = f64::from(c.start_hour);
    let midnight = f64::from(date.elapsed_days) * 24.0;
    let step = ((midnight + hour - start_hour) / interval).floor();
    let sampled = start_hour + step * interval;
    let age = sampled - midnight + f64::from(days) * 24.0;
    let time = sampled.rem_euclid(24.0);
    let dawn = f64::from(c.sunrise_hour);
    let leaf_age = if (dawn..f64::from(c.sunset_hour)).contains(&time) {
        age - (((time - dawn) / interval).floor() + 1.0) * interval
    } else { age };
    ((age.max(0.0) / duration) as f32, (leaf_age.max(0.0) / duration * f64::from(u32::MAX)) as u32)
}

pub(super) const BERRY: [&str; 2] = [
    "stonehearth/entities/plants/berry_bush/berry_bush.qb",
    "stonehearth/entities/plants/berry_bush/berry_bush_empty.qb",
];
pub(super) const SILKWEED: [&str; 2] = [
    "stonehearth/entities/plants/silkweed/silkweed/silkweed.qb",
    "stonehearth/entities/plants/silkweed/silkweed/silkweed_harvested.qb",
];

//场景中使用预载网格的任务植株也要显示当前采集状态。
pub(crate) fn harvest_portrait<'a>(assets: &'a AssetDatabase, world: &GameWorld, node: &HarvestNode) -> Option<&'a str> {
    landscape_model(assets, node.kind, world.biome, world.season, node.depleted).or_else(|| match node.kind {
        HarvestKind::GiftBerry | HarvestKind::BerryBush => Some(BERRY[node.depleted as usize]),
        HarvestKind::Sugarbell | HarvestKind::Silkweed => Some(SILKWEED[node.depleted as usize]),
        _ => None,
    })
}

//选中框和场景共用同一份植株、季节和采空外观。
fn landscape_model(assets: &AssetDatabase, kind: HarvestKind, biome: BiomeKind,
    season: Season, depleted: bool) -> Option<&str> {
    let entity = kind.landscape(&assets.resources, biome);
    match kind {
        HarvestKind::EvilRoot => Some("stonehearth/entities/corruption/root_of_evil/root_of_evil.qb"),
        HarvestKind::Bramble(0) => Some("stonehearth/entities/corruption/bramble/sprout/bramble_sprout.qb"),
        HarvestKind::Bramble(1) => Some("stonehearth/entities/corruption/bramble/stem/bramble_stem_1.qb"),
        HarvestKind::Bramble(2) => Some("stonehearth/entities/corruption/bramble/stem/bramble_stem_2.qb"),
        HarvestKind::Bramble(3) => Some("stonehearth/entities/corruption/bramble/bramble_1.qb"),
        HarvestKind::Bramble(4) => Some("stonehearth/entities/corruption/bramble/bramble_2.qb"),
        HarvestKind::OakTree(v) => Some(entity.and_then(|e| e.appearance(biome, season, depleted))
            .unwrap_or_else(|| super::oak_tree_qb_path(season, v % 3))),
        _ => entity.and_then(|e| e.appearance(biome, season, depleted)),
    }
}

impl ModelCache {
    //缓存两季模型的共享引用，普通帧只更新全图换季比例。
    pub fn sync_landscape(&mut self, device: &wgpu::Device, assets: &AssetDatabase, world: &GameWorld) {
        let (biome, season) = (world.biome, world.season);
        self.landscape.seed = world.world_seed;
        let (progress, threshold) = transition(world, assets);
        self.landscape.threshold = threshold;
        let last = Season::ALL[(season as usize + 3) % 4];
        if self.landscape.key != Some((biome, season)) || progress != self.landscape.progress {
            self.landscape.progress = progress;
            let from = assets.palette(biome, last);
            let to = assets.palette(biome, season);
            self.landscape.colors = sh_sim::VoxelMaterial::GRASSES.map(|mat| {
                let prev = mat.color_srgb(from);
                let next = mat.color_srgb(to);
                let rgb = std::array::from_fn(|i| {
                    (prev[i] as f32 * (1.0 - progress) + next[i] as f32 * progress).round() as u8
                });
                let [r, g, b] = sh_assets::color_map::srgb_to_linear(rgb);
                [r, g, b, 1.0]
            });
        }
        if self.landscape.key == Some((biome, season)) { return; }
        //分帧预备两季模型。整批就绪后再切换，避免逐棵更新时反复重建空间索引。
        let mut budget = 4;
        let mut meshes = vec![None; self.harvest_models.len()];
        let mut distant = vec![None; self.harvest_models.len()];
        let mut batches = vec![None; self.harvest_models.len()];
        let mut previous_indices = Vec::with_capacity(self.harvest_models.len());
        for i in 0..self.harvest_models.len() {
            let (kind, depleted) = self.harvest_models[i];
            let path = |season| landscape_model(assets, kind, biome, season, depleted);
            let current = path(season);
            let previous = path(last);
            for path in [current, previous].into_iter().flatten() {
                let tree = kind.is_tree();
                if self.has_entity_mesh(path) && (!tree || self.landscape.surfaces.contains_key(path)) { continue; }
                if budget == 0 { return; }
                if tree {
                    self.load_tree(device, assets, path);
                } else {
                    self.ensure_qb_mesh(device, assets, path);
                }
                budget -= 1;
            }
            batches[i] = current.and_then(|p| self.landscape.surfaces.get(p).cloned());
            meshes[i] = current.and_then(|p| self.entity_meshes[p].clone());
            distant[i] = current.and_then(|p| self.landscape.far_trees.get(p).cloned());
            if previous != current && let Some(mesh) = previous.and_then(|p| self.entity_meshes[p].clone()) {
                previous_indices.push(meshes.len());
                meshes.push(Some(mesh));
                distant.push(previous.and_then(|p| self.landscape.far_trees.get(p).cloned()));
                batches.push(previous.and_then(|p| self.landscape.surfaces.get(p).cloned()));
            } else {
                previous_indices.push(i);
            }
        }
        self.landscape.key = Some((biome, season));
        self.landscape.revision = self.landscape.revision.wrapping_add(1);
        self.landscape.meshes = meshes;
        self.landscape.distant = distant;
        self.landscape.batches = batches;
        self.landscape.previous = previous_indices;
    }

    //只有群系或季节改变时才需要重算植株的空间边界。
    pub fn landscape_revision(&self) -> u64 { self.landscape.revision }

    //顶点按地层取色，无需在换季时重新生成地形网格。
    pub fn grass_colors(&self) -> [[f32; 4]; 6] { self.landscape.colors }

    //每个树模型只在加载时提取外露体素。顶点与渲染共用同一次解码和底面中心。
    fn load_tree(&mut self, device: &wgpu::Device, assets: &AssetDatabase, path: &str) {
        let data = match super::centered_qb_data(assets, path) {
            Ok(data) => data,
            Err(e) => {
                log::warn!("无法加载树木模型 {path}，{e}");
                self.entity_meshes.insert(path.into(), None);
                self.landscape.surfaces.insert(path.into(), Arc::from([]));
                return;
            }
        };
        let mut cells: Vec<_> = data.vertices.chunks_exact(4).map(|face| {
            //面中心沿法线退半个模型体素，以二倍坐标去掉同一体素的重复面。
            let p = Vec3::from(face[0].position) + Vec3::from(face[2].position) - Vec3::from(face[0].normal);
            p.round().as_ivec3().to_array()
        }).collect();
        cells.sort_unstable();
        cells.dedup();
        let points: Arc<[Vec3]> = cells.into_iter().map(|p| glam::IVec3::from(p).as_vec3() * 0.5).collect();
        self.landscape.surfaces.insert(path.into(), points);
        if let Some(far) = super::distant_mesh(device, &data, data.indices.len(), path) {
            self.landscape.far_trees.insert(path.into(), Arc::new(far));
        }
        self.entity_meshes.entry(path.into()).or_insert_with(|| Some(Arc::new(GpuMesh::upload(device, &data, path))));
    }

    //行走和绘制按同一进度切换每棵树的季节外观。
    pub(crate) fn tree_surface(&self, batch: usize) -> Option<&[Vec3]> {
        self.landscape.batches[batch].as_deref()
    }

    //上一季和本季取并集，分批换叶时不重建空间索引。
    pub fn harvest_radius(&self, node: &HarvestNode) -> f32 {
        let index = harvest_bucket(node.kind, node.depleted);
        let radius = |i| {
            let Some(mesh) = self.harvest_batch_mesh(i) else { return 0.0 };
            mesh.model_min.abs().max(mesh.model_max.abs()).length()
        };
        let previous = self.landscape.previous[index];
        let mut r = radius(index);
        if previous != index { r = r.max(radius(previous)); }
        r * node.scale
    }

    //选取与绘制使用同一棵树的换季进度。
    pub fn harvest_mesh(&self, node: &HarvestNode) -> Option<&GpuMesh> {
        self.harvest_batch_mesh(self.landscape.batch(node))
    }

    //批次包含所有有可见差异的上季模型。
    pub fn harvest_batch_count(&self) -> usize { self.landscape.meshes.len() }

    //季节混合先决定树种和色板，再按距离选择对应网格。
    pub fn distant_tree(&self, index: usize) -> Option<&GpuMesh> {
        self.landscape.distant[index].as_deref()
    }

    //可见植株每帧只做整数索引与切换时点比较。
    pub fn harvest_batch(&self, node: &HarvestNode) -> usize { self.landscape.batch(node) }

    //当前批次可能是满株、采空或上季外观。
    pub fn harvest_batch_mesh(&self, index: usize) -> Option<&GpuMesh> {
        if let Some(mesh) = &self.landscape.meshes[index] { return Some(mesh); }
        let (kind, depleted) = self.harvest_models[index];
        let season = self.landscape.key.map_or(Season::Summer, |(_, season)| season);
        self.base_harvest_mesh(kind, depleted, season)
    }
}
