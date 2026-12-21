
use bytemuck::{Pod, Zeroable};
use glam::{IVec3, Vec3};
use sh_assets::color_map::srgb_to_linear;
use sh_assets::palette::BiomePalette;
use sh_assets::qb::QbMatrix;
use sh_sim::{CHUNK_SIZE, ConstructionSite, VoxelMaterial, GameWorld};
use sh_sim::hydrology::{MAX_WATER_MASS, get_mass};
use sh_sim::voxel_world::VoxelChunk;

// 体素通用渲染顶点格式
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct VoxelVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 3],
    pub ao_spec: [f32; 2],
}

impl VoxelVertex {
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<VoxelVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 36,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x2,
                },
            ],
        }
    }
}

// GPU 硬件实例化数据（顶点槽 1，每个实例一个 4x4 矩阵与染色/高亮）
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct InstanceRaw {
    pub model: [[f32; 4]; 4],
    pub tint: [f32; 4],
}

impl InstanceRaw {
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<InstanceRaw>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 7,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 64,
                    shader_location: 8,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

#[derive(Default)]
pub struct MeshData {
    pub vertices: Vec<VoxelVertex>,
    pub indices: Vec<u32>,
}

struct FaceDef {
    normal: [i32; 3],
    corners: [[f32; 3]; 4],
    u_axis: [i32; 3],
    v_axis: [i32; 3],
    uv_signs: [(i32, i32); 4],
}

const FACES: [FaceDef; 6] = [
    // +Y 顶面
    FaceDef {
        normal: [0, 1, 0],
        corners: [[0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
        u_axis: [1, 0, 0],
        v_axis: [0, 0, 1],
        uv_signs: [(-1, 1), (1, 1), (1, -1), (-1, -1)],
    },
    // -Y 底面
    FaceDef {
        normal: [0, -1, 0],
        corners: [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
        u_axis: [1, 0, 0],
        v_axis: [0, 0, 1],
        uv_signs: [(-1, -1), (1, -1), (1, 1), (-1, 1)],
    },
    // +X 右面
    FaceDef {
        normal: [1, 0, 0],
        corners: [[1.0, 0.0, 1.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 1.0]],
        u_axis: [0, 1, 0],
        v_axis: [0, 0, 1],
        uv_signs: [(-1, 1), (-1, -1), (1, -1), (1, 1)],
    },
    // -X 左面
    FaceDef {
        normal: [-1, 0, 0],
        corners: [[0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 1.0], [0.0, 1.0, 0.0]],
        u_axis: [0, 1, 0],
        v_axis: [0, 0, 1],
        uv_signs: [(-1, -1), (-1, 1), (1, 1), (1, -1)],
    },
    // +Z 前面
    FaceDef {
        normal: [0, 0, 1],
        corners: [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]],
        u_axis: [1, 0, 0],
        v_axis: [0, 1, 0],
        uv_signs: [(-1, -1), (1, -1), (1, 1), (-1, 1)],
    },
    // -Z 背面
    FaceDef {
        normal: [0, 0, -1],
        corners: [[1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]],
        u_axis: [1, 0, 0],
        v_axis: [0, 1, 0],
        uv_signs: [(1, -1), (-1, -1), (-1, 1), (1, 1)],
    },
];

//材质、地标颜色和四角遮蔽都一致时才合并相邻面。
#[derive(Clone, Copy, PartialEq, Eq)]
struct GreedyCell {
    mat: VoxelMaterial,
    color: Option<[u8; 3]>,
    ao_levels: [u8; 4],
    water_bottom: u8,
    water_top: u8,
}

// 为单个 16x16x16 地形分块执行 Greedy Meshing，并拆分实体地形与半透明水体网格
pub fn build_chunk_mesh(
    simulation: &GameWorld,
    chunk: &VoxelChunk,
    palette: &BiomePalette,
    cut: &crate::map_marks::MiningCut,
    view: bool,
) -> (MeshData, MeshData) {
    let mut mesh = MeshData::default();
    let world = &simulation.terrain;
    let mut water_mesh = MeshData::default();
    //俯视剖面略过自然顶岩，室内建筑与可挖掘岩壁照常生成网格。
    let y0 = chunk.coord.y * CHUNK_SIZE as i32;
    let meets_vault = world.ceiling_y < world.size_y() && y0 + CHUNK_SIZE as i32 == world.ceiling_y;
    if y0 >= world.ceiling_y || chunk.is_empty()
        || (view && cut.chunk_hidden(chunk.coord))
        || (!view && !meets_vault && !cut.has_designations() && world.buried_chunk(chunk)) {
        return (mesh, water_mesh);
    }
    let base = chunk.coord * CHUNK_SIZE as i32;
    let (base_x, base_y, base_z) = (base.x, base.y, base.z);

    //一次取齐分块和一圈邻格，六个面的剔除与四角遮蔽都从这块连续内存取样。
    const SIDE: usize = CHUNK_SIZE + 2;
    let mut materials = [VoxelMaterial::Air; SIDE * SIDE * SIDE];
    for (row_idx, row) in materials.chunks_exact_mut(SIDE).enumerate() {
        let y = (row_idx / SIDE) as i32 - 1;
        let z = (row_idx % SIDE) as i32 - 1;
        if (0..CHUNK_SIZE as i32).contains(&y) && (0..CHUNK_SIZE as i32).contains(&z) {
            chunk.fill_row(y as usize, z as usize, &mut row[1..=CHUNK_SIZE]);
            row[0] = world.get(base_x - 1, base_y + y, base_z + z);
            row[SIDE - 1] = world.get(base_x + CHUNK_SIZE as i32, base_y + y, base_z + z);
        } else {
            for (x, mat) in row.iter_mut().enumerate() {
                *mat = world.get(base_x + x as i32 - 1, base_y + y, base_z + z);
            }
        }
    }
    //去掉隐藏岩顶对最上层的面剔除，俯视时让接顶岩柱有完整的截面。
    if meets_vault { materials[(SIDE - 1) * SIDE * SIDE..].fill(VoxelMaterial::Air); }
    cut.cut_samples(base, &mut materials, view);
    let sample = |x: i32, y: i32, z: i32| {
        materials[((y + 1) as usize * SIDE + (z + 1) as usize) * SIDE + (x + 1) as usize]
    };

    //只对有水的格子读取动态水量。水柱内部连到上方水格，不能留下横向缝隙。
    let level = |x: i32, y: i32, z: i32| {
        if sample(x, y + 1, z).is_water() { MAX_WATER_MASS }
        else { get_mass(simulation, base + IVec3::new(x, y, z)) }
    };

    //沿三个轴扫描六个面。
    const SWEEPS: [(usize, usize, usize, usize); 6] = [
        (0, 1, 0, 2), // +Y
        (1, 1, 0, 2), // -Y
        (2, 0, 1, 2), // +X
        (3, 0, 1, 2), // -X
        (4, 2, 0, 1), // +Z
        (5, 2, 0, 1), // -Z
    ];

    let mut mask = [None::<GreedyCell>; CHUNK_SIZE * CHUNK_SIZE];

    for (face_idx, d_axis, u_axis, v_axis) in SWEEPS {
        let face = &FACES[face_idx];

        for slice in 0..CHUNK_SIZE {
            // 填充当前 16x16 切片的可见面掩码
            for v in 0..CHUNK_SIZE {
                for u in 0..CHUNK_SIZE {
                    let mut l = [0i32; 3];
                    l[d_axis] = slice as i32;
                    l[u_axis] = u as i32;
                    l[v_axis] = v as i32;

                    let mat = sample(l[0], l[1], l[2]);
                    if mat.is_air() {
                        mask[u + v * CHUNK_SIZE] = None;
                        continue;
                    }

                    let nx = l[0] + face.normal[0];
                    let ny = l[1] + face.normal[1];
                    let nz = l[2] + face.normal[2];
                    let neighbor = sample(nx, ny, nz);
                    let mut water_bottom = 0;
                    let mut water_top = MAX_WATER_MASS;
                    let visible = if mat.is_water() {
                        water_top = level(l[0], l[1], l[2]);
                        if face_idx >= 2 && neighbor.is_water() {
                            water_bottom = level(nx, ny, nz);
                            water_top > water_bottom
                        } else {
                            neighbor.is_air()
                        }
                    } else {
                        !neighbor.is_solid()
                    };
                    if !visible {
                        mask[u + v * CHUNK_SIZE] = None;
                        continue;
                    }

                    let mut ao_levels = [0u8; 4];
                    if !mat.is_water() {
                        for (ci, &(su, sv)) in face.uv_signs.iter().enumerate() {
                            let s1 = sample(
                                nx + face.u_axis[0] * su,
                                ny + face.u_axis[1] * su,
                                nz + face.u_axis[2] * su,
                            );
                            let s2 = sample(
                                nx + face.v_axis[0] * sv,
                                ny + face.v_axis[1] * sv,
                                nz + face.v_axis[2] * sv,
                            );
                            let c = sample(
                                nx + face.u_axis[0] * su + face.v_axis[0] * sv,
                                ny + face.u_axis[1] * su + face.v_axis[1] * sv,
                                nz + face.u_axis[2] * su + face.v_axis[2] * sv,
                            );
                            ao_levels[ci] = compute_ao_level(s1.is_solid(), s2.is_solid(), c.is_solid());
                        }
                    }

                    let color = chunk.landmark_color(l[0] as usize, l[1] as usize, l[2] as usize);
                    mask[u + v * CHUNK_SIZE] = Some(GreedyCell { mat, color, ao_levels, water_bottom, water_top });
                }
            }

            // 2D 贪婪矩形扫描合并
            for v in 0..CHUNK_SIZE {
                let mut u = 0;
                while u < CHUNK_SIZE {
                    let Some(cell) = mask[u + v * CHUNK_SIZE] else {
                        u += 1;
                        continue;
                    };

                    //只合并四角环境遮蔽值相同的面，保留阴影渐变。
                    let uniform_ao = cell.ao_levels[0] == cell.ao_levels[1]
                        && cell.ao_levels[1] == cell.ao_levels[2]
                        && cell.ao_levels[2] == cell.ao_levels[3];

                    let mut w = 1usize;
                    let mut h = 1usize;
                    let partial_side = face_idx >= 2 && (cell.water_bottom > 0 || cell.water_top < MAX_WATER_MASS);
                    if uniform_ao && !partial_side {
                        while u + w < CHUNK_SIZE && mask[(u + w) + v * CHUNK_SIZE] == Some(cell) {
                            w += 1;
                        }
                        'height: while v + h < CHUNK_SIZE {
                            for du in 0..w {
                                if mask[(u + du) + (v + h) * CHUNK_SIZE] != Some(cell) {
                                    break 'height;
                                }
                            }
                            h += 1;
                        }
                    }

                    for dv in 0..h {
                        for du in 0..w {
                            mask[(u + du) + (v + dv) * CHUNK_SIZE] = None;
                        }
                    }

                    let mut l = [0i32; 3];
                    l[d_axis] = slice as i32;
                    l[u_axis] = u as i32;
                    l[v_axis] = v as i32;
                    let mut span = [1.0f32; 3];
                    span[u_axis] = w as f32;
                    span[v_axis] = h as f32;

                    let origin = Vec3::new((base_x + l[0]) as f32, (base_y + l[1]) as f32, (base_z + l[2]) as f32);
                    let color = srgb_to_linear(cell.color.unwrap_or_else(|| cell.mat.color_srgb(palette)));
                    let aos = cell.ao_levels.map(ao_level_to_f32);
                    let origin = origin + Vec3::Y * (f32::from(cell.water_bottom) / f32::from(MAX_WATER_MASS));
                    let y_top_offset = f32::from(cell.water_top - cell.water_bottom) / f32::from(MAX_WATER_MASS) - 1.0;
                    let target = if cell.mat.is_water() { &mut water_mesh } else { &mut mesh };

                    emit_scaled_quad(
                        target,
                        origin,
                        Vec3::from_array(span),
                        y_top_offset,
                        face,
                        color,
                        aos,
                        if cell.color.is_some() && !cell.mat.is_water() { 0.0 } else { cell.mat.specularity() },
                    );

                    u += w;
                }
            }
        }
    }

    (mesh, water_mesh)
}

//为单个 .qb 矩阵生成局部网格（转换到 Y-up 右手系：wx=qx, wy=qy, wz=-qz）
pub fn build_qb_matrix_mesh(matrix: &QbMatrix, pivot_world: Vec3) -> MeshData {
    let mut mesh = MeshData::default();
    let [sx, sy, sz] = matrix.size;
    let is_filled = |qx: i32, qy: i32, qz: i32| -> bool {
        if qx < 0 || qy < 0 || qz < 0 || qx >= sx as i32 || qy >= sy as i32 || qz >= sz as i32 {
            return false;
        }
        matrix.get(qx as u32, qy as u32, qz as u32)[3] != 0
    };

    for qz in 0..sz as i32 {
        for qy in 0..sy as i32 {
            for qx in 0..sx as i32 {
                let rgba = matrix.get(qx as u32, qy as u32, qz as u32);
                if rgba[3] == 0 {
                    continue;
                }
                let color = srgb_to_linear([rgba[0], rgba[1], rgba[2]]);
                let cell_min = Vec3::new(
                    (matrix.pos.x + qx) as f32,
                    (matrix.pos.y + qy) as f32,
                    -(matrix.pos.z + qz + 1) as f32,
                ) - pivot_world;

                for face in &FACES {
                    let dq = [face.normal[0], face.normal[1], -face.normal[2]];
                    if is_filled(qx + dq[0], qy + dq[1], qz + dq[2]) {
                        continue;
                    }

                    let du = [face.u_axis[0], face.u_axis[1], -face.u_axis[2]];
                    let dv = [face.v_axis[0], face.v_axis[1], -face.v_axis[2]];
                    let mut aos = [1.0f32; 4];
                    for (ci, &(su, sv)) in face.uv_signs.iter().enumerate() {
                        let s1 = is_filled(
                            qx + dq[0] + du[0] * su,
                            qy + dq[1] + du[1] * su,
                            qz + dq[2] + du[2] * su,
                        );
                        let s2 = is_filled(
                            qx + dq[0] + dv[0] * sv,
                            qy + dq[1] + dv[1] * sv,
                            qz + dq[2] + dv[2] * sv,
                        );
                        let c = is_filled(
                            qx + dq[0] + du[0] * su + dv[0] * sv,
                            qy + dq[1] + du[1] * su + dv[1] * sv,
                            qz + dq[2] + du[2] * su + dv[2] * sv,
                        );
                        aos[ci] = ao_level_to_f32(compute_ao_level(s1, s2, c));
                    }

                    emit_scaled_quad(&mut mesh, cell_min, Vec3::ONE, 0.0, face, color, aos, 0.0);
                }
            }
        }
    }

    mesh
}

// 生成略微外扩的半透明单位方块网格（悬停体素、居民选中光环）
pub fn build_unit_box_mesh(inflate: f32) -> MeshData {
    let mut mesh = MeshData::default();
    let min = -inflate;
    let max = 1.0 + inflate;
    let color = [1.0, 1.0, 1.0];

    for face in &FACES {
        let base = mesh.vertices.len() as u32;
        let normal = [face.normal[0] as f32, face.normal[1] as f32, face.normal[2] as f32];
        for c in &face.corners {
            let p = [
                if c[0] > 0.5 { max } else { min },
                if c[1] > 0.5 { max } else { min },
                if c[2] > 0.5 { max } else { min },
            ];
            mesh.vertices.push(VoxelVertex {
                position: p,
                normal,
                color,
                ao_spec: [1.0, 0.0],
            });
        }
        mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    mesh
}

//上下各带一行邻格参与面剔除和环境遮蔽，只输出本段自己的表面。
pub fn build_site_mesh(site: &ConstructionSite, hidden: &std::collections::HashSet<IVec3>, placed: bool,
    rows: std::ops::Range<i32>, members: &[usize]) -> MeshData {
    let cells: Vec<_> = members.iter().map(|&i| &site.voxels[i])
        .filter(|v| v.placed == placed && !hidden.contains(&v.world_cell))
        .map(|v| (v.world_cell, v.color))
        .collect();
    build_colored_voxel_mesh(&cells, rows)
}

//模板的完整外表面只在选中模板或旋转时上传，移动光标只改变实例位置。
pub fn build_template_mesh(bp: &sh_assets::building_template::CompiledBlueprint) -> MeshData {
    let cells: Vec<_> = bp.voxels.iter().map(|v| (v.local, v.color)).collect();
    build_colored_voxel_mesh(&cells, ..)
}

//为持续编辑态建筑草图构建单批半透明蓝图预览网格（支持 HeightMenu 一键隐藏屋顶）
pub fn build_draft_mesh(draft: &crate::build_editor::BuildingDraft) -> MeshData {
    let ceiling = draft.ceiling();
    let cells: Vec<(IVec3, [f32; 3])> = draft
        .voxels
        .iter()
        .filter(|(p, dv)| draft.visible_voxel(**p, dv, ceiling))
        .map(|(&cell, dv)| {
            let mut color = dv.color;
            if draft.selected_voxel(cell, dv.structure) {
                for (c, accent) in color.iter_mut().zip([0.98, 0.78, 0.20]) { *c = *c * 0.7 + accent * 0.3; }
            }
            (cell, color)
        })
        .collect();
    build_colored_voxel_mesh(&cells, ..)
}

//相邻格共用占用表，模板和草图直接输出全部高度。
fn build_colored_voxel_mesh(cells: &[(IVec3, [f32; 3])], rows: impl std::ops::RangeBounds<i32>) -> MeshData {
    let mut mesh = MeshData::default();
    if cells.is_empty() {
        return mesh;
    }
    let mut min_p = IVec3::splat(i32::MAX);
    let mut max_p = IVec3::splat(i32::MIN);
    for &(c, _) in cells {
        min_p = min_p.min(c);
        max_p = max_p.max(c);
    }

    //四周留一格空边界，面和环境遮蔽采样都在网格内。
    let pad_origin = min_p - IVec3::ONE;
    let sx = (max_p.x - min_p.x + 3) as usize;
    let sy = (max_p.y - min_p.y + 3) as usize;
    let sz = (max_p.z - min_p.z + 3) as usize;
    let stride_z = sx;
    let stride_y = sx * sz;
    let mut grid = vec![false; sx * sy * sz];

    let idx_of = |c: IVec3| -> usize {
        let lx = (c.x - pad_origin.x) as usize;
        let ly = (c.y - pad_origin.y) as usize;
        let lz = (c.z - pad_origin.z) as usize;
        lx + lz * stride_z + ly * stride_y
    };

    for &(c, _) in cells {
        grid[idx_of(c)] = true;
    }

    //每层只计算一次六个面的邻接偏移，避免每个顶点重复换算三维坐标。
    let stride = |[x, y, z]: [i32; 3]| x as isize + y as isize * stride_y as isize + z as isize * stride_z as isize;
    let sides = FACES.map(|face| (stride(face.normal), stride(face.u_axis), stride(face.v_axis)));
    mesh.vertices.reserve(cells.len() * 8);
    mesh.indices.reserve(cells.len() * 12);
    for &(p, color) in cells {
        if !rows.contains(&p.y) { continue; }
        let center = idx_of(p) as isize;
        for (face, &(normal, u, v)) in FACES.iter().zip(&sides) {
            let pn = center + normal;
            if grid[pn as usize] { continue; }
            let along_u = [grid[(pn - u) as usize], grid[(pn + u) as usize]];
            let along_v = [grid[(pn - v) as usize], grid[(pn + v) as usize]];
            let mut aos = [1.0f32; 4];
            for (ci, &(su, sv)) in face.uv_signs.iter().enumerate() {
                let s1 = along_u[usize::from(su > 0)];
                let s2 = along_v[usize::from(sv > 0)];
                let cn = grid[(pn + u * su as isize + v * sv as isize) as usize];
                aos[ci] = ao_level_to_f32(compute_ao_level(s1, s2, cn));
            }
            emit_scaled_quad(
                &mut mesh,
                p.as_vec3(),
                Vec3::ONE,
                0.0,
                face,
                color,
                aos,
                0.0,
            );
        }
    }
    mesh
}

#[inline]
fn compute_ao_level(side1: bool, side2: bool, corner: bool) -> u8 {
    if side1 && side2 {
        3
    } else {
        (side1 as u8) + (side2 as u8) + (corner as u8)
    }
}

#[inline]
fn ao_level_to_f32(level: u8) -> f32 {
    match level {
        0 => 1.0,
        1 => 0.87,
        2 => 0.73,
        _ => 0.58,
    }
}

//按角点明暗选择三角形对角线，避免阴影接缝。
#[inline]
#[allow(clippy::too_many_arguments)]
fn emit_scaled_quad(
    mesh: &mut MeshData,
    origin: Vec3,
    span: Vec3,
    y_top_offset: f32,
    face: &FaceDef,
    color: [f32; 3],
    aos: [f32; 4],
    spec: f32,
) {
    let base = mesh.vertices.len() as u32;
    let normal = [
        face.normal[0] as f32,
        face.normal[1] as f32,
        face.normal[2] as f32,
    ];
    for (i, c) in face.corners.iter().enumerate() {
        let mut y = origin.y + c[1] * span.y;
        if c[1] > 0.5 {
            y += y_top_offset;
        }
        mesh.vertices.push(VoxelVertex {
            position: [
                origin.x + c[0] * span.x,
                y,
                origin.z + c[2] * span.z,
            ],
            normal,
            color,
            ao_spec: [aos[i], spec],
        });
    }

    if aos[0] + aos[2] < aos[1] + aos[3] {
        mesh.indices
            .extend_from_slice(&[base + 1, base + 2, base + 3, base + 1, base + 3, base]);
    } else {
        mesh.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}
