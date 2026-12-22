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
    mesh_with_border(world, index, air, color, Detail::Near, |pos| world.cell(pos))
}

//只简化绘制快照，存档、寻路和碰撞始终读取原始体素。
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Detail {
    #[default]
    Near,
    Middle,
    Far,
}

impl Detail {
    //跨越整段滞回带才换档，快速跳转可以直接越过中景。
    pub(super) fn at(self, distance: f32) -> Self {
        if distance > if self == Self::Far { 272.0 } else { 304.0 } {
            Self::Far
        } else if distance > if self == Self::Near { 176.0 } else { 144.0 } {
            Self::Middle
        } else {
            Self::Near
        }
    }
}

//远景按 2³ 或 4³ 格合并内部体素，保留外壳一格，邻块换档时边界采样仍然一致。
fn simplify<T: Copy + Eq>(samples: &mut ChunkSamples<T>, air: T, stride: usize) {
    const END: usize = CHUNK_SIZE - 1;
    let ranges = || (1..END).step_by(stride).map(|i| i..(i + stride).min(END));
    for y in ranges() {
        for z in ranges() {
            for x in ranges() {
                let mut solid = 0;
                let mut material = air;
                for j in y.clone() {
                    for k in z.clone() {
                        for i in x.clone() {
                            let m = samples.get(i as i32, j as i32, k as i32);
                            if m != air {
                                material = m;
                                solid += 1;
                            }
                        }
                    }
                }
                if solid * 2 < x.len() * y.len() * z.len() { material = air; }
                for j in y.clone() {
                    for k in z.clone() {
                        let base = ((j + 1) * ironvoxel::mesh::SAMPLE_SIDE + k + 1) * ironvoxel::mesh::SAMPLE_SIDE + 1;
                        samples.cells[base + x.start..base + x.end].fill(material);
                    }
                }
            }
        }
    }
}

//使用区域局部坐标输出顶点，外圈采样交给完整地图或驻留区域集合。
pub(super) fn mesh_with_border<T: Copy + Eq>(
    world: &World<Chunk<T>>,
    index: usize,
    air: T,
    color: impl Fn(T) -> [f32; 3],
    detail: Detail,
    cell: impl Fn(IVec3) -> Option<T>,
) -> MeshData {
    let mut mesh = MeshData::default();
    if matches!(&world[index], Chunk::Uniform(value) if *value == air) {
        return mesh;
    }
    let origin = IVec3::from_array(world.grid().coords(index).map(|n| (n * CHUNK_SIZE) as i32));
    let mut samples = ChunkSamples::from_chunk(&world[index], |x, y, z| cell(origin + IVec3::new(x, y, z)).unwrap_or(air));
    if matches!(world[index], Chunk::Uniform(_)) {
        if !samples.cells.contains(&air) { return mesh; }
    } else if detail != Detail::Near {
        simplify(&mut samples, air, if detail == Detail::Middle { 2 } else { 4 });
    }
    let filled = |p: IVec3| samples.get(p.x, p.y, p.z) != air;
    greedy_mesh(
        |face, cell| {
            let [x, y, z] = cell;
            let material = samples.get(x, y, z);
            let adjacent = IVec3::from_array(cell) + IVec3::from_array(face.normal);
            if material == air || filled(adjacent) {
                return None;
            }
            //只在近景按四角遮蔽拆分同材质平面。
            let ao = if detail == Detail::Near { face.ao_levels(|off| filled(adjacent + off)) } else { [0; 4] };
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
