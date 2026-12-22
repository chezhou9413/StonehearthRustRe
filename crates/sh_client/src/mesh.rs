
pub use ironvoxel_render::mesh::{InstanceRaw, MeshData, VoxelVertex};
use glam::{IVec3, Vec3};
use ironvoxel::CHUNK_SIZE;
use ironvoxel::mesh::{ChunkSamples, FACES, FaceDef, SAMPLE_SIDE, compute_ao_level, greedy_mesh, quad_indices};
use sh_assets::color_map::srgb_to_linear;
use sh_assets::palette::BiomePalette;
use sh_assets::qb::QbMatrix;
use sh_sim::{ConstructionSite, GameWorld, VoxelMaterial};
use sh_sim::hydrology::{MAX_WATER_MASS, get_mass};
use sh_sim::voxel_world::VoxelChunk;


//材质、地标颜色和四角遮蔽都一致时才合并相邻面。
#[derive(Clone, Copy, PartialEq, Eq)]
struct GreedyCell {
    mat: VoxelMaterial,
    color: Option<[u8; 3]>,
    ao_levels: [u8; 4],
    water_bottom: u8,
    water_top: u8,
}

//普通地形入队前排除空气和封闭岩层，保留洞顶切面及挖掘预览可能露出的表面。
pub fn has_terrain_surface(
    world: &sh_sim::VoxelWorld, chunk: &VoxelChunk, cut: &crate::map_marks::MiningCut,
) -> bool {
    let y = chunk.coord.y * CHUNK_SIZE as i32;
    if y >= world.ceiling_y || chunk.is_empty() { return false; }
    let vault = world.ceiling_y < world.size_y() && y + CHUNK_SIZE as i32 == world.ceiling_y;
    vault || !world.buried_chunk(chunk) || cut.exposes_chunk(chunk.coord)
}

//按材质、光照和水位合并区块表面，分别输出实体地形与半透明水体。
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
    if view {
        if y0 >= world.ceiling_y || chunk.is_empty() || cut.chunk_hidden(chunk.coord) { return (mesh, water_mesh); }
    } else if !has_terrain_surface(world, chunk, cut) {
        return (mesh, water_mesh);
    }
    let base = chunk.coord * CHUNK_SIZE as i32;
    let mut materials = ChunkSamples::from_chunk(chunk.materials(), |x, y, z| {
        world.get(base.x + x, base.y + y, base.z + z)
    });
    //隐藏岩顶不遮住俯视剖面中岩柱的顶面。
    if meets_vault {
        materials.cells[(SAMPLE_SIDE - 1) * SAMPLE_SIDE * SAMPLE_SIDE..].fill(VoxelMaterial::Air);
    }
    cut.cut_samples(base, &mut materials, view);
    let sample = |x, y, z| materials.get(x, y, z);

    //只对有水的格子读取动态水量。水柱内部连到上方水格，不能留下横向缝隙。
    let level = |x: i32, y: i32, z: i32| {
        if sample(x, y + 1, z).is_water() { MAX_WATER_MASS }
        else { get_mass(simulation, base + IVec3::new(x, y, z)) }
    };

    greedy_mesh(
        |face, [x, y, z]| {
            let mat = sample(x, y, z);
            if mat.is_air() { return None; }

            let [dx, dy, dz] = face.normal;
            let (nx, ny, nz) = (x + dx, y + dy, z + dz);
            let neighbor = sample(nx, ny, nz);
            let mut water_bottom = 0;
            let mut water_top = MAX_WATER_MASS;
            let visible = if mat.is_water() {
                water_top = level(x, y, z);
                if dy == 0 && neighbor.is_water() {
                    water_bottom = level(nx, ny, nz);
                    water_top > water_bottom
                } else {
                    neighbor.is_air()
                }
            } else {
                !neighbor.is_solid()
            };
            if !visible { return None; }

            let ao_levels = if mat.is_water() {
                [0; 4]
            } else {
                face.ao_levels(|d| sample(nx + d.x, ny + d.y, nz + d.z).is_solid())
            };
            let color = chunk.landmark_color(x as usize, y as usize, z as usize);
            Some(GreedyCell { mat, color, ao_levels, water_bottom, water_top })
        },
        |face, cell| {
            //保留阴影渐变和水位差侧面的原始角点。
            let uniform_ao = cell.ao_levels == [cell.ao_levels[0]; 4];
            let partial_side = face.normal[1] == 0 && (cell.water_bottom > 0 || cell.water_top < MAX_WATER_MASS);
            uniform_ao && !partial_side
        },
        |face, [x, y, z], span, cell| {
            let origin = (base + IVec3::new(x, y, z)).as_vec3();
            let color = srgb_to_linear(cell.color.unwrap_or_else(|| cell.mat.color_srgb(palette)));
            let aos = cell.ao_levels.map(ao_level_to_f32);
            let origin = origin + Vec3::Y * (f32::from(cell.water_bottom) / f32::from(MAX_WATER_MASS));
            let mut max = origin + Vec3::from_array(span);
            max.y += f32::from(cell.water_top - cell.water_bottom) / f32::from(MAX_WATER_MASS) - 1.0;
            let target = if cell.mat.is_water() { &mut water_mesh } else { &mut mesh };
            emit_quad(
                target,
                origin,
                max,
                face,
                color,
                aos,
                if cell.color.is_some() && !cell.mat.is_water() { 0.0 } else { cell.mat.specularity() },
            );
        },
    );

    (mesh, water_mesh)
}

//为单个 .qb 矩阵生成局部网格，转换到 Y 轴朝上的右手坐标系。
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
                    //模型的 Z 轴与世界方向相反，邻格和四角采样一起反转。
                    let [dx, dy, dz] = face.normal;
                    let (nx, ny, nz) = (qx + dx, qy + dy, qz - dz);
                    if is_filled(nx, ny, nz) { continue; }
                    let aos = face.ao_levels(|d| is_filled(nx + d.x, ny + d.y, nz - d.z))
                        .map(ao_level_to_f32);

                    emit_quad(&mut mesh, cell_min, cell_min + Vec3::ONE, face, color, aos, 0.0);
                }
            }
        }
    }

    mesh
}

//生成供体素悬停和选中高亮使用的外扩方块。
pub fn build_unit_box_mesh(inflate: f32) -> MeshData {
    let mut mesh = MeshData::default();
    let min = Vec3::splat(-inflate);
    let max = Vec3::splat(1.0 + inflate);
    for face in &FACES {
        emit_quad(&mut mesh, min, max, face, [1.0; 3], [1.0; 4], 0.0);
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

//按当前可见楼层生成草图外表面，隐藏屋顶时保留室内结构。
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
            let min = p.as_vec3();
            emit_quad(&mut mesh, min, min + Vec3::ONE, face, color, aos, 0.0);
        }
    }
    mesh
}

//将遮蔽等级换算为地形与模型使用的亮度。
#[inline]
fn ao_level_to_f32(level: u8) -> f32 {
    match level {
        0 => 1.0,
        1 => 0.87,
        2 => 0.73,
        _ => 0.58,
    }
}

//把引擎生成的几何与游戏材质写入客户端顶点缓冲。
#[inline]
fn emit_quad(
    mesh: &mut MeshData,
    min: Vec3,
    max: Vec3,
    face: &FaceDef,
    color: [f32; 3],
    aos: [f32; 4],
    spec: f32,
) {
    let base = mesh.vertices.len() as u32;
    let normal = face.normal.map(|v| v as f32);
    for (position, ao) in face.positions(min, max).into_iter().zip(aos) {
        mesh.vertices.push(VoxelVertex { position, normal, color, ao_spec: [ao, spec] });
    }
    mesh.indices.extend_from_slice(&quad_indices(base, aos));
}
