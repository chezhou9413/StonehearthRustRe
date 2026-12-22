use sh_assets::i18n as lang;
use std::collections::HashMap;
use std::ops::Range;

use glam::Vec3;
use rayon::prelude::*;
use sh_assets::AssetDatabase;
use sh_assets::cubemitter::{CubemitterDef, ParticleMesh};
use sh_assets::qb::QbModel;

use crate::mesh::{InstanceRaw, MeshData, build_qb_matrix_mesh, build_unit_box_mesh};
use ironvoxel_render::pipeline::ParticleLayer;
use crate::renderer::GpuMesh;
use super::CubParticle;

//每块独立更新和剔除，块数随发射量增长。
const BLOCK_LEN: usize = 1024;

//保留连续的粒子与对应的可见实例，空块回收给后续发射使用。
#[derive(Default)]
struct Block {
    live: Vec<CubParticle>,
    visible: Vec<InstanceRaw>,
}

//同一材质和形状的粒子共用一个绘制批次。
#[derive(Default)]
struct Batch {
    mesh: usize,
    blocks: Vec<Block>,
    instances: Vec<InstanceRaw>,
    range: Range<u32>,
}

impl Batch {
    //小批次在当前线程直接处理。
    fn for_each_block(&mut self, visit: impl Fn(&mut Block) + Send + Sync) {
        if self.blocks.len() > 1 {
            self.blocks.par_iter_mut().for_each(visit);
        } else if let Some(block) = self.blocks.first_mut() {
            visit(block);
        }
    }
}

//发射器在加载时绑定批次，粒子出生后留在同一批次直到消亡。
pub(crate) struct Geometry {
    meshes: Vec<GpuMesh>,
    spare: Vec<Block>,
    batches: [Vec<Batch>; ParticleLayer::ALL.len()],
    slots: Vec<(usize, usize)>,
}

//体素文件可能在编辑场景中远离原点，按所选矩阵的包围盒居中后再应用粒子偏移。
fn build_shape(model: &QbModel, key: &ParticleMesh) -> Result<MeshData, String> {
    let parts = model.matrices.iter().filter(|part| key.matrix.is_empty() || part.name == key.matrix);
    let mut low = Vec3::splat(f32::INFINITY);
    let mut high = Vec3::splat(f32::NEG_INFINITY);
    for part in parts.clone() {
        let start = part.pos.as_vec3();
        low = low.min(start);
        high = high.max(start + Vec3::from_array(part.size.map(|n| n as f32)));
    }
    if !low.is_finite() {
        return Err(lang::trf("client.vfx.particle_model_missing_matrix", &[format_args!("{}", key.file), format_args!("{}", key.matrix)]));
    }
    let pivot = (low + high) * Vec3::new(0.5, 0.5, -0.5);
    let mut mesh = MeshData::default();
    for part in parts {
        crate::model_cache::append_mesh(&mut mesh, &build_qb_matrix_mesh(part, pivot));
    }
    if mesh.indices.is_empty() {
        return Err(lang::trf("client.vfx.particle_model_other_organiser_drawable", &[format_args!("{}", key.file), format_args!("{}", key.matrix)]));
    }
    Ok(mesh)
}

impl Geometry {
    //同一文件只解析一次，波纹等多矩阵动画分别上传每个实际引用的形状。
    pub(super) fn load(device: &wgpu::Device, assets: &AssetDatabase, defs: &[CubemitterDef]) -> Result<Self, String> {
        let cube = GpuMesh::upload(device, &build_unit_box_mesh(0.0), "particle_cube");
        let mut geometry = Self {
            meshes: vec![cube],
            spare: Vec::new(),
            batches: Default::default(),
            slots: Vec::with_capacity(defs.len()),
        };
        geometry.batches[ParticleLayer::Shaded as usize].push(Batch::default());
        geometry.batches[ParticleLayer::AddBloom as usize].push(Batch::default());
        let mut models = HashMap::new();
        let mut shapes = HashMap::new();
        for def in defs {
            let layer = match (def.additive, def.bloom) {
                (false, false) => ParticleLayer::Alpha,
                (false, true) => ParticleLayer::AlphaBloom,
                (true, false) => ParticleLayer::Add,
                (true, true) => ParticleLayer::AddBloom,
            } as usize;
            let mesh = if let Some(key) = &def.mesh {
                if let Some(&id) = shapes.get(key) { id } else {
                    let model = match models.entry(&key.file) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => entry.insert(
                            assets.load_qb(&key.file).map_err(|e| lang::trf("client.vfx.loading_particle_models_failed", &[format_args!("{}", key.file), format_args!("{e}")]))?),
                    };
                    let id = geometry.meshes.len();
                    let data = build_shape(model, key)?;
                    geometry.meshes.push(GpuMesh::upload(device, &data, &key.file));
                    shapes.insert(key, id);
                    id
                }
            } else { 0 };
            let batches = &mut geometry.batches[layer];
            let slot = batches.iter().position(|b| b.mesh == mesh).unwrap_or_else(|| {
                batches.push(Batch { mesh, ..Default::default() });
                batches.len() - 1
            });
            geometry.slots.push((layer, slot));
        }
        Ok(geometry)
    }

    //清空上一帧的计数，保留实例缓冲容量。
    pub(super) fn clear(&mut self) {
        for batch in self.batches.iter_mut().flatten() {
            batch.instances.clear();
        }
    }

    //云层与建筑碎块均使用受光方块。
    pub(crate) fn shaded(&mut self) -> &mut Vec<InstanceRaw> {
        &mut self.batches[ParticleLayer::Shaded as usize][0].instances
    }

    //近身战斗的发光线段使用加法方块。
    pub(super) fn combat(&mut self) -> &mut Vec<InstanceRaw> {
        &mut self.batches[ParticleLayer::AddBloom as usize][0].instances
    }

    //发射时就归入目标批次，后续帧只在批内移动，保留透明粒子的出生顺序。
    pub(super) fn push(&mut self, p: CubParticle) {
        let (layer, slot) = self.slots[p.def_idx];
        let blocks = &mut self.batches[layer][slot].blocks;
        if blocks.last().is_none_or(|block| block.live.len() == BLOCK_LEN) {
            blocks.push(self.spare.pop().unwrap_or_default());
        }
        blocks.last_mut().unwrap().live.push(p);
    }

    //仅在时间回退时撤下旧瀑布，普通场景切换直接释放全部粒子。
    pub(super) fn remove_waterfalls(&mut self, ids: &[usize; 4]) {
        for batch in self.batches.iter_mut().flatten() {
            for block in &mut batch.blocks {
                block.live.retain(|p| !ids.contains(&p.def_idx));
            }
        }
    }

    //切换世界时释放战斗高峰留下的缓存。
    pub(super) fn reset(&mut self) {
        for batch in self.batches.iter_mut().flatten() {
            batch.blocks.clear();
        }
        self.spare.clear();
    }

    //运动和过期清理在同一次遍历中完成，少量粒子死亡不会搬移后面整批数据。
    pub(super) fn advance(&mut self, step: impl Fn(&mut CubParticle) + Sync) {
        for batch in self.batches.iter_mut().flatten() {
            batch.for_each_block(|block| block.live.retain_mut(|p| {
                step(p);
                p.age < p.max_age
            }));
            batch.blocks.retain_mut(|block| {
                if !block.live.is_empty() { return true; }
                block.visible.clear();
                self.spare.push(std::mem::take(block));
                false
            });
        }
    }

    //各块独立生成可见实例，跳过不可见粒子，无需预填空实例或再次压缩。
    pub(super) fn collect(&mut self, instance: impl Fn(&CubParticle) -> Option<InstanceRaw> + Sync) {
        for batch in self.batches.iter_mut().flatten() {
            batch.for_each_block(|block| {
                block.visible.clear();
                block.visible.extend(block.live.iter().filter_map(&instance));
            });
        }
    }

    //按原顺序汇总，战斗光带和碎块仍在各自批次最前面，每批只提交一次绘制。
    pub(crate) fn stage(&mut self, staging: &mut Vec<InstanceRaw>) {
        let mut count = 0;
        let mut visible = 0;
        for batch in self.batches.iter_mut().flatten() {
            let start = staging.len() as u32;
            staging.extend_from_slice(&batch.instances);
            for block in &batch.blocks {
                count += block.live.len();
                visible += block.visible.len();
                staging.extend_from_slice(&block.visible);
            }
            batch.range = start..staging.len() as u32;
        }
        sh_assets::profile::count("client.vfx.cumulative_number_particles_updated", count);
        sh_assets::profile::count("client.vfx.accumulation_visible_particles", visible);
    }

    //先绘制透明表面，再叠加光效。同一层只需切换一次管线。
    pub(crate) fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, pipelines: &'a [wgpu::RenderPipeline; ParticleLayer::ALL.len()]) {
        for (batches, pipeline) in self.batches.iter().zip(pipelines) {
            let mut bound = false;
            for batch in batches {
                if batch.range.is_empty() { continue; }
                if !bound { pass.set_pipeline(pipeline); bound = true; }
                let mesh = &self.meshes[batch.mesh];
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..mesh.index_count, 0, batch.range.clone());
            }
        }
    }
}
