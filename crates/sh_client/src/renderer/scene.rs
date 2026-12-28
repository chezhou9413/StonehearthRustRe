use std::collections::{HashMap, HashSet};

use glam::{IVec3, Mat4, Vec3};
use sh_assets::AssetDatabase;
use sh_sim::{CHUNK_SIZE, GameWorld, HarvestKind};

use crate::camera::Frustum;
use crate::map_marks::MiningCut;
use crate::model_cache::ModelCache;

//物体按中心所在的地形块分组，包围盒覆盖整个物体，边缘树冠和跨格家具也能进入候选。
struct Group {
    min: Vec3,
    max: Vec3,
    members: Vec<(usize, Vec3, f32)>,
}

//布局变动时重建该类对象的分块，保留空闲分块的缓冲供下次使用。
#[derive(Default)]
pub(crate) struct Layer {
    stamp: Option<(usize, u64, u64)>,
    groups: Vec<Group>,
    by_cell: HashMap<IVec3, usize>,
    count: usize,
    pub(super) visible: Vec<usize>,
}

impl Layer {
    //索引只保存位置与原数组下标。品质、预约、作物阶段等状态始终读取当前实体。
    fn sync<T>(
        &mut self, objects: &[T], layout: u64, models: u64,
        bounds: impl Fn(&T) -> (Vec3, f32),
    ) -> bool {
        let stamp = (objects.len(), layout, models);
        if self.stamp == Some(stamp) { return false; }
        self.stamp = Some(stamp);
        self.count = 0;
        self.by_cell.clear();
        for (i, object) in objects.iter().enumerate() {
            let (center, radius) = bounds(object);
            let half = Vec3::splat(radius);
            let cell = (center / CHUNK_SIZE as f32).floor().as_ivec3();
            let slot = *self.by_cell.entry(cell).or_insert_with(|| {
                let index = self.count;
                self.count += 1;
                if index == self.groups.len() {
                    self.groups.push(Group { min: center, max: center, members: Vec::new() });
                }
                let group = &mut self.groups[index];
                group.members.clear();
                group.min = center;
                group.max = center;
                index
            });
            let group = &mut self.groups[slot];
            group.min = group.min.min(center - half);
            group.max = group.max.max(center + half);
            group.members.push((i, center, radius));
        }
        true
    }

    //先剔除整块，再对余下对象做视锥和剖切检查。关闭阴影时不计算光源可见性。
    fn collect(&mut self, main: &Frustum, shadow: Option<&Frustum>, allowed: impl Fn(usize) -> bool) {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::collect"));
        self.visible.clear();
        for group in &self.groups[..self.count] {
            let in_main = main.intersects_aabb(group.min, group.max);
            let in_shadow = shadow.filter(|s| s.intersects_aabb(group.min, group.max));
            if !in_main && in_shadow.is_none() { continue; }
            if group.members.len() > 2 && ((in_main && main.contains_aabb(group.min, group.max))
                || in_shadow.is_some_and(|s| s.contains_aabb(group.min, group.max))) {
                self.visible.extend(group.members.iter().filter_map(|&(i, _, _)| allowed(i).then_some(i)));
                continue;
            }
            for &(i, center, radius) in &group.members {
                if ((in_main && main.intersects_sphere(center, radius))
                    || in_shadow.is_some_and(|s| s.intersects_sphere(center, radius))) && allowed(i) {
                    self.visible.push(i);
                }
            }
        }
    }

    //拾取时只展开与射线相交的块，恢复数组次序以保留距离相等时的原有选择规则。
    pub(crate) fn ray_candidates(&self, hit: impl Fn(Vec3, Vec3) -> bool) -> Vec<usize> {
        let mut result = Vec::new();
        for group in &self.groups[..self.count] {
            if !hit(group.min, group.max) { continue; }
            for &(i, center, radius) in &group.members {
                let half = Vec3::splat(radius);
                if hit(center - half, center + half) { result.push(i); }
            }
        }
        result.sort_unstable();
        result
    }
}

//绘制、悬停和点击共用同一份布局。更换地图或模组时整体丢弃。
#[derive(Default)]
pub(crate) struct SceneIndex {
    pub(super) atmosphere: super::atmosphere::Atmosphere,
    //复用可见角色的骨骼矩阵和实例列表，切换世界或模组时随场景释放。
    pub(super) matrices: Vec<super::animation::BodyFrame>,
    pub(super) body_parts: Vec<super::animation::BodyBatch>,
    pub(super) active_bodies: Vec<usize>,
    pub(super) resource_batches: Vec<Vec<crate::mesh::InstanceRaw>>,
    pub(super) active_resources: Vec<sh_sim::ResourceId>,
    pub(super) furniture_batches: Vec<Vec<crate::mesh::InstanceRaw>>,
    pub(super) buildings: super::buildings::Buildings,
    pub nodes: Layer,
    pub(super) node_models: Vec<Mat4>,
    pub items: Layer,
    pub furniture: Layer,
    pub(crate) fixture_models: Vec<Mat4>,
    pub(super) furniture_by_id: HashMap<u32, usize>,
    pub terrain_previews: crate::map_marks::TerrainPreviews,
    pub mining_shells: crate::map_marks::MiningShells,
    pub zone_cells: ironvoxel::coords::FastMap<IVec3, (crate::ui::SelectedTarget, crate::map_marks::Paint)>,
    pub pending_landmarks: Vec<(usize, sh_sim::ResourceId)>,
    pub doors: super::doors::Doors,
    pub building_alerts: crate::activity_overlays::BuildingAlerts,
    pub(super) plots: Layer,
    pub(super) lights: Vec<usize>,
    pub(super) visible_lamps: HashSet<u32>,
    pub marked_items: Vec<usize>,
    pub marked_furniture: Vec<(usize, Vec3)>,
    pub farm_centers: HashMap<u32, (Vec3, usize)>,
}

impl SceneIndex {
    //漫步在绘制前更新，采伐和生长后先同步节点下标与碰撞范围。
    pub(crate) fn sync_nodes(&mut self, world: &GameWorld, models: &ModelCache) {
        let layout = &world.spatial.layout;
        if self.nodes.sync(&world.harvest_nodes, layout.nodes, models.landscape_revision(), |node| {
            let r = match node.kind {
                HarvestKind::Flora { .. } | HarvestKind::Boulder { .. } | HarvestKind::OakTree(_) => models.harvest_radius(node),
                _ => 3.0,
            };
            let center = node.pos + Vec3::Y * (r * 0.45);
            let radius = node.collision_bounds().map_or(r, |(min, max)| {
                r.max((center - min.as_vec3()).abs().max_element())
                    .max((max.as_vec3() - center).abs().max_element())
            });
            (center, radius)
        }) {
            //采空和高亮只改变网格与颜色。首次进入镜头或阴影范围时再计算变换。
            self.node_models.clear();
            self.node_models.resize(world.harvest_nodes.len(), Mat4::ZERO);
        }
    }

    //场景边界既覆盖绘制使用的球体，也覆盖鼠标拾取的碰撞体。
    pub fn sync(&mut self, world: &GameWorld, assets: &AssetDatabase, models: &ModelCache) {
        self.sync_nodes(world, models);
        let layout = &world.spatial.layout;
        if self.items.sync(&world.dropped_items, layout.items, models.resource_revision, |item| {
            let Some(mesh) = models.loaded_resource_mesh(item.kind) else { return (item.pos, 1.5) };
            let scale = world.resources.get(item.kind).iconic_scale;
            let radius = mesh.model_min.abs().max(mesh.model_max.abs()).length() * scale;
            (item.pos, radius.max(1.5))
        }) {
            self.marked_items.clear();
            self.marked_items.extend(world.dropped_items.iter().enumerate()
                .filter_map(|(i, item)| item.clear_requested_by.or(item.loot_requested_by).map(|_| i)));
        }
        if self.furniture.sync(&world.furniture, layout.furniture, 0, |f| {
            let size = assets.catalog.get(&f.uri).map_or(Vec3::ZERO, |entry| entry.footprint_xz.as_vec3());
            let radius = (size * Vec3::new(0.5, 1.0, 0.5)).length();
            (world.resources.fixture_position(&f.uri, f.pos, f.yaw), radius.max(3.0))
        }) {
            self.lights.clear();
            self.fixture_models.clear();
            self.furniture_by_id.clear();
            self.marked_furniture.clear();
            self.pending_landmarks.clear();
            //搬迁图标显示在等候取件的原件上，目标蓝图沿用半透明预览。
            let moving: HashSet<_> = world.furniture.iter().filter_map(|f| match f.delivery {
                sh_sim::installation::Delivery::Relocating(id) => Some(id),
                _ => None,
            }).collect();
            for (i, f) in world.furniture.iter().enumerate() {
                self.furniture_by_id.insert(f.id, i);
                let pos = world.resources.fixture_position(&f.uri, f.pos, f.yaw);
                self.fixture_models.push(crate::model_cache::fixture_transform(assets.catalog.get(&f.uri), pos, f.yaw));
                let kind = world.resources.find(&f.uri);
                if !f.built && let Some(id) = kind && world.resources.get(id).meta.terrain_shape.is_some() {
                    self.pending_landmarks.push((i, id));
                }
                let spec = kind.and_then(|id| world.resources.get(id).meta.furniture.as_ref());
                if f.should_restock || f.opening_pile() || moving.contains(&f.id) {
                    let height = spec.map_or(1, |s| s.collision_max.y.max(1));
                    self.marked_furniture.push((i, pos + Vec3::Y * height as f32));
                }
                let workshop = spec.and_then(|s| s.workshop.as_ref())
                    .is_some_and(|s| s.work_effect.is_some());
                if workshop || f.lamp_mode != sh_sim::building::LampMode::None
                    || f.titan_ward.is_some() {
                    self.lights.push(i);
                }
            }
        }
        if self.plots.sync(&world.farm_plots, layout.plots, 0, |p| (p.world_center(), 2.2)) {
            self.farm_centers.clear();
            for p in &world.farm_plots {
                let (sum, count) = self.farm_centers.entry(p.zone_id).or_default();
                *sum += p.world_center();
                *count += 1;
            }
            for (sum, count) in self.farm_centers.values_mut() { *sum /= *count as f32; }
        }
    }

    //本帧需要准备模型的对象和真正提交的对象使用相同的视锥结果。
    pub(super) fn collect(&mut self, world: &GameWorld, cut: &MiningCut, main: &Frustum, shadow: Option<&Frustum>) {
        self.nodes.collect(main, shadow, |i| cut.entity_visible(world.harvest_nodes[i].cell));
        self.items.collect(main, shadow, |i| cut.entity_visible(world.dropped_items[i].cell));
        self.furniture.collect(main, shadow, |i| cut.entity_visible(world.furniture[i].cell));
        self.plots.collect(main, shadow, |i| cut.entity_visible(world.farm_plots[i].cell));
    }
}
