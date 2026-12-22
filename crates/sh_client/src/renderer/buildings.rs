use sh_assets::i18n::ExpectText as _;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;

use glam::{IVec2, IVec3, Mat4, Vec3};
use sh_sim::{CHUNK_SIZE, ConstructionPhase, ConstructionSite, GameWorld};

use super::{EntitySelection, Frustum, GpuMesh, InstancedDraw, SelectionInstances};
use crate::map_marks::MiningCut;
use crate::mesh::{MeshData, build_site_mesh};
use crate::terrain_vision::{BuildingCut, BuildingVision};
use crate::ui::SelectedTarget;

const HEIGHT: i32 = CHUNK_SIZE as i32;

//每段额外索引上下各一行，用于相邻面的遮挡和环境光采样。
#[derive(Default)]
struct Layer {
    members: Vec<usize>,
    built: Option<GpuMesh>,
    planned: Option<GpuMesh>,
}

//竣工楼层按街区共享显存，保留单栋建筑的轮廓索引。
#[derive(Default)]
struct Block {
    parts: Vec<(u32, usize)>,
    ranges: Vec<(u32, Range<u32>)>,
    mesh: Option<GpuMesh>,
    dirty: bool,
}

impl Block {
    //同一街区的结构和视图变化合并为一次重建。
    fn invalidate(&mut self, key: IVec3, pending: &mut VecDeque<IVec3>) {
        if !self.dirty {
            self.dirty = true;
            pending.push_back(key);
        }
    }
}

//工地独立更新，已完成建筑只在街区成员或剖视遮罩变化时重绘网格。
#[derive(Default)]
pub(super) struct Buildings {
    layout: Option<u64>,
    view: Option<(BuildingVision, IVec2, u64, Option<u32>)>,
    layers: HashMap<u32, Vec<Layer>>,
    active: Vec<u32>,
    blocks: HashMap<IVec3, Block>,
    pending: VecDeque<IVec3>,
}

//同一栋楼的各段保持独立的高度裁剪，水平相邻的房屋合并提交。
fn block_key(site: &ConstructionSite, layer: usize) -> IVec3 {
    let middle = site.origin + site.size / 2;
    IVec3::new(middle.x.div_euclid(2 * HEIGHT), site.origin.y.div_euclid(HEIGHT) + layer as i32,
        middle.z.div_euclid(2 * HEIGHT))
}

//结构变动时重新分段。砌块在蓝图和实体之间切换不改变下标。
fn partition(site: &ConstructionSite, layers: &mut Vec<Layer>) {
    layers.resize_with((site.size.y as usize).div_ceil(CHUNK_SIZE), Layer::default);
    for layer in &mut *layers { layer.members.clear(); }
    for (i, voxel) in site.voxels.iter().enumerate() {
        let y = voxel.world_cell.y - site.origin.y;
        for k in (y - 1).div_euclid(HEIGHT)..=(y + 1).div_euclid(HEIGHT) {
            if let Some(layer) = layers.get_mut(k as usize) { layer.members.push(i); }
        }
    }
}

//复用仍装得下的缓冲，空段释放旧网格。
fn upload(slot: &mut Option<GpuMesh>, data: MeshData, device: &wgpu::Device, queue: &wgpu::Queue) {
    if data.indices.is_empty() {
        *slot = None;
    } else if let Some(mesh) = slot {
        mesh.update(device, queue, &data);
    } else {
        *slot = Some(GpuMesh::allocate(device, &data, "building", wgpu::BufferUsages::COPY_DST));
    }
}

impl Buildings {
    //街区以稳定编号引用楼层，删除前面的建筑不会触发整座城市重新上传。
    fn regroup(&mut self, world: &GameWorld) {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::regroup"));
        self.layers.retain(|&id, _| world.building_index(id).is_some());
        self.active.clear();
        let mut parts = HashMap::<IVec3, Vec<(u32, usize)>>::new();
        for site in &world.buildings {
            if site.phase != ConstructionPhase::Completed {
                self.active.push(site.id);
                continue;
            }
            for i in 0..(site.size.y as usize).div_ceil(CHUNK_SIZE) {
                parts.entry(block_key(site, i)).or_default().push((site.id, i));
            }
        }
        self.blocks.retain(|key, _| parts.contains_key(key));
        self.pending.retain(|key| parts.contains_key(key));
        for (key, members) in parts {
            let block = self.blocks.entry(key).or_default();
            if block.parts != members {
                block.parts = members;
                //旧网格的选取范围可能仍引用已经拆除的建筑。
                block.mesh = None;
                block.ranges.clear();
                block.invalidate(key, &mut self.pending);
            }
        }
    }

    //原地施工只看未竣工列表，透视相机跨格时再由每栋楼判断遮罩是否变化。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sync(&mut self, world: &mut GameWorld, device: &wgpu::Device, queue: &wgpu::Queue,
        cut: &mut BuildingCut, ground: &MiningCut, mode: BuildingVision, eye: Vec3, edited: Option<u32>) {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::sync"));
        let layout = world.spatial.layout.buildings;
        let changed = self.layout != Some(layout);
        if changed {
            self.layout = Some(layout);
            cut.retain(world);
            self.regroup(world);
        }
        let camera = if mode == BuildingVision::Xray {
            IVec2::new(eye.x.floor() as i32, eye.z.floor() as i32)
        } else { IVec2::ZERO };
        let view = (mode, camera, ground.visibility_revision, edited);
        let all = changed || self.view != Some(view);
        self.view = Some(view);
        let count = if all { world.buildings.len() } else { world.unfinished_building_indices().len() };
        for k in 0..count {
            let i = if all { k } else { world.unfinished_building_indices()[k] };
            let site = &mut world.buildings[i];
            if !all && !site.mesh_dirty && site.changed_rows.is_empty() { continue; }
            let view_changed = cut.update(site, mode, eye, ground, edited == Some(site.id) && site.phase == ConstructionPhase::Completed);
            let layers = self.layers.entry(site.id).or_default();
            let reshape = site.mesh_dirty || layers.is_empty();
            if reshape { partition(site, layers); }
            let full = reshape || view_changed;
            for (n, layer) in layers.iter_mut().enumerate() {
                if site.phase == ConstructionPhase::Completed {
                    if full || layer.built.is_some() || layer.planned.is_some() || !site.changed_rows.is_empty() {
                        let key = block_key(site, n);
                        let block = self.blocks.get_mut(&key).expect_text("client.renderer.completed_floor_must_registered");
                        block.invalidate(key, &mut self.pending);
                        layer.built = None;
                        layer.planned = None;
                    }
                    continue;
                }
                let y = site.origin.y + n as i32 * HEIGHT;
                if !full && !site.changed_rows.iter().any(|&v| v >= y - 1 && v <= y + HEIGHT) { continue; }
                for (placed, slot) in [(true, &mut layer.built), (false, &mut layer.planned)] {
                    let data = build_site_mesh(site, cut.cells(site.id), placed, y..y + HEIGHT, &layer.members);
                    upload(slot, data, device, queue);
                }
            }
            site.mesh_dirty = false;
            site.changed_rows.clear();
        }
        //按入队顺序重建竣工街区，连续移动镜头时也能轮到后面的楼层。
        for _ in 0..4 {
            let Some(key) = self.pending.pop_front() else { break; };
            let block = self.blocks.get_mut(&key).expect_text("client.renderer.completed_floor_must_registered");
            let mut merged = MeshData::default();
            block.ranges.clear();
            for &(id, n) in &block.parts {
                let site = world.building(id).expect_text("client.renderer.block_must_quote_existing_building");
                let y = site.origin.y + n as i32 * HEIGHT;
                let data = build_site_mesh(site, cut.cells(id), true, y..y + HEIGHT, &self.layers[&id][n].members);
                if data.indices.is_empty() { continue; }
                let start = merged.indices.len() as u32;
                if start == 0 {
                    merged = data;
                } else {
                    let offset = merged.vertices.len() as u32;
                    merged.vertices.extend(data.vertices);
                    merged.indices.extend(data.indices.into_iter().map(|idx| idx + offset));
                }
                block.ranges.push((id, start..merged.indices.len() as u32));
            }
            upload(&mut block.mesh, merged, device, queue);
            block.dirty = false;
        }
    }

    //蓝图只提交剩余的半透明砌块。
    pub(super) fn planned(&self, id: u32) -> impl Iterator<Item = &GpuMesh> {
        self.layers[&id].iter().filter_map(|layer| layer.planned.as_ref())
    }

    //主视野和阴影视野分别裁剪，选中单栋建筑时复用街区网格。
    pub(super) fn draw<'a>(&'a self, main: &Frustum, shadow: Option<&Frustum>, selection: EntitySelection,
        highlighted: &mut SelectionInstances<'a>, draws: &mut Vec<InstancedDraw<'a>>, shadows: &mut Vec<InstancedDraw<'a>>) {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::draw"));
        let mut submit = |mesh: &'a GpuMesh| {
            if shadow.is_some_and(|s| s.intersects_aabb(mesh.model_min, mesh.model_max)) {
                shadows.push(InstancedDraw::new(mesh, 0..1));
            }
            let visible = main.intersects_aabb(mesh.model_min, mesh.model_max);
            if visible { draws.push(InstancedDraw::new(mesh, 0..1)); }
            visible
        };
        for block in self.blocks.values() {
            let Some(mesh) = &block.mesh else { continue; };
            if !submit(mesh) { continue; }
            for (id, indices) in &block.ranges {
                if let Some(color) = selection.color(SelectedTarget::Building(*id)) {
                    highlighted.push_range(mesh, indices.clone(), Mat4::IDENTITY, color);
                }
            }
        }
        for &id in &self.active {
            for mesh in self.layers[&id].iter().filter_map(|layer| layer.built.as_ref()) {
                if submit(mesh) && let Some(color) = selection.color(SelectedTarget::Building(id)) {
                    highlighted.push(mesh, Mat4::IDENTITY, color);
                }
            }
        }
    }
}
