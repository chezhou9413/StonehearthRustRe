use crate::mesh::{MeshData, VoxelVertex};
use glam::{IVec3, Vec3};
use ironvoxel::{
    CHUNK_SIZE, Chunk, World,
    mesh::{ChunkSamples, greedy_mesh, quad_indices},
};

//按调色板为普通实心地形生成网格，同色平面合并，跨区块计算四角遮蔽。
pub fn solid_mesh<T: Copy + Eq>(
    world: &World<Chunk<T>>,
    index: usize,
    air: T,
    color: impl Fn(T) -> [f32; 3],
) -> MeshData {
    mesh_with_border(world, index, air, color, false, |pos| world.cell(pos))
}

//使用区域局部坐标输出顶点，外圈采样交给完整地图或驻留区域集合。
pub(super) fn mesh_with_border<T: Copy + Eq>(
    world: &World<Chunk<T>>,
    index: usize,
    air: T,
    color: impl Fn(T) -> [f32; 3],
    distant: bool,
    cell: impl Fn(IVec3) -> Option<T>,
) -> MeshData {
    let mut mesh = MeshData::default();
    if matches!(&world[index], Chunk::Uniform(value) if *value == air) {
        return mesh;
    }
    let origin = IVec3::from_array(world.grid().coords(index).map(|n| (n * CHUNK_SIZE) as i32));
    let samples = ChunkSamples::from_chunk(&world[index], |x, y, z| cell(origin + IVec3::new(x, y, z)).unwrap_or(air));
    let filled = |p: IVec3| samples.get(p.x, p.y, p.z) != air;
    greedy_mesh(
        |face, cell| {
            let [x, y, z] = cell;
            let material = samples.get(x, y, z);
            let adjacent = IVec3::from_array(cell) + IVec3::from_array(face.normal);
            if material == air || filled(adjacent) {
                return None;
            }
            //远景不按四角遮蔽切碎同材质平面，边界几何和拾取位置保持一致。
            let ao = if distant { [0; 4] } else { face.ao_levels(|off| filled(adjacent + off)) };
            Some((material, ao))
        },
        |_, (_, ao)| ao == [ao[0]; 4],
        |face, cell, span, (material, ao)| {
            let min = (origin + IVec3::from_array(cell)).as_vec3();
            let corners = face.positions(min, min + Vec3::from_array(span));
            let light = ao.map(|n| 1.0 - n as f32 * 0.15);
            mesh.indices.extend(quad_indices(mesh.vertices.len() as u32, light));
            let normal = face.normal.map(|n| n as f32);
            let color = color(material);
            mesh.vertices.extend(corners.into_iter().zip(light).map(|(position, ao)| VoxelVertex {
                position,
                normal,
                color,
                ao_spec: [ao, 0.0],
            }));
        },
    );
    mesh
}
