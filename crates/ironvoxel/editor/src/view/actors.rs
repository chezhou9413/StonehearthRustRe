use crate::map::{
    Level,
    actors::{Motion, Traveler},
};
use glam::{IVec3, Mat4, Quat, Vec3};
use ironvoxel::{Chunk, ChunkGrid, World, ecs::EntityId};
use ironvoxel_render::{GpuMesh, InstancedDraw, mesh::InstanceRaw, terrain::solid_mesh};

//角色和路线标记各上传一套网格，按可见实体生成实例。
pub(super) struct Models {
    traveler: GpuMesh,
    marker: GpuMesh,
}

impl Models {
    //用单区块调色板搭出带护目镜和背包的勘探员，原点位于双脚之间。
    pub fn new(device: &wgpu::Device) -> Self {
        let grid = ChunkGrid { x: 1, y: 1, z: 1 };
        let mut model = World::generate(grid, |_| Chunk::Uniform(0u8));
        let mut fill = |x, y, z, w, h, d, color| {
            for i in x..x + w {
                for j in y..y + h {
                    for k in z..z + d {
                        model.replace_cell(IVec3::new(i, j, k), color);
                    }
                }
            }
        };
        for x in [1, 5] {
            fill(x, 0, 2, 2, 5, 4, 1);
            fill(x, 0, 2, 2, 2, 5, 2);
        }
        fill(1, 5, 2, 6, 5, 4, 3);
        fill(2, 5, 0, 4, 5, 2, 2);
        for x in [0, 7] {
            fill(x, 5, 2, 1, 5, 4, 3);
            fill(x, 4, 3, 1, 2, 3, 1);
        }
        fill(1, 10, 1, 6, 5, 6, 4);
        fill(1, 11, 6, 6, 2, 1, 1);
        fill(2, 12, 6, 3, 1, 1, 5);
        fill(0, 13, 1, 8, 1, 7, 4);
        fill(3, 13, 7, 2, 2, 1, 5);
        let colors =
            [[0.0; 3], [0.02, 0.06, 0.12], [0.22, 0.095, 0.05], [0.02, 0.62, 0.69], [1.0, 0.44, 0.07], [0.8, 1.0, 1.0]];
        let data = solid_mesh(&model, 0, 0, |v| colors[v as usize]);
        let mut cube = World::generate(grid, |_| Chunk::Uniform(0u8));
        cube.replace_cell(IVec3::ZERO, 1);
        let mark = solid_mesh(&cube, 0, 0, |_| [1.0; 3]);
        Self {
            traveler: GpuMesh::upload(device, &data, "勘探员"), marker: GpuMesh::upload(device, &mark, "路线标记")
        }
    }

    //共用地形渲染原点，远处后台模拟的角色不参与绘制。
    pub fn append<'a>(
        &'a self,
        map: &Level,
        selected: Option<EntityId>,
        instances: &mut Vec<InstanceRaw>,
        draws: &mut Vec<InstancedDraw<'a>>,
    ) {
        let anchor = map.anchor().as_dvec3();
        let local = |p: IVec3| (p.as_dvec3() - anchor).as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        let mut first = instances.len() as u32;
        let mut highlight = None;
        for (&id, body) in map.actors.column::<Traveler>().iter() {
            let mut pos = local(map.actors.positions()[&id]);
            if pos.abs().max_element() > 640.0 {
                continue;
            }
            let motion = map.actors.column::<Motion>().get(&id);
            if let Some(m) = motion
                && let Some(&next) = m.path.front()
            {
                pos = pos.lerp(local(next), m.progress.min(1.0));
            }
            if selected == Some(id) {
                highlight = Some((pos, motion));
            }
            let transform =
                Mat4::from_scale_rotation_translation(Vec3::splat(0.125), Quat::from_rotation_y(body.heading), pos)
                    * Mat4::from_translation(Vec3::new(-4.0, 0.0, -4.0));
            instances.push(InstanceRaw { model: transform.to_cols_array_2d(), tint: Vec3::from_array(body.tint).extend(0.0).to_array() });
        }
        if first < instances.len() as u32 {
            draws.push(InstancedDraw::new(&self.traveler, first..instances.len() as u32));
        }
        let Some((pos, motion)) = highlight else { return };
        first = instances.len() as u32;
        let mut mark = |at: Vec3, size: Vec3, tint| {
            let model = Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, at - size * 0.5);
            instances.push(InstanceRaw { model: model.to_cols_array_2d(), tint });
        };
        let gold = [1.0, 0.68, 0.04, 0.0];
        mark(pos + Vec3::Y * 2.25, Vec3::splat(0.32), gold);
        if let Some(motion) = motion {
            for &p in &motion.path {
                mark(local(p) + Vec3::Y * 0.08, Vec3::new(0.24, 0.09, 0.24), [0.14, 0.95, 0.93, 0.0]);
            }
            let goal = local(motion.target);
            if goal.abs().max_element() < 640.0 {
                mark(goal + Vec3::Y * 0.18, Vec3::new(0.7, 0.13, 0.7), gold);
            }
        }
        draws.push(InstancedDraw::new(&self.marker, first..instances.len() as u32));
    }
}
