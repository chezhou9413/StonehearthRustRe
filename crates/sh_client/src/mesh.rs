
pub use ironvoxel_render::mesh::{InstanceRaw, MeshData, VoxelVertex};
mod detail;
pub(crate) use detail::compact_faces;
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
    build_qb_matrix_mesh_material(matrix, pivot_world, None).0
}

//按家具材质表重着色，并把透明材质的面拆到独立网格（顶点 ao_spec.y 存不透明度）。
pub fn build_qb_matrix_mesh_material(
    matrix: &QbMatrix,
    pivot_world: Vec3,
    remap: Option<&sh_assets::color_map::MaterialRemap>,
) -> (MeshData, MeshData) {
    let mut mesh = MeshData::default();
    let mut translucent = MeshData::default();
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
                let src = [rgba[0], rgba[1], rgba[2]];
                let (mapped, style) = match remap {
                    Some(map) => (map.remap_rgb(src), map.style(src)),
                    None => (src, sh_assets::color_map::VoxelStyle::Opaque),
                };
                let color = srgb_to_linear(mapped);
                let alpha = style.alpha();
                let target = if alpha > 0.0 { &mut translucent } else { &mut mesh };
                let material = match style {
                    sh_assets::color_map::VoxelStyle::Glow => -0.25,
                    sh_assets::color_map::VoxelStyle::Shiny => -0.125,
                    _ => alpha,
                };
                let cell_min = Vec3::new(
                    (matrix.pos.x + qx) as f32,
                    (matrix.pos.y + qy) as f32,
                    -(matrix.pos.z + qz + 1) as f32,
                ) - pivot_world;

                for face in &FACES {
                    //模型的 Z 轴与世界方向相反，邻格和四角采样一起反转。
                    let [dx, dy, dz] = face.normal;
                    let (nx, ny, nz) = (qx + dx, qy + dy, qz - dz);
                    if is_filled(nx, ny, nz) {
                        if alpha > 0.0 || remap.is_none() { continue; }
                        let other = matrix.get(nx as u32, ny as u32, nz as u32);
                        if !remap.is_some_and(|r| r.style([other[0], other[1], other[2]]).is_transparent()) { continue; }
                    }
                    let aos = face.ao_levels(|d| is_filled(nx + d.x, ny + d.y, nz - d.z))
                        .map(ao_level_to_f32);

                    emit_quad(target, cell_min, cell_min + Vec3::ONE, face, color, aos, material);
                }
            }
        }
    }

    (mesh, translucent)
}

//把透明顶点并回不透明网格时清除不透明度标记，避免被当成发光或高光。
pub fn merge_translucent_as_opaque(dst: &mut MeshData, src: &MeshData) {
    if src.indices.is_empty() {
        return;
    }
    let base = dst.vertices.len() as u32;
    dst.vertices.extend(src.vertices.iter().map(|v| {
        let mut v = *v;
        v.ao_spec[1] = 0.0;
        v
    }));
    dst.indices.extend(src.indices.iter().map(|i| i + base));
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

//手砌屋面在导入图纸中只有方块标记，剖视沿首层上方的楼板或墙顶切开。
fn block_roof_ceiling(bp: &sh_assets::building_template::CompiledBlueprint) -> i32 {
    use sh_assets::building_template::BuildVoxelKind as Kind;
    if bp.voxels.iter().any(|v| v.kind == Kind::Roof) { return i32::MAX; }
    let Some(base) = bp.voxels.iter().filter(|v| matches!(v.kind, Kind::Floor | Kind::Road)).map(|v| v.local.y).min()
        else { return i32::MAX };
    let Some(top) = bp.voxels.iter().filter(|v| matches!(v.kind, Kind::Wall | Kind::Column)).map(|v| v.local.y).max()
        else { return i32::MAX };
    bp.voxels.iter().filter(|v| matches!(v.kind, Kind::Floor | Kind::Road) && v.local.y > base + 1)
        .map(|v| v.local.y).min().unwrap_or(top + 1)
}

//平面预览只画底层，剖视只影响网格，碰撞和下单仍使用原图。
pub fn build_template_mesh(bp: &sh_assets::building_template::CompiledBlueprint, view: crate::terrain_vision::BuildingVision) -> (MeshData, i32) {
    use crate::terrain_vision::BuildingVision;
    use sh_assets::building_template::BuildVoxelKind;
    let bottom = bp.voxels.iter().map(|v| v.local.y).min();
    let ceiling = if view == BuildingVision::Xray { block_roof_ceiling(bp) } else { i32::MAX };
    let hide_roof = view == BuildingVision::Xray && bp.voxels.iter().any(|v| v.kind != BuildVoxelKind::Roof);
    let cells: Vec<_> = bp.voxels.iter().filter(|v| {
        if view == BuildingVision::Flat { Some(v.local.y) == bottom }
        else { v.local.y < ceiling && (!hide_roof || v.kind != BuildVoxelKind::Roof) }
    }).map(|v| (v.local, v.color)).collect();
    let fixture_ceiling = if view == BuildingVision::Flat { i32::MIN } else { ceiling };
    (build_colored_voxel_mesh(&cells, ..), fixture_ceiling)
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

//追加一个实心体素块，供平坦装饰底床使用。
pub fn push_box(mesh: &mut MeshData, min: Vec3, max: Vec3, color_srgb: [u8; 3], spec: f32) {
    let color = srgb_to_linear(color_srgb);
    for face in &FACES {
        if face.normal[1] < 0 {
            continue;
        }
        emit_quad(mesh, min, max, face, color, [1.0; 4], spec);
    }
}

//按高度场生成阶梯状起伏地形：每格一个顶面，和相邻格有高差时补竖直侧壁，边缘封到底面。
//供水族箱的沙丘、火山锥、湖底盆地、沼泽泥包等非平地造景使用。
pub fn push_heightmap(
    mesh: &mut MeshData,
    nx: usize,
    nz: usize,
    x0: f32,
    z0: f32,
    dx: f32,
    dz: f32,
    heights: &[f32],
    bottom: f32,
    base_srgb: [u8; 3],
    top_srgb: [u8; 3],
    jitter: &[f32],
    spec: f32,
) {
    let base = srgb_to_linear(base_srgb);
    let top = srgb_to_linear(top_srgb);
    let hmin = heights.iter().copied().fold(f32::INFINITY, f32::min);
    let hmax = heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let span = (hmax - hmin).max(1e-4);
    let neighbor = |i: isize, j: isize| -> f32 {
        if i < 0 || j < 0 || i >= nx as isize || j >= nz as isize {
            bottom
        } else {
            heights[j as usize * nx + i as usize]
        }
    };
    for j in 0..nz {
        for i in 0..nx {
            let idx = j * nx + i;
            let h = heights[idx];
            let x = x0 + i as f32 * dx;
            let z = z0 + j as f32 * dz;
            //越高越亮，露出浅色顶层颜色；每格再叠一点明暗抖动，看起来有颗粒感。
            let t = ((h - hmin) / span).clamp(0.0, 1.0);
            let jit = jitter.get(idx).copied().unwrap_or(1.0);
            let col = [
                (base[0] + (top[0] - base[0]) * t) * jit,
                (base[1] + (top[1] - base[1]) * t) * jit,
                (base[2] + (top[2] - base[2]) * t) * jit,
            ];
            emit_quad(mesh, Vec3::new(x, h, z), Vec3::new(x + dx, h, z + dz), &FACES[0], col, [1.0; 4], spec);
            let side = [base[0] * 0.80 * jit, base[1] * 0.80 * jit, base[2] * 0.80 * jit];
            let hp = neighbor(i as isize + 1, j as isize);
            if hp < h {
                emit_quad(mesh, Vec3::new(x + dx, hp, z), Vec3::new(x + dx, h, z + dz), &FACES[2], side, [1.0; 4], spec);
            }
            let hn = neighbor(i as isize - 1, j as isize);
            if hn < h {
                emit_quad(mesh, Vec3::new(x, hn, z), Vec3::new(x, h, z + dz), &FACES[3], side, [1.0; 4], spec);
            }
            let hz = neighbor(i as isize, j as isize + 1);
            if hz < h {
                emit_quad(mesh, Vec3::new(x, hz, z + dz), Vec3::new(x + dx, h, z + dz), &FACES[4], side, [1.0; 4], spec);
            }
            let hb = neighbor(i as isize, j as isize - 1);
            if hb < h {
                emit_quad(mesh, Vec3::new(x, hb, z), Vec3::new(x + dx, h, z), &FACES[5], side, [1.0; 4], spec);
            }
        }
    }
}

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
