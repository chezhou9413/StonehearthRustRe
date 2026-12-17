use std::collections::HashMap;
use std::ops::Range;

use glam::Vec3;
use sh_assets::AssetDatabase;
use sh_assets::cubemitter::{CubemitterDef, ParticleMesh};
use sh_assets::qb::QbModel;

use crate::mesh::{InstanceRaw, MeshData, build_qb_matrix_mesh, build_unit_box_mesh};
use crate::pipeline::ParticleLayer;
use crate::renderer::GpuMesh;

//同一材质和形状的粒子共用一个绘制批次。
#[derive(Default)]
struct Batch {
    mesh: usize,
    instances: Vec<InstanceRaw>,
    range: Range<u32>,
}

//发射器在加载时绑定批次，逐帧只按编号写入实例。
pub(crate) struct Geometry {
    meshes: Vec<GpuMesh>,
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
        return Err(format!("粒子模型 {} 缺少矩阵 {}", key.file, key.matrix));
    }
    let pivot = (low + high) * Vec3::new(0.5, 0.5, -0.5);
    let mut mesh = MeshData::default();
    for part in parts {
        crate::model_cache::append_mesh(&mut mesh, &build_qb_matrix_mesh(part, pivot));
    }
    if mesh.indices.is_empty() {
        return Err(format!("粒子模型 {} 的矩阵 {} 没有可绘制的体素", key.file, key.matrix));
    }
    Ok(mesh)
}

impl Geometry {
    //同一文件只解析一次，波纹等多矩阵动画分别上传每个实际引用的形状。
    pub(super) fn load(device: &wgpu::Device, assets: &AssetDatabase, defs: &[CubemitterDef]) -> Result<Self, String> {
        let cube = GpuMesh::upload(device, &build_unit_box_mesh(0.0), "particle_cube");
        let mut geometry = Self {
            meshes: vec![cube],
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
                            assets.load_qb(&key.file).map_err(|e| format!("加载粒子模型 {} 失败，{e}", key.file))?),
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
        for batch in self.batches.iter_mut().flatten() { batch.instances.clear(); }
    }

    //云层与建筑碎块均使用受光方块。
    pub(crate) fn shaded(&mut self) -> &mut Vec<InstanceRaw> {
        &mut self.batches[ParticleLayer::Shaded as usize][0].instances
    }

    //近身战斗的发光线段使用加法方块。
    pub(super) fn combat(&mut self) -> &mut Vec<InstanceRaw> {
        &mut self.batches[ParticleLayer::AddBloom as usize][0].instances
    }

    //发射器编号与批次的对应关系只在加载时计算。
    pub(super) fn push(&mut self, def: usize, instance: InstanceRaw) {
        let (layer, slot) = self.slots[def];
        self.batches[layer][slot].instances.push(instance);
    }

    //场景与粒子共用同一次实例缓冲上传。
    pub(crate) fn stage(&mut self, staging: &mut Vec<InstanceRaw>) {
        for batch in self.batches.iter_mut().flatten() {
            let start = staging.len() as u32;
            staging.extend_from_slice(&batch.instances);
            batch.range = start..staging.len() as u32;
        }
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
