use sh_assets::i18n::ExpectText as _;
use glam::IVec2;
use sh_assets::palette::BiomeKind;
use sh_assets::defs::ResourceCatalog;
use sh_assets::native::abi::MapProfile;
use sh_assets::vanilla::landmarks::vegetation::Vegetation;
use sh_assets::vanilla::terrain::{DetailFnParams, TerrainProfile};

use super::{MAP_TILE, OVERVIEW_SIZE, RockLayers, TerrainKind};

//世界网格常量：单瓦片 256×256，宏块 32×32（8×8/瓦片），地貌格 16×16（16×16/瓦片）
pub const MACRO_BLOCK_SIZE: usize = 32;
pub use sh_assets::vanilla::landmarks::vegetation::FEATURE_BLOCK_SIZE;
pub const TILES_X: usize = OVERVIEW_SIZE[0] / MAP_TILE; // 12
pub const TILES_Z: usize = OVERVIEW_SIZE[1] / MAP_TILE; // 8
pub const MICRO_W: usize = TILES_X * (MAP_TILE / MACRO_BLOCK_SIZE) + 1; // 97
pub const FEAT_W: usize = (MICRO_W - 1) * 2; // 192

//盆地模板中 0 表示下陷，1 表示保留平原。
const VALLEY_SHAPES: [[u8; 9]; 11] = [
    [1, 0, 1, 0, 0, 1, 1, 1, 1],
    [0, 0, 1, 0, 0, 1, 1, 1, 1],
    [1, 0, 1, 0, 0, 1, 1, 0, 1],
    [1, 0, 1, 1, 0, 1, 0, 0, 1],
    [0, 0, 1, 1, 0, 1, 1, 0, 0],
    [1, 0, 1, 0, 0, 1, 0, 0, 1],
    [0, 0, 1, 0, 0, 1, 0, 0, 1],
    [0, 0, 1, 0, 0, 1, 0, 0, 0],
    [0, 0, 1, 0, 0, 0, 0, 0, 1],
    [0, 0, 1, 0, 0, 0, 1, 0, 0],
    [1, 0, 0, 0, 0, 0, 0, 0, 0],
];

//十阶低通滤波器，截止频率为 0.125，用于平滑岩层、盆地、岸线和林区。
const KERNEL_0125_10: [f32; 11] = [
    0.007_748_333,
    0.021_857_538,
    0.063_577_1,
    0.124_856_47,
    0.180_480_75,
    0.202_959_63,
    0.180_480_75,
    0.124_856_47,
    0.063_577_1,
    0.021_857_538,
    0.007_748_333,
];

//每个 16×16 特征格记录水域、植被和岩石的分布。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FeatureCell {
    #[default]
    None,
    Void,
    WaterShallow,
    WaterDeep,
    //保留森林密度供选址图使用。没有放置项的标记仍会占用地块。
    Tree(u8, Option<u16>),
    Thinned(u8),
    Plant(Option<u16>),
    Boulder(u16),
}

impl FeatureCell {
    #[inline]
    pub fn is_water(self) -> bool {
        matches!(self, Self::WaterShallow | Self::WaterDeep)
    }

    #[inline]
    pub fn is_tree(self) -> bool {
        matches!(self, Self::Tree(_, _))
    }

    #[inline]
    pub fn forest_density(self) -> u8 {
        match self {
            Self::Tree(d, _) | Self::Thinned(d) => d,
            _ => 0,
        }
    }
}

//选址图和三维地形共用的世界蓝图。
#[derive(Debug, Clone)]
pub struct VanillaWorldBlueprint {
    pub(crate) rock_layers: RockLayers,
    pub seed: u32,
    pub biome_id: String,
    pub(super) cavern: Option<super::cavern::CavernLayout>,
    pub(super) isles: Option<super::archipelago::Isles>,
    pub biome: BiomeKind,
    pub profile: TerrainProfile,
    pub settings: MapProfile,
    pub rows: usize,
    pub(super) thickness: Vec<u16>,
    //宏块地表高程与地下岩面高程。
    pub micro_map: Vec<i32>,
    pub underground_micro_map: Vec<i32>,
    //每个特征格拥有独立的高程和生态标记。
    pub elevation_map: Vec<i32>,
    pub feature_map: Vec<FeatureCell>,
}

impl VanillaWorldBlueprint {
    //按世界种子生成选址和落地共用的地形与植被标记。
    pub fn generate(cfg: &crate::EmbarkConfig, resources: &ResourceCatalog) -> Result<Self, String> {
        let (seed, biome) = (cfg.world_seed, cfg.biome);
        let data = resources.vanilla.as_ref().expect_text("sim.voxel_world.generating_world_requires_ecological_catalogue");
        let biome_id = &data.ecology.biome(biome).id;
        let generator = super::map_hooks::Generator::new(resources, biome_id, seed, &cfg.map_options)?;
        let profile = data.terrain[biome.slot as usize];
        let settings = generator.profile(profile)?;
        let tiles_z = TILES_Z.max(usize::from(settings.tiles));
        let micro_h = tiles_z * (MAP_TILE / MACRO_BLOCK_SIZE) + 1;
        let feat_h = (micro_h - 1) * 2;
        let vegetation = &data.vegetation[biome.slot as usize];
        let mut rng = LcgRng::new(seed ^ 0x5EED_CAFE);
        let centroids = terrain_elevations(profile);
        let mtn_centroids = mountain_elevations(profile);

        //使用单纯形噪声生成宏块高度图。
        let m_base = profile.foothills_max() as f32;
        let m_max = profile.peak() as f32;
        let noise_range = (m_max - m_base) * 2.0;
        let mut raw_micro = vec![0.0f32; MICRO_W * micro_h];
        for j in 0..micro_h {
            for i in 0..MICRO_W {
                raw_micro[i + j * MICRO_W] = proportional_simplex_noise(
                    settings.octaves,
                    settings.persistence,
                    settings.bandlimit,
                    m_base,
                    noise_range,
                    settings.aspect_ratio,
                    seed,
                    (i + 1) as f32,
                    (j + 1) as f32,
                ) * settings.relief;
            }
        }

        //群岛用同一张原版噪声图的低处分海，平原比例只作用于剩余陆地。
        let sea = resources.biomes[biome.slot as usize].archipelago.as_ref();
        let ocean = sea.map_or(0.0, |a| f32::from(a.ocean_percent));
        let p_alt = percentile_altitude(&raw_micro, ocean + (1.0 - ocean * 0.01) * settings.plains_percent);
        let alt_diff = p_alt - profile.foothills_max() as f32;
        let flood = sea.map(|a| (percentile_altitude(&raw_micro, ocean) - alt_diff, a.sea - 7));
        for v in &mut raw_micro {
            *v -= alt_diff;
        }

        //群岛用陆地的高程分位拉开峰谷，沿海陆地保留一段连续的可建平原。
        let p99 = percentile_altitude(&raw_micro, 99.0);
        let raw_m_range = (p99 - m_base).max(1.0);
        let target_m_range = (m_max - 0.5 * profile.mountains.step_size as f32 - m_base).max(1.0);
        let blended = (0.25 * raw_m_range + 0.75 * target_m_range).max(1.01);
        let exponent = (target_m_range.ln() / blended.ln()).clamp(0.4, 2.4);
        for v in &mut raw_micro {
            if *v > m_base {
                let rise = *v - m_base;
                *v = m_base + if sea.is_some() { rise * target_m_range / raw_m_range }
                    else { rise.powf(exponent) };
            }
        }

        //平原统一到基准高度，山地吸附到相应台阶。
        let plains_max = profile.plains_max();
        let mut micro_map = vec![plains_max; MICRO_W * micro_h];
        for (dst, &src) in micro_map.iter_mut().zip(raw_micro.iter()) {
            //先按原始高程序列划分海陆，避免平原拉伸后再次跨过海岸线。
            let mut height = src;
            if let Some((shore, floor)) = flood {
                if src <= shore {
                    *dst = floor;
                    continue;
                }
                if src < m_base {
                    let slope = (m_base - src) / (m_base - shore);
                    height = m_base - slope * (m_base - plains_max as f32) * 2.0;
                }
            }
            if height > plains_max as f32 { *dst = quantize_nearest(&centroids, height); }
        }

        //修平突刺和孤坑，扩展山峰后再在平原中刻出盆地。
        remove_juts_micro(&mut micro_map);
        fill_holes_micro(&mut micro_map);
        grow_peaks_micro(&mut micro_map);
        if settings.valleys != 0 && profile.valley_level() < plains_max {
            add_plains_valleys(&mut micro_map, profile, &mut rng);
        }

        //先沿河切出连续的平地，再细化两边的岩壁。
        let cavern = resources.biomes[biome.slot as usize].cavern.as_ref()
            .map(|c| super::cavern::CavernLayout::new(c, seed));
        if let Some(layout) = cavern {
            for (z, row) in micro_map.chunks_mut(MICRO_W).enumerate() {
                let channel = layout.row((z * MACRO_BLOCK_SIZE) as i32);
                for (x, height) in row.iter_mut().enumerate() {
                    if channel.bank((x * MACRO_BLOCK_SIZE) as i32) < 16 { *height = plains_max; }
                }
            }
        }

        let isles = sea.map(|a| super::archipelago::Isles::new(a, seed, &micro_map));
        //平滑山脉高度以确定地下岩面。
        let underground_micro_map = generate_underground_micro(&micro_map, profile, &mtn_centroids, settings.rock_shift);

        //以半个宏块为间隔，将宏块高度插值到特征格。
        let mut elevation_map = vec![plains_max; FEAT_W * feat_h];
        for fz in 0..feat_h {
            let mz = fz.div_ceil(2).min(micro_h - 1);
            for fx in 0..FEAT_W {
                let mx = fx.div_ceil(2).min(MICRO_W - 1);
                elevation_map[fx + fz * FEAT_W] = micro_map[mx + mz * MICRO_W];
            }
        }

        //依次标记水域、林木、浆果、散生植物和岩石堆。
        let mut feature_map = vec![FeatureCell::None; FEAT_W * feat_h];
        if let Some(layout) = cavern {
            let stride = FEATURE_BLOCK_SIZE as i32;
            layout.sculpt(&mut elevation_map, FEAT_W, IVec2::splat(stride / 2), stride, profile);
            for (z, row) in feature_map.chunks_mut(FEAT_W).enumerate() {
                let channel = layout.row((z * FEATURE_BLOCK_SIZE + FEATURE_BLOCK_SIZE / 2) as i32);
                for (x, cell) in row.iter_mut().enumerate() {
                    let bank = channel.bank(x as i32 * stride + stride / 2);
                    if bank < 9 { elevation_map[x + z * FEAT_W] = plains_max; }
                    if bank <= 2 {
                        *cell = if channel.deep(bank) { FeatureCell::WaterDeep } else { FeatureCell::WaterShallow };
                    }
                }
            }
        } else if let Some(isles) = &isles {
            let stride = FEATURE_BLOCK_SIZE as i32;
            isles.sculpt(&micro_map, &mut elevation_map, FEAT_W, IVec2::splat(stride / 2), stride, profile);
            for (&h, cell) in elevation_map.iter().zip(&mut feature_map) {
                *cell = isles.feature(h);
            }
        } else if settings.lakes != 0 { mark_water_bodies(&elevation_map, &mut feature_map, profile, seed); }
        let thickness = generator.features(profile, &elevation_map, &mut feature_map)?;
        mark_trees(&elevation_map, &mut feature_map, vegetation, &mut rng);
        mark_berries(&elevation_map, &mut feature_map, profile, vegetation, &mut rng);
        mark_scattered(&elevation_map, &mut feature_map, vegetation, seed, &mut rng);

        Ok(Self {
            rock_layers: RockLayers::default(),
            seed, settings, rows: feat_h, thickness, cavern, isles,
            biome_id: biome_id.clone(),
            biome,
            profile,
            micro_map,
            underground_micro_map,
            elevation_map,
            feature_map,
        })
    }

    //封闭地图使用独立河道与地下生态。
    pub(crate) fn is_cavern(&self) -> bool { self.cavern.is_some() }

    //按本局瓦片数换算实际地图边长。
    pub fn width(&self) -> usize {
        usize::from(self.settings.tiles) * MAP_TILE
    }

    //按地貌格查询地层厚度，常规地形不分配厚度图。
    #[inline]
    pub fn thickness_at(&self, wx: i32, wz: i32) -> u16 {
        if self.thickness.is_empty() { return u16::MAX; }
        let (x, z) = self.world_to_feat(wx, wz);
        self.thickness[x + z * FEAT_W]
    }

    //查询世界绝对坐标所在的宏块索引。
    #[inline]
    pub fn world_to_micro(&self, wx: i32, wz: i32) -> (usize, usize) {
        let mx = (wx + (MACRO_BLOCK_SIZE as i32 / 2))
            .div_euclid(MACRO_BLOCK_SIZE as i32)
            .clamp(0, MICRO_W as i32 - 1) as usize;
        let mz = (wz + (MACRO_BLOCK_SIZE as i32 / 2))
            .div_euclid(MACRO_BLOCK_SIZE as i32)
            .clamp(0, (self.rows / 2) as i32) as usize;
        (mx, mz)
    }

    //查询世界绝对坐标所在的地貌格索引。
    #[inline]
    pub fn world_to_feat(&self, wx: i32, wz: i32) -> (usize, usize) {
        let fx = wx
            .div_euclid(FEATURE_BLOCK_SIZE as i32)
            .clamp(0, FEAT_W as i32 - 1) as usize;
        let fz = wz
            .div_euclid(FEATURE_BLOCK_SIZE as i32)
            .clamp(0, self.rows as i32 - 1) as usize;
        (fx, fz)
    }

    #[inline]
    pub fn micro_elevation_at(&self, wx: i32, wz: i32) -> i32 {
        let (mx, mz) = self.world_to_micro(wx, wz);
        self.micro_map[mx + mz * MICRO_W]
    }

    //保留原始岩面供旧地图重建矿床，新地图在平原和丘陵留出一层底土。
    #[inline]
    pub fn underground_rock_at(&self, wx: i32, wz: i32) -> i32 {
        let (mx, mz) = self.world_to_micro(wx, wz);
        let i = mx + mz * MICRO_W;
        let rock = self.underground_micro_map[i];
        if self.rock_layers == RockLayers::Original { return rock; }
        let surface = self.micro_map[i];
        let ceiling = if surface > self.profile.foothills_max() { surface }
            else { (surface - self.profile.mountains.step_size.max(1)).max(1) };
        rock.min(ceiling)
    }

    #[inline]
    pub fn feature_at(&self, wx: i32, wz: i32) -> FeatureCell {
        let (fx, fz) = self.world_to_feat(wx, wz);
        self.feature_map[fx + fz * FEAT_W]
    }

    #[inline]
    pub fn terrain_kind_of(&self, elev: i32) -> TerrainKind {
        if elev <= self.profile.plains_max() {
            TerrainKind::Plains
        } else if elev <= self.profile.foothills_max() {
            TerrainKind::Foothills
        } else {
            TerrainKind::Mountains
        }
    }

    //只细化选中落地区的悬崖岩突。
    pub fn build_detailed_heightmap(&self, size_x: usize, size_z: usize, offset: IVec2) -> Vec<i32> {
        let mut tile_map = vec![0i32; size_x * size_z];
        for z in 0..size_z {
            let wz = z as i32 + offset.y;
            let row = z * size_x;
            for x in 0..size_x {
                let wx = x as i32 + offset.x;
                tile_map[row + x] = self.micro_elevation_at(wx, wz);
            }
        }
        apply_terrain_detailer(&mut tile_map, size_x, size_z, offset, self.profile, self.seed);
        if let Some(layout) = self.cavern {
            layout.sculpt(&mut tile_map, size_x, offset, 1, self.profile);
        }
        tile_map
    }
}

// -----------------------------------------------------------------------------
//生成分层岩突和平原的一格缓坡。
// -----------------------------------------------------------------------------

fn apply_terrain_detailer(
    tile_map: &mut [i32],
    w: usize,
    h: usize,
    offset: IVec2,
    profile: TerrainProfile,
    seed: u32,
) {
    let old_map = tile_map.to_vec();
    let max_layers = profile
        .detail_mountains
        .depth
        .layer_count
        .max(profile.detail_foothills.depth.layer_count)
        .max(1) as u8;

    // 预扫描全部陡崖边缘像素及其外法线（至多 2 条法线构成凸角）
    let mut normals_buf: Vec<([i8; 2], [i8; 2], u8)> = vec![([0, 0], [0, 0], 0); w * h];
    let mut edge_indices: Vec<usize> = Vec::with_capacity(w * h / 16);
    for z in 1..h.saturating_sub(1) {
        let row = z * w;
        for x in 1..w.saturating_sub(1) {
            let idx = row + x;
            let alt = old_map[idx];
            let mut n0 = [0i8; 2];
            let mut n1 = [0i8; 2];
            let mut cnt = 0u8;
            for &(dx, dz) in &[(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let nb = old_map[(z as i32 + dz) as usize * w + (x as i32 + dx) as usize];
                if alt > nb {
                    if cnt == 0 {
                        n0 = [dx as i8, dz as i8];
                        cnt = 1;
                    } else if cnt == 1 {
                        n1 = [dx as i8, dz as i8];
                        cnt = 2;
                    }
                }
            }
            if cnt > 0 {
                normals_buf[idx] = (n0, n1, cnt);
                edge_indices.push(idx);
            }
        }
    }

    let mut depth_map = vec![0u8; w * h];
    let mut traversed = vec![false; w * h];

    // 第 1 层岩突并记录每个边沿允许外扩的总层数 depth_map
    for &idx in &edge_indices {
        let x = idx % w;
        let z = idx / w;
        let gx = x as i32 + offset.x;
        let gz = z as i32 + offset.y;
        let (n0, n1, cnt) = normals_buf[idx];
        let old_alt = old_map[idx];
        let kind = terrain_kind(profile, old_alt);

        if kind != TerrainKind::Plains && cnt > 1 {
            //丘陵和山地的凸角保持原轮廓。
            continue;
        }
        let (step_size, depth_cfg, height_cfg, depth_val, drop_h) = match kind {
            TerrainKind::Plains => (
                profile.plains.step_size,
                DetailFnParams {
                    octaves: 1,
                    persistence_ratio: 0.2,
                    amplitude: 1.0,
                    layer_thickness: 1,
                    layer_count: 1,
                    unit_length: 8,
                },
                DetailFnParams {
                    octaves: 1,
                    persistence_ratio: 0.1,
                    amplitude: 1.0,
                    layer_thickness: 1,
                    layer_count: 1,
                    unit_length: 8,
                },
                1u8,
                1i32,
            ),
            TerrainKind::Foothills => {
                let dcfg = profile.detail_foothills.depth;
                let hcfg = profile.detail_foothills.height;
                let dv = detail_depth_fn(dcfg, seed, gx, gz);
                let dh = detail_height_fn(hcfg, profile.foothills.step_size, seed, gx, gz);
                (profile.foothills.step_size, dcfg, hcfg, dv, dh)
            }
            TerrainKind::Mountains => {
                let dcfg = profile.detail_mountains.depth;
                let hcfg = profile.detail_mountains.height;
                let dv = detail_depth_fn(dcfg, seed, gx, gz);
                let dh = detail_height_fn(hcfg, profile.mountains.step_size, seed, gx, gz);
                (profile.mountains.step_size, dcfg, hcfg, dv, dh)
            }
            TerrainKind::Water => continue,
        };
        let _ = height_cfg;
        if depth_cfg.layer_count <= 0 {
            continue;
        }
        depth_map[idx] = depth_val;
        let base = old_alt - step_size;
        let alt = snap_altitude(old_alt - drop_h, base, step_size);
        let thick = depth_cfg.layer_thickness.max(1);

        let mut dirs = [[0i8; 2]; 3];
        let dir_count = if cnt == 1 {
            dirs[0] = n0;
            1
        } else {
            dirs[0] = n0;
            dirs[1] = n1;
            dirs[2] = [n0[0] + n1[0], n0[1] + n1[1]];
            3
        };
        for d in &dirs[..dir_count] {
            for k in 1..=thick {
                let px = x as i32 + k * d[0] as i32;
                let pz = z as i32 + k * d[1] as i32;
                set_protrusion(tile_map, &mut traversed, w, h, px, pz, alt);
            }
        }
    }

    //逐层生成悬崖台阶的岩突。
    for layer in 2..=max_layers {
        for &idx in &edge_indices {
            if depth_map[idx] < layer {
                continue;
            }
            let (n0, _, cnt) = normals_buf[idx];
            if cnt != 1 {
                continue;
            }
            let x = idx % w;
            let z = idx / w;
            let old_alt = old_map[idx];
            let kind = terrain_kind(profile, old_alt);
            let (step_size, depth_thick, height_thick) = match kind {
                TerrainKind::Foothills => (
                    profile.foothills.step_size,
                    profile.detail_foothills.depth.layer_thickness.max(1),
                    profile.detail_foothills.height.layer_thickness.max(1),
                ),
                TerrainKind::Mountains => (
                    profile.mountains.step_size,
                    profile.detail_mountains.depth.layer_thickness.max(1),
                    profile.detail_mountains.height.layer_thickness.max(1),
                ),
                _ => continue,
            };
            let base = old_alt - step_size;
            let nx = n0[0] as i32;
            let nz = n0[1] as i32;
            let bx = x as i32 + (layer as i32 - 1) * depth_thick * nx;
            let bz = z as i32 + (layer as i32 - 1) * depth_thick * nz;
            if bx < 0 || bz < 0 || bx >= w as i32 || bz >= h as i32 {
                continue;
            }
            let b_alt = tile_map[bz as usize * w + bx as usize];
            let border_off = edge_border_offset(tile_map, w, h, height_thick, bx, bz, nx, nz);
            let inset = detail_inset_fn(seed, bx + offset.x, bz + offset.y);
            let alt = snap_altitude(b_alt - height_thick * inset - border_off, base, step_size);
            for k in 1..=depth_thick {
                let px = bx + k * nx;
                let pz = bz + k * nz;
                set_protrusion(tile_map, &mut traversed, w, h, px, pz, alt);
            }
        }
    }
}

#[inline]
fn snap_altitude(altitude: i32, base: i32, step_size: i32) -> i32 {
    if step_size > 2 && altitude <= base + 1 {
        base
    } else {
        altitude.max(base)
    }
}

#[inline]
fn set_protrusion(
    tile_map: &mut [i32],
    traversed: &mut [bool],
    w: usize,
    h: usize,
    x: i32,
    z: i32,
    altitude: i32,
) {
    if x < 0 || z < 0 || x >= w as i32 || z >= h as i32 {
        return;
    }
    let idx = z as usize * w + x as usize;
    if altitude > tile_map[idx] || !traversed[idx] {
        //只抬高低处，保留较高台阶的轮廓。
        if altitude > tile_map[idx] {
            tile_map[idx] = altitude;
            traversed[idx] = true;
        }
    }
}

#[inline]
fn edge_border_offset(
    tile_map: &[i32],
    w: usize,
    h: usize,
    threshold: i32,
    i: i32,
    j: i32,
    dx: i32,
    dy: i32,
) -> i32 {
    let alt = tile_map[j as usize * w + i as usize];
    for &(sx, sy) in &[(i + dy, j + dx), (i - dy, j - dx)] {
        if sx >= 0 && sy >= 0 && sx < w as i32 && sy < h as i32 {
            let delta = alt - tile_map[sy as usize * w + sx as usize];
            if delta >= threshold {
                return delta;
            }
        }
    }
    0
}

fn detail_depth_fn(cfg: DetailFnParams, seed: u32, x: i32, y: i32) -> u8 {
    let unit = cfg.unit_length.max(1);
    let qx = x - x.rem_euclid(unit);
    let qy = y - y.rem_euclid(unit);
    let lc = cfg.layer_count.max(1) as f32;
    let d = proportional_simplex_noise(
        cfg.octaves,
        cfg.persistence_ratio,
        unit as f32,
        0.5 * lc,
        cfg.amplitude * lc,
        1.0,
        seed.wrapping_add(131),
        qx as f32,
        qy as f32,
    );
    (d.round() as i32).clamp(1, cfg.layer_count.max(1)) as u8
}

fn detail_height_fn(cfg: DetailFnParams, step_size: i32, seed: u32, x: i32, y: i32) -> i32 {
    let unit = cfg.unit_length.max(1);
    let thick = cfg.layer_thickness.max(1);
    let qx = x - x.rem_euclid(unit);
    let qy = y - y.rem_euclid(unit);
    let s = step_size as f32;
    let h = proportional_simplex_noise(
        cfg.octaves,
        cfg.persistence_ratio,
        unit as f32,
        0.5 * s,
        cfg.amplitude * s,
        1.0,
        seed.wrapping_add(277),
        qx as f32,
        qy as f32,
    );
    (thick * (h / thick as f32).round() as i32).clamp(0, step_size)
}

fn detail_inset_fn(seed: u32, x: i32, y: i32) -> i32 {
    let qx = x - x.rem_euclid(4);
    let qy = y - y.rem_euclid(4);
    let v = proportional_simplex_noise(
        3,
        0.02,
        4.0,
        1.5,
        5.0,
        1.0,
        seed.wrapping_add(521),
        qy as f32,
        qx as f32,
    );
    (v.round() as i32).max(1)
}

// -----------------------------------------------------------------------------
//处理局部高程和地下岩层。
// -----------------------------------------------------------------------------

#[inline]
fn terrain_kind(profile: TerrainProfile, elev: i32) -> TerrainKind {
    if elev <= profile.plains_max() {
        TerrainKind::Plains
    } else if elev <= profile.foothills_max() {
        TerrainKind::Foothills
    } else {
        TerrainKind::Mountains
    }
}

fn terrain_elevations(p: TerrainProfile) -> Vec<i32> {
    let mut out = Vec::new();
    let mut push_band = |base: i32, step: i32, count: i32| {
        for k in 1..=count {
            out.push(base + step * k);
        }
    };
    push_band(p.height_base, p.plains.step_size, p.plains.step_count);
    push_band(p.plains_max(), p.foothills.step_size, p.foothills.step_count);
    push_band(p.foothills_max(), p.mountains.step_size, p.mountains.step_count);
    out
}

fn mountain_elevations(p: TerrainProfile) -> Vec<i32> {
    let mut out = Vec::new();
    let step = p.mountains.step_size.max(1);
    let min = p.foothills_max() % step;
    let max = p.peak();
    let mut v = min;
    while v <= max {
        out.push(v);
        v += step;
    }
    out
}

fn quantize_nearest(centroids: &[i32], value: f32) -> i32 {
    if centroids.is_empty() {
        return value.round() as i32;
    }
    if value <= centroids[0] as f32 {
        return centroids[0];
    }
    let last = centroids[centroids.len() - 1];
    if value >= last as f32 {
        return last;
    }
    for pair in centroids.windows(2) {
        let lo = pair[0];
        let hi = pair[1];
        if value <= hi as f32 {
            return if (value - lo as f32) < (hi as f32 - value) { lo } else { hi };
        }
    }
    last
}

fn percentile_altitude(values: &[f32], percentile: f32) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let idx = ((0.01 * percentile * sorted.len() as f32).round() as usize)
        .saturating_sub(1)
        .min(sorted.len().saturating_sub(1));
    sorted[idx]
}

//削去三面被包围的单格突刺。
fn remove_juts_micro(map: &mut [i32]) {
    let micro_h = map.len() / MICRO_W;
    for j in 1..micro_h - 1 {
        for i in 1..MICRO_W - 1 {
            let off = i + j * MICRO_W;
            let val = map[off];
            let mut nbs = [
                map[off - 1],
                map[off + 1],
                map[off - MICRO_W],
                map[off + MICRO_W],
            ];
            let mut hi = 0;
            let mut lo = 0;
            for &n in &nbs {
                if val < n {
                    hi += 1;
                } else if val > n {
                    lo += 1;
                }
            }
            if hi == 3 {
                nbs.sort_unstable();
                map[off] = nbs[1];
            } else if lo == 3 {
                nbs.sort_unstable();
                map[off] = nbs[2];
            }
        }
    }
}

//填平四面环高的孤立坑洞。
fn fill_holes_micro(map: &mut [i32]) {
    let micro_h = map.len() / MICRO_W;
    for j in 1..micro_h - 1 {
        for i in 1..MICRO_W - 1 {
            let off = i + j * MICRO_W;
            let val = map[off];
            let m = map[off - 1]
                .min(map[off + 1])
                .min(map[off - MICRO_W])
                .min(map[off + MICRO_W]);
            if val < m {
                map[off] = m;
            }
        }
    }
}

// _grow_peaks：将单格山尖扩成 2×2 宽阔平顶台地
fn grow_peaks_micro(map: &mut [i32]) {
    let micro_h = map.len() / MICRO_W;
    for j in 1..micro_h - 1 {
        for i in 1..MICRO_W - 1 {
            let off = i + j * MICRO_W;
            let val = map[off];
            let l = map[off - 1];
            let r = map[off + 1];
            let t = map[off - MICRO_W];
            let b = map[off + MICRO_W];
            if val <= l || val <= r || val <= t || val <= b {
                continue;
            }
            let base_h = l.max(r).max(t).max(b);
            for dj in -2i32..=-1 {
                for di in -2i32..=-1 {
                    let x0 = i as i32 + di;
                    let y0 = j as i32 + dj;
                    if x0 < 1 || y0 < 1 || x0 + 4 >= MICRO_W as i32 || y0 + 4 >= micro_h as i32 {
                        continue;
                    }
                    let mut ok = true;
                    'check: for yy in y0..y0 + 4 {
                        for xx in x0..x0 + 4 {
                            if map[xx as usize + yy as usize * MICRO_W] < base_h {
                                ok = false;
                                break 'check;
                            }
                        }
                    }
                    if ok {
                        for yy in (y0 + 1)..(y0 + 3) {
                            for xx in (x0 + 1)..(x0 + 3) {
                                map[xx as usize + yy as usize * MICRO_W] = val;
                            }
                        }
                    }
                }
            }
        }
    }
}

//在开阔平原上按 11 种 3×3 模板刻出下沉 2 格的泥土/沙地盆地
fn add_plains_valleys(map: &mut [i32], profile: TerrainProfile, rng: &mut LcgRng) {
    let micro_h = map.len() / MICRO_W;
    let plains_max = profile.plains_max();
    let valley_h = profile.valley_level();
    let mut raw = vec![0.0f32; MICRO_W * micro_h];
    for j in 0..micro_h {
        for i in 0..MICRO_W {
            let is_edge = i == 0 || j == 0 || i + 1 == MICRO_W || j + 1 == micro_h;
            raw[i + j * MICRO_W] = if is_edge {
                -10.0
            } else if map[i + j * MICRO_W] != plains_max {
                -100.0
            } else {
                1.0
            };
        }
    }
    let filtered = filter_2d_0125(&raw, MICRO_W, micro_h);
    let mut sites: Vec<(usize, usize)> = Vec::new();
    for j in 2..micro_h.saturating_sub(5) {
        for i in 2..MICRO_W.saturating_sub(5) {
            if filtered[i + j * MICRO_W] > 0.0 {
                sites.push((i - 1, j - 1));
            }
        }
    }
    if sites.is_empty() {
        return;
    }
    let attempts = ((sites.len() as f32) * 0.015).round().max(1.0) as usize;
    for _ in 0..attempts {
        let (sx, sy) = sites[rng.range_usize(sites.len())];
        if sx < 2 || sy < 2 || sx + 5 >= MICRO_W || sy + 5 >= micro_h {
            continue;
        }
        let mut all_plains = true;
        'scan: for yy in (sy - 2)..(sy + 5) {
            for xx in (sx - 2)..(sx + 5) {
                if map[xx + yy * MICRO_W] != plains_max {
                    all_plains = false;
                    break 'scan;
                }
            }
        }
        if !all_plains {
            continue;
        }
        let shape = VALLEY_SHAPES[rng.range_usize(VALLEY_SHAPES.len())];
        let rot90 = rng.next_bool();
        let flip_x = rng.next_bool();
        let flip_y = rng.next_bool();
        for ly in 0..3i32 {
            for lx in 0..3i32 {
                let mut tx = lx - 1;
                let mut ty = ly - 1;
                if rot90 {
                    let old_x = tx;
                    tx = -ty;
                    ty = old_x;
                }
                if flip_x {
                    tx = -tx;
                }
                if flip_y {
                    ty = -ty;
                }
                let bit = shape[((ty + 1) * 3 + (tx + 1)) as usize];
                map[(sx + lx as usize) + (sy + ly as usize) * MICRO_W] =
                    if bit == 1 { plains_max } else { valley_h };
            }
        }
    }
}

//保证丘陵崖壁露出土层条带，深层山体下方才过渡为裸岩
fn generate_underground_micro(
    surface_micro: &[i32],
    profile: TerrainProfile,
    mtn_centroids: &[i32],
    shift: i32,
) -> Vec<i32> {
    let micro_h = surface_micro.len() / MICRO_W;
    let m_base = profile.foothills_max();
    let m_step = profile.mountains.step_size.max(1);
    let rock_line = m_step;
    let mut unfiltered = vec![0.0f32; MICRO_W * micro_h];
    for (dst, &s) in unfiltered.iter_mut().zip(surface_micro.iter()) {
        *dst = if s > m_base {
            s as f32
        } else {
            (s - m_step * 2).max(rock_line) as f32
        };
    }
    let filtered = filter_2d_0125(&unfiltered, MICRO_W, micro_h);
    let mut out = vec![rock_line; MICRO_W * micro_h];
    for i in 0..out.len() {
        let s = surface_micro[i];
        out[i] = if s > m_base {
            s
        } else {
            let mut r = quantize_nearest(mtn_centroids, filtered[i]);
            if r > s - m_step {
                r -= m_step;
            }
            if r <= 0 { rock_line } else { r }
        };
        if shift != 0 { out[i] = (out[i] + shift).clamp(1, s); }
    }
    out
}

// -----------------------------------------------------------------------------
//依照水域和植被分布为特征格分配地貌。
// -----------------------------------------------------------------------------

fn is_flat_elev(elev: &[i32], x: usize, z: usize, radius: usize) -> bool {
    let center = elev[x + z * FEAT_W];
    let x0 = x.saturating_sub(radius);
    let x1 = (x + radius).min(FEAT_W - 1);
    let z0 = z.saturating_sub(radius);
    let z1 = (z + radius).min(elev.len() / FEAT_W - 1);
    for zz in z0..=z1 {
        let row = zz * FEAT_W;
        for xx in x0..=x1 {
            if elev[row + xx] != center {
                return false;
            }
        }
    }
    true
}

fn mark_water_bodies(
    elevation_map: &[i32],
    feature_map: &mut [FeatureCell],
    profile: TerrainProfile,
    seed: u32,
) {
    let feat_h = feature_map.len() / FEAT_W;
    let wc = profile.water_noise;
    //平滑平坦度掩码，让湖泊远离悬崖边缘。
    let mut raw_mod = vec![0.0f32; FEAT_W * feat_h];
    for z in 0..feat_h {
        for x in 0..FEAT_W {
            raw_mod[x + z * FEAT_W] = if is_flat_elev(elevation_map, x, z, 1) {
                0.0
            } else {
                -wc.range
            };
        }
    }
    let modifier = filter_2d_0125(&raw_mod, FEAT_W, feat_h);

    //按群系的噪声阈值标记浅水区。
    for z in 1..feat_h - 1 {
        for x in 1..FEAT_W - 1 {
            let idx = x + z * FEAT_W;
            let elev = elevation_map[idx];
            let mean = match terrain_kind(profile, elev) {
                TerrainKind::Plains => wc.mean_plains,
                TerrainKind::Foothills => wc.mean_foothills,
                _ => wc.mean_mountains,
            };
            let v = proportional_simplex_noise(
                wc.octaves,
                wc.persistence_ratio,
                wc.bandlimit,
                mean,
                wc.range,
                wc.aspect_ratio,
                seed.wrapping_add(509),
                (x + 1) as f32,
                (z + 1) as f32,
            ) + modifier[idx];
            if v > 0.0 {
                feature_map[idx] = FeatureCell::WaterShallow;
            }
        }
    }

    //填平三面环水的细半岛并去掉孤立水坑。
    for z in 1..feat_h - 1 {
        for x in 1..FEAT_W - 1 {
            let idx = x + z * FEAT_W;
            if !feature_map[idx].is_water() {
                let w_nbs = usize::from(feature_map[idx - 1].is_water())
                    + usize::from(feature_map[idx + 1].is_water())
                    + usize::from(feature_map[idx - FEAT_W].is_water())
                    + usize::from(feature_map[idx + FEAT_W].is_water());
                if w_nbs >= 3 && elevation_map[idx] == elevation_map[idx - 1] {
                    feature_map[idx] = FeatureCell::WaterShallow;
                }
            }
        }
    }
    for z in 1..feat_h - 1 {
        for x in 1..FEAT_W - 1 {
            let idx = x + z * FEAT_W;
            if feature_map[idx].is_water() {
                let has_nb = feature_map[idx - 1].is_water()
                    || feature_map[idx + 1].is_water()
                    || feature_map[idx - FEAT_W].is_water()
                    || feature_map[idx + FEAT_W].is_water();
                if !has_nb {
                    feature_map[idx] = FeatureCell::None;
                }
            }
        }
    }

    //八个相邻格水位一致时将中心格标为深水。
    let shallow_copy = feature_map.to_vec();
    for z in 1..feat_h - 1 {
        for x in 1..FEAT_W - 1 {
            let idx = x + z * FEAT_W;
            if !shallow_copy[idx].is_water() {
                continue;
            }
            let e = elevation_map[idx];
            let mut all_water = true;
            'ring: for dz in -1i32..=1 {
                for dx in -1i32..=1 {
                    let ni = (x as i32 + dx) as usize + (z as i32 + dz) as usize * FEAT_W;
                    if !shallow_copy[ni].is_water() || elevation_map[ni] != e {
                        all_water = false;
                        break 'ring;
                    }
                }
            }
            if all_water {
                feature_map[idx] = FeatureCell::WaterDeep;
            }
        }
    }
}

//按累计权重选择物种，保留小于一的权重。
fn choose<'a, T>(items: &'a [(f32, T)], rng: &mut LcgRng) -> Option<&'a T> {
    let (total, _) = items.last()?;
    let roll = rng.next_f32() * total;
    let index = items.partition_point(|(weight, _)| *weight <= roll).min(items.len() - 1);
    Some(&items[index].1)
}

//水岸与坡度影响林地密度，抽取树种后再按该树种的阈值决定大小。
fn mark_trees(
    elevation_map: &[i32],
    feature_map: &mut [FeatureCell],
    vegetation: &Vegetation,
    rng: &mut LcgRng,
) {
    let feat_h = feature_map.len() / FEAT_W;
    let mut noise = vec![0.0f32; FEAT_W * feat_h];
    for z in 0..feat_h {
        for x in 0..FEAT_W {
            let idx = x + z * FEAT_W;
            let band = vegetation.band(elevation_map[idx]).forest;
            let mut mean = band.mean;
            if feature_map[idx].is_water() {
                mean += vegetation.forest_offset.water;
            }
            if !is_flat_elev(elevation_map, x, z, 1) {
                mean += vegetation.forest_offset.boundary;
            }
            if x == 0 || z == 0 || x + 1 == FEAT_W || z + 1 == feat_h {
                mean -= 20.0;
            }
            noise[idx] = if band.std_dev > 0.01 {
                rng.gaussian(mean, band.std_dev)
            } else {
                mean
            };
        }
    }
    let density = filter_2d_0125(&noise, FEAT_W, feat_h);
    for (idx, &value) in density.iter().enumerate() {
        if feature_map[idx] != FeatureCell::None || value <= 0.0 { continue; }
        let band = vegetation.band(elevation_map[idx]);
        let Some(tree) = choose(&band.trees, rng) else { continue; };
        let size = tree.sizes.partition_point(|(min, _)| *min <= value.round()) - 1;
        let mut site = tree.sizes[size].1;
        if let Some((percent, ancient)) = tree.ancient
            && size + 1 == tree.sizes.len() && rng.next_f32() * 100.0 < percent {
            site = Some(ancient);
        }
        let level = ((value / 7.5).ceil() as i32).clamp(1, 4) as u8;
        if rng.next_f32() < band.forest.density {
            feature_map[idx] = FeatureCell::Tree(level, site);
        } else if band.forest.density > 0.5 {
            //密林疏伐留下的空位不再填充浆果和草本。
            feature_map[idx] = FeatureCell::Thinned(level);
        }
    }
}

//浆果使用较窄的六阶滤波，允许出现在丘陵，避开谷地和山地。
fn mark_berries(
    elevation_map: &[i32],
    feature_map: &mut [FeatureCell],
    profile: TerrainProfile,
    vegetation: &Vegetation,
    rng: &mut LcgRng,
) {
    let feat_h = feature_map.len() / FEAT_W;
    const KERNEL_050_6: [f32; 7] = [
        -0.008724918, 0.00031118345, 0.25193834, 0.5129508, 0.25193834, 0.00031118345, -0.008724918,
    ];
    let berry = &vegetation.berries;
    let mut noise = vec![0.0f32; FEAT_W * feat_h];
    for z in 0..feat_h {
        for x in 0..FEAT_W {
            let idx = x + z * FEAT_W;
            let mut mean = berry.mean;
            if feature_map[idx].is_tree() { mean += vegetation.tree_offset; }
            if feature_map[idx].is_water() { mean += berry.mean_offset.water; }
            if !is_flat_elev(elevation_map, x, z, 1) { mean += berry.mean_offset.boundary; }
            noise[idx] = rng.gaussian(mean, berry.std_dev);
        }
    }
    let filtered = filter_2d(&noise, FEAT_W, feat_h, &KERNEL_050_6);
    for (idx, &value) in filtered.iter().enumerate() {
        let height = elevation_map[idx];
        if feature_map[idx] == FeatureCell::None && value > 0.0
            && height > profile.height_base + profile.plains.step_size && height <= profile.foothills_max() {
            feature_map[idx] = FeatureCell::Plant(vegetation.berry_site);
        }
    }
}

//植物和岩石各自扰动采样点。先完成所有植物的抽取，再在余下的空格中放置岩石。
fn mark_scattered(
    elevation_map: &[i32],
    feature_map: &mut [FeatureCell],
    vegetation: &Vegetation,
    seed: u32,
    rng: &mut LcgRng,
) {
    for rocks in [false, true] {
        for (idx, feature) in feature_map.iter_mut().enumerate() {
            if *feature != FeatureCell::None { continue; }
            let band = vegetation.band(elevation_map[idx]);
            let params = if rocks { band.boulders } else { band.scattered };
            let mut sample = |cell: usize| (cell * FEATURE_BLOCK_SIZE + 2 + rng.range_usize(FEATURE_BLOCK_SIZE - 2)) as f32;
            let x = sample(idx % FEAT_W);
            let z = sample(idx / FEAT_W);
            let noise = proportional_simplex_noise(3, 0.2, 4.0, 0.0, 1.0, 1.0, seed, x, z);
            let value = noise + params.probability - 0.5;
            if value <= 0.0 || rng.next_f32() >= params.density { continue; }
            if rocks {
                let [small, medium] = vegetation.rock_cutoffs;
                let variant = if value < params.probability * small { 0 }
                    else if value < params.probability * medium { 1 + rng.range_usize(3) }
                    else { 4 + rng.range_usize(2) };
                *feature = FeatureCell::Boulder(vegetation.rock_sites[variant]);
            } else if let Some(&site) = choose(&band.plants, rng) {
                *feature = FeatureCell::Plant(site);
            }
        }
    }
}

// -----------------------------------------------------------------------------
//边界归一化滤波与二维单纯形噪声。
// -----------------------------------------------------------------------------

fn filter_2d_0125(src: &[f32], w: usize, h: usize) -> Vec<f32> {
    filter_2d(src, w, h, &KERNEL_0125_10)
}

//按给定卷积核平滑行列，边缘只归一化实际落在图内的采样。
fn filter_2d(src: &[f32], w: usize, h: usize, kernel: &[f32]) -> Vec<f32> {
    let half = kernel.len() as i32 / 2;
    let mut temp = vec![0.0f32; w * h];
    let mut dst = vec![0.0f32; w * h];

    // 水平卷积（边界自动归一化权重）
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut sum = 0.0f32;
            let mut wsum = 0.0f32;
            for (k, &kw) in kernel.iter().enumerate() {
                let sx = x as i32 + k as i32 - half;
                if sx >= 0 && sx < w as i32 {
                    sum += src[row + sx as usize] * kw;
                    wsum += kw;
                }
            }
            temp[row + x] = if wsum > 0.0 { sum / wsum } else { src[row + x] };
        }
    }
    // 垂直卷积
    for x in 0..w {
        for y in 0..h {
            let mut sum = 0.0f32;
            let mut wsum = 0.0f32;
            for (k, &kw) in kernel.iter().enumerate() {
                let sy = y as i32 + k as i32 - half;
                if sy >= 0 && sy < h as i32 {
                    sum += temp[sy as usize * w + x] * kw;
                    wsum += kw;
                }
            }
            dst[y * w + x] = if wsum > 0.0 { sum / wsum } else { temp[y * w + x] };
        }
    }
    dst
}

//按比例采样单纯形噪声。
// 最高频受 bandlimit 约束，每增加一倍频向下拓展 2 倍波长；persistence = persistence_ratio^(1/octaves)
pub fn proportional_simplex_noise(
    octaves: u8,
    persistence_ratio: f32,
    bandlimit: f32,
    mean: f32,
    range: f32,
    aspect_ratio: f32,
    seed: u32,
    x: f32,
    y: f32,
) -> f32 {
    let oct = octaves.clamp(1, 8);
    let persistence = persistence_ratio.clamp(1e-4, 1.0).powf(1.0 / oct as f32);
    let bl = bandlimit.max(0.25);
    let ar = aspect_ratio.max(0.1);
    let sx = ar.sqrt();
    let sy = 1.0 / sx;
    let mut freq = 1.0 / (bl * (1u32 << (oct - 1)) as f32);
    let mut amp = 1.0f32;
    let mut total = 0.0f32;
    let mut amp_sum = 0.0f32;
    for k in 0..oct {
        let s = seed.wrapping_add(u32::from(k).wrapping_mul(0x9E37_79B9));
        total += simplex_2d(x * sx * freq, y * sy * freq, s) * amp;
        amp_sum += amp;
        freq *= 2.0;
        amp *= persistence;
    }
    //将噪声从 [-1, 1] 缩放到 [-0.5, 0.5]。
    let raw = ((total / amp_sum.max(1e-5)) * 0.56).clamp(-0.5, 0.5);
    mean + raw * range
}

// 经典无方向伪影 2D Simplex 噪声（输出范围 [-1.0, 1.0]）
//地形细节与岩柱表面共用二维单纯形噪声。
#[inline]
pub(super) fn simplex_2d(xin: f32, yin: f32, seed: u32) -> f32 {
    const F2: f32 = 0.366_025_4; // 0.5 * (sqrt(3) - 1)
    const G2: f32 = 0.211_324_87; // (3 - sqrt(3)) / 6

    let s = (xin + yin) * F2;
    let i = (xin + s).floor() as i32;
    let j = (yin + s).floor() as i32;
    let t = (i + j) as f32 * G2;
    let x0 = xin - (i as f32 - t);
    let y0 = yin - (j as f32 - t);

    let (i1, j1) = if x0 > y0 { (1, 0) } else { (0, 1) };
    let x1 = x0 - i1 as f32 + G2;
    let y1 = y0 - j1 as f32 + G2;
    let x2 = x0 - 1.0 + 2.0 * G2;
    let y2 = y0 - 1.0 + 2.0 * G2;

    let mut n = 0.0f32;
    let t0 = 0.5 - x0 * x0 - y0 * y0;
    if t0 > 0.0 {
        let t02 = t0 * t0;
        n += t02 * t02 * grad_dot(i, j, seed, x0, y0);
    }
    let t1 = 0.5 - x1 * x1 - y1 * y1;
    if t1 > 0.0 {
        let t12 = t1 * t1;
        n += t12 * t12 * grad_dot(i + i1, j + j1, seed, x1, y1);
    }
    let t2 = 0.5 - x2 * x2 - y2 * y2;
    if t2 > 0.0 {
        let t22 = t2 * t2;
        n += t22 * t22 * grad_dot(i + 1, j + 1, seed, x2, y2);
    }
    70.0 * n
}

#[inline]
fn grad_dot(ix: i32, iy: i32, seed: u32, x: f32, y: f32) -> f32 {
    const GRADS: [(f32, f32); 12] = [
        (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0),
        (1.0, 0.0), (-1.0, 0.0), (1.0, 0.0), (-1.0, 0.0),
        (0.0, 1.0), (0.0, -1.0), (0.0, 1.0), (0.0, -1.0),
    ];
    let mut h = (ix as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((iy as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    let (gx, gy) = GRADS[((h ^ (h >> 16)) as usize) % 12];
    gx * x + gy * y
}

//只用于蓝图生成的确定性随机序列。
pub(super) struct LcgRng(u32);

impl LcgRng {
    //按地块种子初始化独立序列。
    pub(super) fn new(seed: u32) -> Self {
        Self(seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223))
    }

    #[inline]
    fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0
    }

    //采样单位区间。
    #[inline]
    pub(super) fn next_f32(&mut self) -> f32 {
        ((self.next_u32() >> 8) as f32 + 0.5) / ((1u32 << 24) as f32)
    }

    #[inline]
    fn next_bool(&mut self) -> bool {
        (self.next_u32() & 0x10000) != 0
    }

    //按候选数抽取下标。
    #[inline]
    pub(super) fn range_usize(&mut self, max_exclusive: usize) -> usize {
        if max_exclusive <= 1 {
            0
        } else {
            ((u64::from(self.next_u32()) * max_exclusive as u64) >> 32) as usize
        }
    }

    //用 Box-Muller 变换采样正态分布。
    fn gaussian(&mut self, mean: f32, std_dev: f32) -> f32 {
        let u1 = self.next_f32().max(1e-6);
        let u2 = self.next_f32();
        let z0 = (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos();
        mean + z0 * std_dev
    }
}
