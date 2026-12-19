use std::collections::HashMap;

use sh_assets::qb::QbMatrix;
use sh_assets::rig::RigSkeleton;

use super::{GpuMesh, MeshData, append_mesh, build_qb_matrix_mesh};

//每个外观保留自己的骨名，相同的局部模型共享显存和绘制批次。
pub(crate) struct BodyPart {
    pub bone_name: String,
    pub mesh: usize,
}

//比较轴心和完整的着色体素，避免把同名但颜色、体型或装备不同的部件合并。
#[derive(Default)]
pub(crate) struct BodyMeshes {
    indices: HashMap<([u32; 3], Vec<QbMatrix>), usize>,
    pub meshes: Vec<GpuMesh>,
}

impl BodyMeshes {
    //居民、旅商和魔像在外观首次出现时逐骨绑定，已存在的部件无需重新建网格。
    pub fn bind(&mut self, device: &wgpu::Device, rig: &RigSkeleton, grouped: HashMap<String, Vec<QbMatrix>>) -> Vec<BodyPart> {
        let mut parts = Vec::with_capacity(grouped.len());
        for (bone_name, matrices) in grouped {
            let pivot = rig.bones.get(&bone_name).copied().unwrap_or(rig.root_pivot);
            let key = (pivot.to_array().map(f32::to_bits), matrices);
            let mesh = if let Some(&id) = self.indices.get(&key) {
                id
            } else {
                let mut data = MeshData::default();
                for matrix in &key.1 {
                    append_mesh(&mut data, &build_qb_matrix_mesh(matrix, pivot));
                }
                if data.indices.is_empty() { continue; }
                let id = self.meshes.len();
                self.meshes.push(GpuMesh::upload(device, &data, &bone_name));
                self.indices.insert(key, id);
                id
            };
            parts.push(BodyPart { bone_name, mesh });
        }
        parts
    }
}
