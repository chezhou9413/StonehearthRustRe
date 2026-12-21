use sh_assets::i18n::ExpectText as _;
pub(crate) mod scenery;
pub(crate) mod ore;
mod landmark_color;
mod map_hooks;
mod vanilla_gen;
mod cavern;
mod archipelago;

pub use vanilla_gen::{FEAT_W, FEATURE_BLOCK_SIZE, FeatureCell, VanillaWorldBlueprint};

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::{IVec2, IVec3, Vec3};
use rayon::prelude::*;
use sh_assets::palette::BiomePalette;

pub const CHUNK_SIZE: usize = 16;
pub const CHUNK_VOLUME: usize = CHUNK_SIZE * CHUNK_SIZE * CHUNK_SIZE;
//默认选址图为十二乘八块，落地区默认五乘五块。
pub const MAP_TILE: usize = 256;
pub const MAX_MAP_TILES: usize = 9;
pub const SETTLEMENT_WIDTH: usize = MAP_TILE * 5;
pub const OVERVIEW_SIZE: [usize; 2] = [12 * MAP_TILE, 8 * MAP_TILE];

// 每体素 8 位导航与环境遮蔽位掩码（零哈希表寻路热路径核心）
pub const NAV_TERRAIN_SOLID: u8 = 1 << 0;
pub const NAV_BUILT_SOLID: u8 = 1 << 1;
pub const NAV_SCAFFOLD: u8 = 1 << 2;
pub const NAV_LADDER: u8 = 1 << 3;
pub const NAV_ENTITY_BLOCKED: u8 = 1 << 4;
pub const NAV_ROAD: u8 = 1 << 5;
pub const NAV_PORTAL: u8 = 1 << 6;
pub const NAV_SHELTERED: u8 = 1 << 7;
//占地实体可能透明，有候选时仍交给精确射线判断。
const SIGHT_CANDIDATES: u8 = NAV_TERRAIN_SOLID | NAV_BUILT_SOLID | NAV_ENTITY_BLOCKED;

//地形体素的材质分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum VoxelMaterial {
    Air = 0,
    Bedrock = 1,
    Rock1 = 2,
    Rock2 = 3,
    Rock3 = 4,
    Rock4 = 5,
    Rock5 = 6,
    Rock6 = 7,
    SoilLight = 8,
    SoilDark = 9,
    Dirt = 10,
    DirtEdge = 11,
    Grass = 12,
    GrassEdge1 = 13,
    GrassEdge2 = 14,
    GrassHills = 15,
    GrassHillsEdge1 = 16,
    GrassHillsEdge2 = 17,
    WaterShallow = 18,
    WaterDeep = 19,
    Clay = 20,
    CopperVein = 21,
    TinVein = 22,
    IronVein = 23,
    SilverVein = 24,
    GoldVein = 25,
    CoalVein = 26,
    OreSlot0, OreSlot1, OreSlot2, OreSlot3, OreSlot4, OreSlot5, OreSlot6, OreSlot7,
    OreSlot8, OreSlot9, OreSlot10, OreSlot11, OreSlot12, OreSlot13, OreSlot14, OreSlot15,
    OreSlot16, OreSlot17, OreSlot18, OreSlot19, OreSlot20, OreSlot21, OreSlot22, OreSlot23,
    OreSlot24, OreSlot25, OreSlot26, OreSlot27, OreSlot28, OreSlot29, OreSlot30, OreSlot31,
}

//地层编号直接写入体素、存档与网络帧，避免每格额外保存矿种和颜色。
const MINERALS: [VoxelMaterial; sh_assets::vanilla::landmarks::MINERAL_SLOTS] = [
    VoxelMaterial::OreSlot0, VoxelMaterial::OreSlot1, VoxelMaterial::OreSlot2, VoxelMaterial::OreSlot3,
    VoxelMaterial::OreSlot4, VoxelMaterial::OreSlot5, VoxelMaterial::OreSlot6, VoxelMaterial::OreSlot7,
    VoxelMaterial::OreSlot8, VoxelMaterial::OreSlot9, VoxelMaterial::OreSlot10, VoxelMaterial::OreSlot11,
    VoxelMaterial::OreSlot12, VoxelMaterial::OreSlot13, VoxelMaterial::OreSlot14, VoxelMaterial::OreSlot15,
    VoxelMaterial::OreSlot16, VoxelMaterial::OreSlot17, VoxelMaterial::OreSlot18, VoxelMaterial::OreSlot19,
    VoxelMaterial::OreSlot20, VoxelMaterial::OreSlot21, VoxelMaterial::OreSlot22, VoxelMaterial::OreSlot23,
    VoxelMaterial::OreSlot24, VoxelMaterial::OreSlot25, VoxelMaterial::OreSlot26, VoxelMaterial::OreSlot27,
    VoxelMaterial::OreSlot28, VoxelMaterial::OreSlot29, VoxelMaterial::OreSlot30, VoxelMaterial::OreSlot31,
];

impl VoxelMaterial {
    //返回矿石在本次加载的地层目录中的位置。
    pub(crate) fn mineral_index(self) -> Option<usize> {
        (self as usize).checked_sub(Self::OreSlot0 as usize)
    }

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Bedrock,
            2 => Self::Rock1,
            3 => Self::Rock2,
            4 => Self::Rock3,
            5 => Self::Rock4,
            6 => Self::Rock5,
            7 => Self::Rock6,
            8 => Self::SoilLight,
            9 => Self::SoilDark,
            10 => Self::Dirt,
            11 => Self::DirtEdge,
            12 => Self::Grass,
            13 => Self::GrassEdge1,
            14 => Self::GrassEdge2,
            15 => Self::GrassHills,
            16 => Self::GrassHillsEdge1,
            17 => Self::GrassHillsEdge2,
            18 => Self::WaterShallow,
            19 => Self::WaterDeep,
            20 => Self::Clay,
            21 => Self::CopperVein,
            22 => Self::TinVein,
            23 => Self::IronVein,
            24 => Self::SilverVein,
            25 => Self::GoldVein,
            26 => Self::CoalVein,
            _ => v.checked_sub(Self::OreSlot0 as u8).and_then(|i| MINERALS.get(i as usize)).copied().unwrap_or(Self::Air),
        }
    }

    #[inline]
    pub fn is_air(self) -> bool {
        self == VoxelMaterial::Air
    }

    #[inline]
    pub fn is_water(self) -> bool {
        matches!(self, VoxelMaterial::WaterShallow | VoxelMaterial::WaterDeep)
    }

    #[inline]
    pub fn is_solid(self) -> bool {
        !self.is_air() && !self.is_water()
    }

    //从生物群系调色板查询材质对应的 sRGB 颜色
    pub fn color_srgb(self, palette: &BiomePalette) -> [u8; 3] {
        match self {
            VoxelMaterial::Air => [0, 0, 0],
            VoxelMaterial::Bedrock => palette.bedrock,
            VoxelMaterial::Rock1 => palette.rock_layers[0],
            VoxelMaterial::Rock2 => palette.rock_layers[1],
            VoxelMaterial::Rock3 => palette.rock_layers[2],
            VoxelMaterial::Rock4 => palette.rock_layers[3],
            VoxelMaterial::Rock5 => palette.rock_layers[4],
            VoxelMaterial::Rock6 => palette.rock_layers[5],
            VoxelMaterial::SoilLight => palette.soil_light,
            VoxelMaterial::SoilDark => palette.soil_dark,
            VoxelMaterial::Dirt => palette.dirt,
            VoxelMaterial::DirtEdge => palette.dirt_edge,
            VoxelMaterial::Grass => palette.grass,
            VoxelMaterial::GrassEdge1 => palette.grass_edge_1,
            VoxelMaterial::GrassEdge2 => palette.grass_edge_2,
            VoxelMaterial::GrassHills => palette.grass_hills,
            VoxelMaterial::GrassHillsEdge1 => palette.grass_hills_edge_1,
            VoxelMaterial::GrassHillsEdge2 => palette.grass_hills_edge_2,
            VoxelMaterial::WaterShallow => palette.water_shallow,
            VoxelMaterial::WaterDeep => palette.water_deep,
            VoxelMaterial::Clay => [182, 114, 78],
            VoxelMaterial::CopperVein => palette.copper_ore,
            VoxelMaterial::TinVein => palette.tin_ore,
            VoxelMaterial::IronVein => palette.iron_ore,
            VoxelMaterial::SilverVein => palette.silver_ore,
            VoxelMaterial::GoldVein => palette.gold_ore,
            VoxelMaterial::CoalVein => palette.coal,
            _ => palette.minerals[self as usize - Self::OreSlot0 as usize],
        }
    }

    //地表六种草地在调色板和顶点属性中使用同一顺序。
    pub const GRASSES: [Self; 6] = [Self::Grass, Self::GrassEdge1, Self::GrassEdge2,
        Self::GrassHills, Self::GrassHillsEdge1, Self::GrassHillsEdge2];

    //负值是草地色板的编号，水面保留高光。
    #[inline]
    pub fn specularity(self) -> f32 {
        if self.is_water() {
            1.0
        } else if (Self::Grass as u8..=Self::GrassHillsEdge2 as u8).contains(&(self as u8)) {
            -f32::from(self as u8 - Self::Grass as u8 + 1)
        } else {
            0.0
        }
    }
}

// 压缩体素分块存储（全空与地下纯岩块仅占 2 字节，大幅降低 1280×1280 地图内存占用）
enum ChunkVoxels {
    Empty,
    Uniform(VoxelMaterial),
    Dense(Box<[VoxelMaterial; CHUNK_VOLUME]>),
}

// 压缩导航位图分块存储
enum ChunkNav {
    Empty,
    Uniform(u8),
    Dense(Box<[u8; CHUNK_VOLUME]>),
}

// 16x16x16 地形体素分块（内嵌扁平导航位图与拓扑脏标记）
pub struct VoxelChunk {
    pub coord: IVec3,
    voxels: ChunkVoxels,
    landmark_colors: Option<Box<[Option<[u8; 3]>; CHUNK_VOLUME]>>,
    nav_flags: ChunkNav,
    //每层可能挡住视线的格数，空层可跳过逐格射线检测。
    sight_cells: [u16; CHUNK_SIZE],
    //复用拓扑的只读分区表，不为无站位的分块分配体素数组。
    stands: Option<Arc<[u16]>>,
    solid_count: u16,
    dirty: bool,
    pub nav_dirty: bool,
}

impl VoxelChunk {
    fn new(coord: IVec3) -> Self {
        Self {
            coord,
            voxels: ChunkVoxels::Empty,
            landmark_colors: None,
            nav_flags: ChunkNav::Empty,
            sight_cells: [0; CHUNK_SIZE],
            stands: None,
            solid_count: 0,
            dirty: true,
            nav_dirty: true,
        }
    }

    #[inline]
    pub fn idx(x: usize, y: usize, z: usize) -> usize {
        x + z * CHUNK_SIZE + y * CHUNK_SIZE * CHUNK_SIZE
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        matches!(self.voxels, ChunkVoxels::Empty)
    }

    // 批量拷贝分块内某一行 16 格体素材质（用于高速贪婪网格构建）
    #[inline]
    pub fn fill_row(&self, y: usize, z: usize, dst: &mut [VoxelMaterial]) {
        match &self.voxels {
            ChunkVoxels::Empty => dst.fill(VoxelMaterial::Air),
            ChunkVoxels::Uniform(mat) => dst.fill(*mat),
            ChunkVoxels::Dense(buf) => {
                let start = (y * CHUNK_SIZE + z) * CHUNK_SIZE;
                dst.copy_from_slice(&buf[start..start + CHUNK_SIZE]);
            }
        }
    }

    // 压缩均匀分块（将全部材质/导航位相同的 4KB 数组折叠为 2 字节 Uniform）
    pub fn compact(&mut self) {
        if let ChunkVoxels::Dense(buf) = &self.voxels {
            let first = buf[0];
            if buf.iter().all(|&m| m == first) {
                self.voxels = if first.is_air() {
                    ChunkVoxels::Empty
                } else {
                    ChunkVoxels::Uniform(first)
                };
            }
        }
        if let ChunkNav::Dense(buf) = &self.nav_flags {
            let first = buf[0];
            if buf.iter().all(|&f| f == first) {
                self.nav_flags = if first == 0 {
                    ChunkNav::Empty
                } else {
                    ChunkNav::Uniform(first)
                };
            }
        }
    }

    #[inline]
    pub fn get_local(&self, x: usize, y: usize, z: usize) -> VoxelMaterial {
        match &self.voxels {
            ChunkVoxels::Empty => VoxelMaterial::Air,
            ChunkVoxels::Uniform(mat) => *mat,
            ChunkVoxels::Dense(buf) => buf[Self::idx(x, y, z)],
        }
    }

    fn ensure_dense_voxels(&mut self) -> &mut [VoxelMaterial; CHUNK_VOLUME] {
        let fill = match self.voxels {
            ChunkVoxels::Dense(ref mut buf) => return buf,
            ChunkVoxels::Empty => VoxelMaterial::Air,
            ChunkVoxels::Uniform(mat) => mat,
        };
        self.voxels = ChunkVoxels::Dense(Box::new([fill; CHUNK_VOLUME]));
        match &mut self.voxels {
            ChunkVoxels::Dense(buf) => buf,
            _ => unreachable!(),
        }
    }

    fn ensure_dense_nav(&mut self) -> &mut [u8; CHUNK_VOLUME] {
        let fill = match self.nav_flags {
            ChunkNav::Dense(ref mut buf) => return buf,
            ChunkNav::Empty => 0,
            ChunkNav::Uniform(flag) => flag,
        };
        self.nav_flags = ChunkNav::Dense(Box::new([fill; CHUNK_VOLUME]));
        match &mut self.nav_flags {
            ChunkNav::Dense(buf) => buf,
            _ => unreachable!(),
        }
    }

    #[inline]
    pub fn set_local(&mut self, x: usize, y: usize, z: usize, mat: VoxelMaterial) {
        let i = Self::idx(x, y, z);
        let old = self.get_local(x, y, z);
        if mat == old {
            return;
        }
        if let Some(colors) = &mut self.landmark_colors { colors[i] = None; }
        self.ensure_dense_voxels()[i] = mat;
        if old.is_solid() != mat.is_solid() {
            let flags = self.nav_local(x, y, z);
            if mat.is_solid() {
                self.solid_count += 1;
                self.set_nav_local(i, flags | NAV_TERRAIN_SOLID);
            } else {
                self.solid_count -= 1;
                self.set_nav_local(i, flags & !NAV_TERRAIN_SOLID);
            }
        }
    }

    //全实心分块不含站位，被包在山体内时也不用提交几何。
    pub fn fully_solid(&self) -> bool {
        usize::from(self.solid_count) == CHUNK_VOLUME
    }

    //水面、梯子和后加的结构也可能提供站位。
    pub(crate) fn untouched_air(&self) -> bool {
        matches!(self.voxels, ChunkVoxels::Empty) && matches!(self.nav_flags, ChunkNav::Empty)
    }

    #[inline]
    pub fn nav_local(&self, x: usize, y: usize, z: usize) -> u8 {
        match &self.nav_flags {
            ChunkNav::Empty => 0,
            ChunkNav::Uniform(flag) => *flag,
            ChunkNav::Dense(buf) => buf[Self::idx(x, y, z)],
        }
    }

    //同格的地形、建筑和实体只计一次，最后一个障碍移除后释放该格。
    #[inline]
    fn set_nav_local(&mut self, lidx: usize, val: u8) {
        let old = std::mem::replace(&mut self.ensure_dense_nav()[lidx], val);
        let occupied = val & SIGHT_CANDIDATES != 0;
        if (old & SIGHT_CANDIDATES != 0) != occupied {
            let n = &mut self.sight_cells[lidx / (CHUNK_SIZE * CHUNK_SIZE)];
            if occupied { *n += 1; } else { *n -= 1; }
        }
    }

    //读档清除动态占地时同步重建各层的遮挡计数。
    fn mask_nav_flags(&mut self, keep_mask: u8) {
        match &mut self.nav_flags {
            ChunkNav::Empty => {}
            ChunkNav::Uniform(flag) => {
                *flag &= keep_mask;
                self.sight_cells.fill(if *flag & SIGHT_CANDIDATES != 0 { (CHUNK_SIZE * CHUNK_SIZE) as u16 } else { 0 });
                if *flag == 0 {
                    self.nav_flags = ChunkNav::Empty;
                }
            }
            ChunkNav::Dense(buf) => {
                for (layer, n) in buf.chunks_exact_mut(CHUNK_SIZE * CHUNK_SIZE).zip(&mut self.sight_cells) {
                    *n = 0;
                    for f in layer {
                        *f &= keep_mask;
                        *n += u16::from(*f & SIGHT_CANDIDATES != 0);
                    }
                }
            }
        }
    }
}

// 射线与体素世界的精确碰撞结果
#[derive(Debug, Clone, Copy)]
pub struct VoxelRayHit {
    pub cell: IVec3,
    pub normal: IVec3,
    pub distance: f32,
}

//实体可以重叠。墓室和石墙同时遮挡视线，普通家具及采集物只占据通行格。
#[derive(Default)]
struct Occupancy {
    movement: u8,
    opaque: u8,
    harvest: u8,
}

//岩层高度同时决定矿床候选点和地表材质，存档与联机必须共用同一规则。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum RockLayers {
    Original,
    #[default]
    Subsoil,
}

//分块地形、实体占地和导航标记共用同一格坐标。
pub struct VoxelWorld {
    pub(crate) rock_layers: RockLayers,
    pub chunks_x: usize,
    pub chunks_y: usize,
    pub chunks_z: usize,
    pub water_level: i32,
    //由本次建图选出的海拱及风道，坐标相对于玩家选择的落地区。
    pub sea_gates: Vec<IVec2>,
    pub updrafts: Vec<IVec2>,
    //自然顶岩从这一层开始，露天地图取世界上界。
    pub ceiling_y: i32,
    chunks: Vec<VoxelChunk>,
    dirty_chunks: Vec<usize>,
    //同一列记录自然地形和包含已砌屋顶的最高实心格，保持每列四字节。
    surface_cache: Vec<[u16; 2]>,
    skyline_dirty: std::ops::Range<usize>,
    // 有顶盖的地下开挖空格，供地下视图增量读取
    interior_cells: HashSet<IVec3>,
    interior_revision: u64,
    // 扁平 3D 实体碰撞引用计数层与门体 O(1) 索引（格位 -> (家具ID, 城镇归属, 是否上锁)）
    pub(crate) scenery_footprints: Vec<(IVec2, IVec2)>,
    //地下场景在生成地图时解码，探索时直接使用选中的画刷。
    pub(crate) reveal_shapes: HashMap<usize, Arc<sh_assets::vanilla::geomancy::TerrainShape>>,
    //同种子生成相同的矿床编号，已发现的矿床按实际激活顺序重放。
    pub(crate) deposits: Vec<Option<ore::Deposit>>,
    pub(crate) known_ores: Vec<u32>,
    entity_occupancy: HashMap<usize, Occupancy>,
    pub door_cells: HashMap<IVec3, (u32, u8, bool)>,
    //屏障可重叠，只影响敌方寻路，不占用居民走格和建筑占地。
    pub(crate) hostile_barriers: HashMap<IVec3, u32>,
    pub(crate) pasture_barriers: HashSet<IVec3>,
    pub(crate) window_cells: HashMap<IVec3, sh_assets::vanilla::fixtures::WindowFrame>,
    pub nav_revision: u64,
    //楼层之间共享通道，按水平分块记录整列最后一次通行变化。
    nav_columns: Vec<u64>,
    nav_changes: Vec<usize>,
    road_cells: usize,
}

impl VoxelWorld {
    //预览和世界生成共用同一张地形蓝图。
    pub fn generate_from_blueprint(
        chunks_x: usize,
        chunks_y: usize,
        chunks_z: usize,
        bp: &VanillaWorldBlueprint,
        landing_offset: IVec2,
    ) -> Self {
        let size_x = chunks_x * CHUNK_SIZE;
        let size_y = (chunks_y * CHUNK_SIZE) as i32;
        let size_z = chunks_z * CHUNK_SIZE;
        let profile = bp.profile;
        let water_level = bp.isles.as_ref().map_or(profile.water_level(), |a| a.layout.sea - 1);
        let ceiling_y = if bp.is_cavern() { size_y - CHUNK_SIZE as i32 } else { size_y };

        //细化悬崖和缓坡高度。
        let mut detailed_heights = bp.build_detailed_heightmap(size_x, size_z, landing_offset);
        let (openings, sea_gates, updrafts) = if let Some(isles) = &bp.isles {
            let openings = isles.sculpt(&bp.micro_map, &mut detailed_heights, size_x, landing_offset, 1, profile);
            let gates = isles.gates(landing_offset, IVec2::new(size_x as i32, size_z as i32));
            let lifts = isles.updrafts(&detailed_heights, size_x);
            (openings, gates, lifts)
        } else { Default::default() };

        //深浅只决定湖底高度，同一高程的天然水面统一留半格余量。
        let cell_count = size_x * size_z;
        let mut solid_heights = vec![0i32; cell_count];
        let mut water_tops = vec![0i32; cell_count];
        solid_heights
            .par_chunks_mut(size_x)
            .zip(water_tops.par_chunks_mut(size_x))
            .enumerate()
            .for_each(|(z, (s_row, w_row))| {
                let wz = z as i32 + landing_offset.y;
                let row_off = z * size_x;
                let river = bp.cavern.map(|r| r.row(wz));
                for x in 0..size_x {
                    let wx = x as i32 + landing_offset.x;
                    let h = detailed_heights[row_off + x].clamp(2, ceiling_y - 4);
                    if bp.isles.is_some() {
                        s_row[x] = h;
                        if h <= water_level { w_row[x] = water_level; }
                        continue;
                    }
                    if let Some(channel) = &river {
                        let edge = x.min(size_x - x - 1).min(z.min(size_z - z - 1));
                        let bank = channel.bank(wx);
                        let floor = profile.plains_max();
                        //边界岩壁接到顶岩，向内退成台阶。最外层保留不可开挖的基岩。
                        if edge < 9 {
                            s_row[x] = if edge < 2 { ceiling_y - 1 }
                                else { h.max(floor + (9 - edge as i32) * 4).min(ceiling_y - 2) };
                        } else if bank <= 0 {
                            let deep = channel.deep(bank);
                            let depth = if deep { profile.water_depth[1] } else { 1 };
                            s_row[x] = floor - depth - 1;
                            w_row[x] = floor - 1;
                        } else {
                            s_row[x] = if bank < 9 { floor } else if h >= profile.peak() { ceiling_y - 1 } else { h };
                        }
                        continue;
                    }
                    let feat = bp.feature_at(wx, wz);
                    if feat == FeatureCell::Void { continue; }
                    if feat.is_water() {
                        let lake_top = bp.micro_elevation_at(wx, wz).clamp(4, size_y - 3);
                        // 若邻近丘陵岩突凸入水体边缘，保留凸崖实体，仅在平缓盆地内下挖湖底
                        if h <= lake_top {
                            let deep = matches!(feat, FeatureCell::WaterDeep);
                            let depth = if deep { profile.water_depth[1] } else { profile.water_depth[0] };
                            s_row[x] = (lake_top - depth - 1).clamp(2, size_y - 4);
                            w_row[x] = (lake_top - 1).clamp(2, size_y - 3);
                            continue;
                        }
                    }
                    s_row[x] = h;
                }
            });

        //用线性距离变换计算到台阶和岸边的距离，供地形边缘着色。
        let max_ring = profile
            .rings
            .dirt_edge_1
            .max(profile.rings.grass_edge_1.saturating_add(profile.rings.grass_edge_2))
            .max(profile.rings.grass_hills_edge_1.saturating_add(profile.rings.grass_hills_edge_2))
            .saturating_add(2);
        let edge_dists = compute_edge_distance_field(&solid_heights, &water_tops, size_x, size_z, max_ring);

        //按高程并行填充各区块的土层、岩层和草地。
        let plains_max = profile.plains_max();
        let foothills_max = profile.foothills_max();
        let foothill_step = profile.foothills.step_size.max(1);
        let grass_e1 = profile.rings.grass_edge_1;
        let grass_e2 = grass_e1.saturating_add(profile.rings.grass_edge_2);
        let hills_e1 = profile.rings.grass_hills_edge_1;
        let hills_e2 = hills_e1.saturating_add(profile.rings.grass_hills_edge_2);
        let dirt_e1 = profile.rings.dirt_edge_1;

        //高岩架上方从穹顶向下伸出柱头，侧面留出悬挑的拱肩。地表缓存仍取可站立的台阶。
        let crown_base = plains_max + (profile.peak() - plains_max) / 2;
        let tops: Vec<i32> = (0..chunks_x * chunks_z)
            .map(|i| {
                let x0 = (i % chunks_x) * CHUNK_SIZE;
                let z0 = (i / chunks_x) * CHUNK_SIZE;
                let mut hi = 0i32;
                for r in z0..z0 + CHUNK_SIZE {
                    let off = r * size_x + x0;
                    for c in 0..CHUNK_SIZE {
                        hi = hi.max(solid_heights[off + c]).max(water_tops[off + c]);
                    }
                }
                if bp.is_cavern() && hi >= crown_base { ceiling_y - 1 } else { hi }
            })
            .collect();

        let total_chunks = chunks_x * chunks_y * chunks_z;
        let chunks: Vec<VoxelChunk> = (0..total_chunks)
            .into_par_iter()
            .map(|idx| {
                let cy = idx / (chunks_x * chunks_z);
                let rem = idx % (chunks_x * chunks_z);
                let cz = rem / chunks_x;
                let cx = rem % chunks_x;

                let mut chunk = VoxelChunk::new(IVec3::new(cx as i32, cy as i32, cz as i32));
                let base_x = cx * CHUNK_SIZE;
                let base_y = (cy * CHUNK_SIZE) as i32;
                if base_y >= ceiling_y {
                    chunk.seal_roof();
                    return chunk;
                }
                if base_y > tops[cx + cz * chunks_x] {
                    return chunk;
                }
                let base_z = cz * CHUNK_SIZE;

                for lz in 0..CHUNK_SIZE {
                    let wz = base_z + lz;
                    let world_z = wz as i32 + landing_offset.y;
                    for lx in 0..CHUNK_SIZE {
                        let wx = base_x + lx;
                        let world_x = wx as i32 + landing_offset.x;
                        let col = wx + wz * size_x;
                        let solid_h = solid_heights[col];
                        if solid_h == 0 { continue; }
                        let sealed = bp.is_cavern() && wx.min(size_x - 1 - wx).min(wz.min(size_z - 1 - wz)) < 2;
                        let crown = if bp.is_cavern() && solid_h >= crown_base {
                            ceiling_y - (3 + (solid_h - crown_base) * 2 / 3).min(16)
                        } else { ceiling_y };
                        let bottom = if bp.is_cavern() { 0 } else {
                            (solid_h + 1 - i32::from(bp.thickness_at(world_x, world_z))).max(0)
                        };
                        let water_top = water_tops[col];
                        let arch = if bp.isles.is_some() { openings[col] } else { 0 };
                        let edge_dist = edge_dists[col];
                        //海边陡坡露出岩壁，平缓的低地保留草甸，只有潮线附近露出沙滩。
                        let sea_cliff = bp.isles.is_some() && solid_h > water_level + 3 && edge_dist == 1
                            && wx > 0 && wx + 1 < size_x && wz > 0 && wz + 1 < size_z
                            && [col - 1, col + 1, col - size_x, col + size_x].into_iter()
                                .any(|i| solid_h.abs_diff(solid_heights[i]) >= 3);
                        let is_mountain = solid_h > foothills_max || sea_cliff;
                        let is_foothill = solid_h > plains_max && !is_mountain;
                        //崖边细化会降低实际地表，按最终柱高保留草地下的土层。
                        let mut under_rock = bp.underground_rock_at(world_x, world_z);
                        if bp.isles.is_some() {
                            under_rock = solid_h - 3;
                        } else if bp.rock_layers == RockLayers::Subsoil && !is_mountain && !bp.is_cavern() && water_top == 0 {
                            under_rock = under_rock.min(solid_h - profile.mountains.step_size);
                        }

                        for ly in (bottom - base_y).max(0) as usize..CHUNK_SIZE {
                            let wy = base_y + ly as i32;
                            let mat = if arch > wy && wy > water_level - 4 {
                                if wy > water_level { continue; }
                                if wy == water_level { VoxelMaterial::WaterShallow } else { VoxelMaterial::WaterDeep }
                            } else if wy == 0 || sealed || wy >= crown {
                                VoxelMaterial::Bedrock
                            } else if wy < solid_h {
                                if is_mountain || wy < under_rock {
                                    //先填连续岩层，矿脉在所有区块完成后统一铺设。
                                    rock_material(profile.rock_layer_index(wy))
                                } else if ((wy / 2) & 1) == 0 {
                                    //每两格交替使用深浅土层。
                                    VoxelMaterial::SoilLight
                                } else {
                                    VoxelMaterial::SoilDark
                                }
                            } else if wy == solid_h {
                                if water_top > solid_h {
                                    if edge_dist <= dirt_e1 {
                                        VoxelMaterial::DirtEdge
                                    } else {
                                        VoxelMaterial::Dirt
                                    }
                                } else if is_mountain {
                                    rock_material(profile.rock_layer_index(wy))
                                } else if is_foothill {
                                    //规则：仅完整丘陵台阶顶面铺草，悬崖细化出的中间岩架保持裸露土层条带
                                    if (solid_h - plains_max) % foothill_step == 0 {
                                        if edge_dist <= hills_e1 {
                                            VoxelMaterial::GrassHillsEdge1
                                        } else if edge_dist <= hills_e2 {
                                            VoxelMaterial::GrassHillsEdge2
                                        } else {
                                            VoxelMaterial::GrassHills
                                        }
                                    } else if ((wy / 2) & 1) == 0 {
                                        VoxelMaterial::SoilLight
                                    } else {
                                        VoxelMaterial::SoilDark
                                    }
                                } else if solid_h < if bp.isles.is_some() { water_level + 4 } else { plains_max } {
                                    //平原下沉的泥土和沙地盆地。
                                    if edge_dist <= dirt_e1 {
                                        VoxelMaterial::DirtEdge
                                    } else {
                                        VoxelMaterial::Dirt
                                    }
                                } else if edge_dist <= grass_e1 {
                                    VoxelMaterial::GrassEdge1
                                } else if edge_dist <= grass_e2 {
                                    VoxelMaterial::GrassEdge2
                                } else {
                                    VoxelMaterial::Grass
                                }
                            } else if wy <= water_top {
                                if wy == water_top {
                                    VoxelMaterial::WaterShallow
                                } else {
                                    VoxelMaterial::WaterDeep
                                }
                            } else {
                                continue;
                            };
                            chunk.set_local(lx, ly, lz, mat);
                        }
                    }
                }
                chunk.compact();
                chunk
            })
            .collect();

        Self {
            rock_layers: bp.rock_layers,
            chunks_x,
            chunks_y,
            chunks_z,
            water_level,
            sea_gates,
            updrafts,
            ceiling_y,
            chunks,
            dirty_chunks: (0..total_chunks).collect(),
            surface_cache: solid_heights.into_iter().map(|h| [h as u16; 2]).collect(),
            skyline_dirty: 0..cell_count,
            interior_cells: HashSet::new(),
            interior_revision: 0,
            scenery_footprints: Vec::new(),
            reveal_shapes: HashMap::new(),
            deposits: Vec::new(),
            known_ores: Vec::new(),
            entity_occupancy: HashMap::new(),
            door_cells: HashMap::new(),
            hostile_barriers: HashMap::new(),
            pasture_barriers: HashSet::new(),
            window_cells: HashMap::new(),
            nav_revision: 1,
            nav_columns: vec![1; chunks_x * chunks_z],
            nav_changes: Vec::new(),
            road_cells: 0,
        }
    }

    // 生成供 500 人压力测试使用的超大规模超平坦草原世界（全场可通行可建造，带柔和棋盘格草坪边界）
    pub fn generate_superflat(chunks_x: usize, chunks_y: usize, chunks_z: usize) -> Self {
        let size_x = chunks_x * CHUNK_SIZE;
        let size_y = (chunks_y * CHUNK_SIZE) as i32;
        let size_z = chunks_z * CHUNK_SIZE;
        let surface_h = 6i32.min(size_y - 4);
        let water_level = 1i32;
        let heights = vec![[surface_h as u16; 2]; size_x * size_z];
        let cx = (size_x / 2) as i32;
        let cz = (size_z / 2) as i32;

        let total_chunks = chunks_x * chunks_y * chunks_z;
        let chunks: Vec<VoxelChunk> = (0..total_chunks)
            .into_par_iter()
            .map(|cidx| {
                let cy = cidx / (chunks_x * chunks_z);
                let rem = cidx % (chunks_x * chunks_z);
                let cz_c = rem / chunks_x;
                let cx_c = rem % chunks_x;
                let mut chunk = VoxelChunk::new(IVec3::new(cx_c as i32, cy as i32, cz_c as i32));
                let wy_base = (cy * CHUNK_SIZE) as i32;
                if wy_base > surface_h {
                    return chunk;
                }
                for lz in 0..CHUNK_SIZE {
                    let wz = cz_c * CHUNK_SIZE + lz;
                    for lx in 0..CHUNK_SIZE {
                        let wx = cx_c * CHUNK_SIZE + lx;
                        let dx = (wx as i32 - cx).abs();
                        let dz = (wz as i32 - cz).abs();
                        let on_avenue = (dx <= 2 && dz <= 105) || (dz <= 2 && dx <= 105);
                        let grass_mat = if on_avenue {
                            VoxelMaterial::DirtEdge
                        } else if ((wx / 16) + (wz / 16)) % 2 == 0 {
                            VoxelMaterial::Grass
                        } else {
                            VoxelMaterial::GrassEdge2
                        };
                        for ly in 0..CHUNK_SIZE {
                            let wy = wy_base + ly as i32;
                            let mat = if wy == 0 {
                                VoxelMaterial::Bedrock
                            } else if wy < surface_h {
                                if ((wx + wy as usize + wz) & 1) == 0 && wy >= surface_h - 2 {
                                    VoxelMaterial::SoilLight
                                } else {
                                    VoxelMaterial::SoilDark
                                }
                            } else if wy == surface_h {
                                grass_mat
                            } else {
                                continue;
                            };
                            chunk.set_local(lx, ly, lz, mat);
                        }
                    }
                }
                chunk.compact();
                chunk
            })
            .collect();

        Self {
            chunks_x,
            chunks_y,
            chunks_z,
            water_level,
            sea_gates: Vec::new(),
            updrafts: Vec::new(),
            ceiling_y: (chunks_y * CHUNK_SIZE) as i32,
            chunks,
            dirty_chunks: (0..total_chunks).collect(),
            rock_layers: RockLayers::default(),
            surface_cache: heights,
            skyline_dirty: 0..size_x * size_z,
            interior_cells: HashSet::new(),
            interior_revision: 0,
            scenery_footprints: Vec::new(),
            reveal_shapes: HashMap::new(),
            deposits: Vec::new(),
            known_ores: Vec::new(),
            entity_occupancy: HashMap::new(),
            door_cells: HashMap::new(),
            hostile_barriers: HashMap::new(),
            pasture_barriers: HashSet::new(),
            window_cells: HashMap::new(),
            nav_revision: 1,
            nav_columns: vec![1; chunks_x * chunks_z],
            nav_changes: Vec::new(),
            road_cells: 0,
        }
    }

    #[inline]
    pub fn size_x(&self) -> i32 {
        (self.chunks_x * CHUNK_SIZE) as i32
    }

    #[inline]
    pub fn size_y(&self) -> i32 {
        (self.chunks_y * CHUNK_SIZE) as i32
    }

    #[inline]
    pub fn size_z(&self) -> i32 {
        (self.chunks_z * CHUNK_SIZE) as i32
    }

    #[inline]
    pub fn in_bounds(&self, x: i32, y: i32, z: i32) -> bool {
        x >= 0 && y >= 0 && z >= 0 && x < self.size_x() && y < self.size_y() && z < self.size_z()
    }

    #[inline]
    fn chunk_index(&self, cx: usize, cy: usize, cz: usize) -> usize {
        cx + cz * self.chunks_x + cy * self.chunks_x * self.chunks_z
    }

    pub fn buried_chunk(&self, chunk: &VoxelChunk) -> bool {
        if !chunk.fully_solid() { return false; }
        [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z].into_iter().all(|d| {
            let p = chunk.coord + d;
            p.y < 0 || (p.min_element() >= 0 && p.x < self.chunks_x as i32 && p.z < self.chunks_z as i32 && p.y < self.chunks_y as i32
                && self.chunks[self.chunk_index(p.x as usize,p.y as usize,p.z as usize)].fully_solid())
        })
    }

    //返回分块视图供绘制与导航复用。
    pub fn chunks(&self) -> &[VoxelChunk] {
        &self.chunks
    }

    //只交给渲染器实际变化的分块，跨层开挖时无需扫描两者之间的整片地图。
    pub fn dirty_chunks(&self) -> &[usize] {
        &self.dirty_chunks
    }

    //清除本次已上传的分块标记。
    pub fn finish_chunk_sync(&mut self) {
        for idx in self.dirty_chunks.drain(..) {
            self.chunks[idx].dirty = false;
        }
    }

    //同一帧内多次编辑或相邻格共用接缝时只入队一次。
    fn mark_chunk_dirty(&mut self, idx: usize) {
        if !self.chunks[idx].dirty {
            self.chunks[idx].dirty = true;
            self.dirty_chunks.push(idx);
        }
    }

    //地形剖面改变时请求一个分块重建显示网格。
    pub fn invalidate_chunk_mesh(&mut self, coord: IVec3) {
        if coord.min_element() >= 0 && (coord.x as usize) < self.chunks_x
            && (coord.y as usize) < self.chunks_y && (coord.z as usize) < self.chunks_z
        {
            let index = self.chunk_index(coord.x as usize, coord.y as usize, coord.z as usize);
            self.mark_chunk_dirty(index);
        }
    }

    //换季或重新载入世界时重建全部地形网格。
    pub fn mark_all_dirty(&mut self) {
        self.skyline_dirty = 0..self.surface_cache.len();
        self.dirty_chunks.clear();
        self.dirty_chunks.extend(0..self.chunks.len());
        for chunk in &mut self.chunks {
            chunk.dirty = true;
        }
    }

    #[inline]
    pub fn get(&self, x: i32, y: i32, z: i32) -> VoxelMaterial {
        if !self.in_bounds(x, y, z) {
            return VoxelMaterial::Air;
        }
        let cx = (x as usize) / CHUNK_SIZE;
        let cy = (y as usize) / CHUNK_SIZE;
        let cz = (z as usize) / CHUNK_SIZE;
        let lx = (x as usize) % CHUNK_SIZE;
        let ly = (y as usize) % CHUNK_SIZE;
        let lz = (z as usize) % CHUNK_SIZE;
        self.chunks[self.chunk_index(cx, cy, cz)].get_local(lx, ly, lz)
    }

    //查询开挖出的地下空间及其变更序号，供地下视图读取。
    pub fn interior(&self) -> (&HashSet<IVec3>, u64) {
        (&self.interior_cells, self.interior_revision)
    }

    //修改体素并同步维护地表、地下空间与相邻分块。
    pub fn set_voxel(&mut self, pos: IVec3, mat: VoxelMaterial) -> bool {
        if !self.in_bounds(pos.x, pos.y, pos.z) || pos.y == 0 || pos.y >= self.ceiling_y {
            return false;
        }
        let previous = self.get(pos.x, pos.y, pos.z);
        if previous == mat {
            return false;
        }

        let cx = (pos.x as usize) / CHUNK_SIZE;
        let cy = (pos.y as usize) / CHUNK_SIZE;
        let cz = (pos.z as usize) / CHUNK_SIZE;
        let lx = (pos.x as usize) % CHUNK_SIZE;
        let ly = (pos.y as usize) % CHUNK_SIZE;
        let lz = (pos.z as usize) % CHUNK_SIZE;

        let idx = self.chunk_index(cx, cy, cz);
        self.chunks[idx].set_local(lx, ly, lz, mat);

        self.mark_chunk_dirty(idx);
        //草皮换泥土等同类非水换材只影响本块的表面颜色；深浅水切换会改变可站立/游泳属性，必须刷新导航
        if previous.is_solid() == mat.is_solid() && !previous.is_water() && !mat.is_water() {
            return true;
        }
        let column = pos.x as usize + pos.z as usize * self.size_x() as usize;
        let old_surface = i32::from(self.surface_cache[column][0]);
        let new_surface = if mat.is_solid() {
            old_surface.max(pos.y)
        } else if previous.is_solid() && old_surface == pos.y {
            (0..pos.y).rev().find(|&y| self.get(pos.x, y, pos.z).is_solid()).unwrap_or(0)
        } else { old_surface };
        self.surface_cache[column][0] = new_surface as u16;
        let mut changed = false;
        if new_surface > old_surface {
            for y in old_surface + 1..new_surface {
                if self.get(pos.x, y, pos.z).is_air() {
                    changed |= self.interior_cells.insert(IVec3::new(pos.x, y, pos.z));
                }
            }
        } else if new_surface < old_surface {
            for y in new_surface + 1..=old_surface {
                changed |= self.interior_cells.remove(&IVec3::new(pos.x, y, pos.z));
            }
        }
        if mat.is_air() && pos.y < new_surface {
            changed |= self.interior_cells.insert(pos);
        } else {
            changed |= self.interior_cells.remove(&pos);
        }
        if changed { self.interior_revision += 1; }
        //水面升降会改变通行，但只有固体增减会改变整列遮蔽。
        if previous.is_solid() != mat.is_solid() { self.refresh_shelter_column(pos.x, pos.z); }
        self.mark_nav_dirty_around(pos);

        let (cx_n, cy_n, cz_n) = (self.chunks_x, self.chunks_y, self.chunks_z);
        if lx == 0 && cx > 0 { self.mark_chunk_dirty(idx - 1); }
        if lx == CHUNK_SIZE - 1 && cx + 1 < cx_n { self.mark_chunk_dirty(idx + 1); }
        if ly == 0 && cy > 0 { self.mark_chunk_dirty(idx - cx_n * cz_n); }
        if ly == CHUNK_SIZE - 1 && cy + 1 < cy_n { self.mark_chunk_dirty(idx + cx_n * cz_n); }
        if lz == 0 && cz > 0 { self.mark_chunk_dirty(idx - cx_n); }
        if lz == CHUNK_SIZE - 1 && cz + 1 < cz_n { self.mark_chunk_dirty(idx + cx_n); }
        true
    }

    // O(1) 查询某列最高实心表面 Y 坐标
    #[inline]
    pub fn surface_y(&self, x: i32, z: i32) -> Option<i32> {
        if x < 0 || z < 0 || x >= self.size_x() || z >= self.size_z() {
            return None;
        }
        let sx = self.size_x() as usize;
        let top = i32::from(self.surface_cache[x as usize + z as usize * sx][0]);
        (top > 0 || self.get(x, 0, z).is_solid()).then_some(top)
    }

    //积雪只在第一次出现或顶面有变化时交接对应列，晴天不需要上传。
    pub fn take_skyline(&mut self) -> (usize, &[[u16; 2]]) {
        let range = std::mem::take(&mut self.skyline_dirty);
        (range.start, &self.surface_cache[range])
    }

    #[inline]
    fn occupancy_idx(&self, x: i32, y: i32, z: i32) -> usize {
        let sx = self.size_x() as usize;
        let sz = self.size_z() as usize;
        x as usize + z as usize * sx + y as usize * sx * sz
    }

    //实体占地的上界不包含在内。
    pub fn add_collision_box(&mut self, min: IVec3, max_exclusive: IVec3) {
        self.update_collision(min, max_exclusive, true, false);
    }

    //释放已移除的实体占地，保留同格其他物体。
    pub fn remove_collision_box(&mut self, min: IVec3, max_exclusive: IVec3) {
        self.update_collision(min, max_exclusive, false, false);
    }

    //仅在格子从空闲变为占用或反向变化时通知寻路系统。
    pub(crate) fn update_collision(&mut self, min: IVec3, end: IVec3, present: bool, opaque: bool) {
        let lo = min.max(IVec3::ZERO);
        let hi = end.min(IVec3::new(self.size_x(), self.size_y(), self.size_z()));
        for y in lo.y..hi.y {
            for z in lo.z..hi.z {
                for x in lo.x..hi.x {
                    let idx = self.occupancy_idx(x, y, z);
                    if present {
                        let count = self.entity_occupancy.entry(idx).or_default();
                        count.movement = count.movement.saturating_add(1);
                        if opaque { count.opaque = count.opaque.saturating_add(1); }
                        if count.movement != 1 { continue; }
                    } else {
                        let Some(count) = self.entity_occupancy.get_mut(&idx) else { continue };
                        if opaque {
                            if count.opaque == 0 { continue; }
                            count.opaque -= 1;
                        } else if count.movement == count.opaque { continue; }
                        count.movement -= 1;
                        if count.movement != 0 { continue; }
                        if count.harvest == 0 { self.entity_occupancy.remove(&idx); }
                    }
                    self.set_nav_flag(IVec3::new(x, y, z), NAV_ENTITY_BLOCKED, present);
                }
            }
        }
    }

    //低矮草本只占用放置空间，和树干、岩石共用逐格记录，不改变寻路阻挡。
    pub(crate) fn update_harvest_space(&mut self, min: IVec3, max: IVec3, present: bool) {
        let lo = min.max(IVec3::ZERO);
        let hi = max.min(IVec3::new(self.size_x(), self.size_y(), self.size_z()));
        for y in lo.y..hi.y {
            for z in lo.z..hi.z {
                for x in lo.x..hi.x {
                    let idx = self.occupancy_idx(x, y, z);
                    if present {
                        let count = self.entity_occupancy.entry(idx).or_default();
                        count.harvest += 1;
                    } else {
                        let count = self.entity_occupancy.get_mut(&idx).expect_text("sim.voxel_world.collections_should_registered");
                        count.harvest -= 1;
                        if count.harvest == 0 && count.movement == 0 { self.entity_occupancy.remove(&idx); }
                    }
                }
            }
        }
    }

    //同一列的矿洞、地表和楼板分别查询。
    pub(crate) fn harvest_at(&self, p: IVec3) -> bool {
        self.in_bounds(p.x, p.y, p.z) && self.entity_occupancy.get(&self.occupancy_idx(p.x, p.y, p.z))
            .is_some_and(|count| count.harvest > 0)
    }

    //路径选择和移动前的检查共用相同的敌方阻挡条件。
    pub(crate) fn hostile_blocked(&self, p: IVec3) -> bool {
        self.is_portal(p.x, p.y, p.z) || (!self.hostile_barriers.is_empty() && self.hostile_barriers.contains_key(&p))
    }

    //读档或网络同步时清空占地，保留地形实心位。
    pub fn reset_structure_and_entity_nav_flags(&mut self) {
        self.entity_occupancy.clear();
        self.hostile_barriers.clear();
        self.road_cells = 0;
        self.nav_changes.clear();
        self.nav_changes.extend(0..self.chunks.len());
        self.interior_cells.clear();
        self.interior_revision = self.interior_revision.wrapping_add(1);
        for chunk in &mut self.chunks {
            chunk.mask_nav_flags(NAV_TERRAIN_SOLID | NAV_SHELTERED);
            chunk.nav_dirty = true;
        }
        self.nav_revision = self.nav_revision.wrapping_add(1);
        self.nav_columns.fill(self.nav_revision);
    }

    //只检查工区接触的地块，远处开矿或修路不需要重算本楼的撤离通道。
    pub(crate) fn nav_area_revision(&self, lo: IVec2, hi: IVec2) -> u64 {
        let end = IVec2::new(self.size_x() - 1, self.size_z() - 1);
        let a = lo.clamp(IVec2::ZERO, end) / CHUNK_SIZE as i32;
        let b = hi.clamp(IVec2::ZERO, end) / CHUNK_SIZE as i32;
        let mut latest = 0;
        for z in a.y..=b.y {
            let row = z as usize * self.chunks_x;
            for x in a.x..=b.x {
                latest = latest.max(self.nav_columns[row + x as usize]);
            }
        }
        latest
    }

    //读取导航标记，越界按实心地形处理。
    #[inline]
    pub fn nav_flags(&self, x: i32, y: i32, z: i32) -> u8 {
        if !self.in_bounds(x, y, z) {
            return NAV_TERRAIN_SOLID;
        }
        let cx = (x as usize) / CHUNK_SIZE;
        let cy = (y as usize) / CHUNK_SIZE;
        let cz = (z as usize) / CHUNK_SIZE;
        let lx = (x as usize) % CHUNK_SIZE;
        let ly = (y as usize) % CHUNK_SIZE;
        let lz = (z as usize) % CHUNK_SIZE;
        self.chunks[self.chunk_index(cx, cy, cz)].nav_local(lx, ly, lz)
    }

    #[inline]
    fn set_nav_flag(&mut self, cell: IVec3, bit: u8, enable: bool) {
        if !self.in_bounds(cell.x, cell.y, cell.z) {
            return;
        }
        let cx = (cell.x as usize) / CHUNK_SIZE;
        let cy = (cell.y as usize) / CHUNK_SIZE;
        let cz = (cell.z as usize) / CHUNK_SIZE;
        let lx = (cell.x as usize) % CHUNK_SIZE;
        let ly = (cell.y as usize) % CHUNK_SIZE;
        let lz = (cell.z as usize) % CHUNK_SIZE;
        let cidx = self.chunk_index(cx, cy, cz);
        let lidx = VoxelChunk::idx(lx, ly, lz);
        let prev = self.chunks[cidx].nav_local(lx, ly, lz);
        let next = if enable { prev | bit } else { prev & !bit };
        if next != prev {
            if (prev ^ next) & NAV_ROAD != 0 {
                if next & NAV_ROAD != 0 { self.road_cells += 1; } else { self.road_cells -= 1; }
            }
            self.chunks[cidx].set_nav_local(lidx, next);
            if bit != NAV_SHELTERED {
                self.mark_nav_dirty_around(cell);
            }
        }
    }

    //同一模拟步连续建造的格子只登记一次分块，跨块边界由拓扑索引另外更新。
    fn mark_nav_dirty_around(&mut self, cell: IVec3) {
        let x = cell.x as usize / CHUNK_SIZE;
        let z = cell.z as usize / CHUNK_SIZE;
        //一格变动会影响本列下方两格的净空和上方一格的支撑。
        let first = (cell.y - 2).max(0) as usize / CHUNK_SIZE;
        let last = ((cell.y + 1) as usize / CHUNK_SIZE).min(self.chunks_y - 1);
        for y in first..=last {
            let i = self.chunk_index(x, y, z);
            if !self.chunks[i].nav_dirty {
                self.chunks[i].nav_dirty = true;
                self.nav_changes.push(i);
            }
        }
        self.nav_revision = self.nav_revision.wrapping_add(1);
        self.nav_columns[z * self.chunks_x + x] = self.nav_revision;
    }

    //从可用空间顶部向下刷新，跳过封顶基岩，以免施工把整列洞穴误标成房间。
    fn refresh_shelter_column(&mut self, x: i32, z: i32) {
        if x < 0 || z < 0 || x >= self.size_x() || z >= self.size_z() {
            return;
        }
        let cx = (x as usize) / CHUNK_SIZE;
        let cz = (z as usize) / CHUNK_SIZE;
        let lx = (x as usize) % CHUNK_SIZE;
        let lz = (z as usize) % CHUNK_SIZE;
        let mut top = None;
        for cy in (0..self.ceiling_y as usize / CHUNK_SIZE).rev() {
            let cidx = self.chunk_index(cx, cy, cz);
            match &self.chunks[cidx].nav_flags {
                ChunkNav::Empty => {
                    if top.is_none() {
                        continue;
                    }
                }
                ChunkNav::Uniform(v) => {
                    let is_solid = (*v & (NAV_TERRAIN_SOLID | NAV_BUILT_SOLID)) != 0;
                    if is_solid {
                        top.get_or_insert(((cy + 1) * CHUNK_SIZE - 1) as u16);
                        if (*v & NAV_SHELTERED) == 0 {
                            continue;
                        }
                    } else if ((*v & NAV_SHELTERED) != 0) == top.is_some() {
                        continue;
                    }
                }
                ChunkNav::Dense(_) => {}
            }
            for ly in (0..CHUNK_SIZE).rev() {
                let f = self.chunks[cidx].nav_local(lx, ly, lz);
                let is_solid = (f & (NAV_TERRAIN_SOLID | NAV_BUILT_SOLID)) != 0;
                let desired = if is_solid {
                    top.get_or_insert((cy * CHUNK_SIZE + ly) as u16);
                    false
                } else {
                    top.is_some()
                };
                let next = if desired { f | NAV_SHELTERED } else { f & !NAV_SHELTERED };
                if next != f {
                    let lidx = VoxelChunk::idx(lx, ly, lz);
                    self.chunks[cidx].set_nav_local(lidx, next);
                }
            }
        }
        let column = x as usize + z as usize * self.size_x() as usize;
        let roof = top.unwrap_or(0);
        if self.surface_cache[column][1] != roof {
            self.surface_cache[column][1] = roof;
            self.skyline_dirty = if self.skyline_dirty.is_empty() { column..column + 1 }
                else { self.skyline_dirty.start.min(column)..self.skyline_dirty.end.max(column + 1) };
        }
    }

    //首次构图覆盖全部分块，之后只交接实际发生变更的分块编号。
    pub(crate) fn take_nav_changes(&mut self, first: bool) -> Vec<usize> {
        let mut indices = std::mem::take(&mut self.nav_changes);
        if first {
            indices.clear();
            indices.extend(0..self.chunks.len());
        }
        indices
    }

    //并行构图全部结束后才允许读取新表。施工到刷新之间，脏分块逐格取真实通行状态。
    pub(crate) fn install_stands(&mut self, index: usize, components: &Arc<[u16]>) {
        let chunk = &mut self.chunks[index];
        chunk.stands = (!components.is_empty()).then(|| Arc::clone(components));
        chunk.nav_dirty = false;
    }

    // 登记/移除已建成的建筑方块、道路、门窗洞口、木质脚手架与攀爬木梯
    pub fn add_built_solid(&mut self, cell: IVec3) {
        self.set_nav_flag(cell, NAV_BUILT_SOLID, true);
        self.refresh_shelter_column(cell.x, cell.z);
    }

    pub fn remove_built_solid(&mut self, cell: IVec3) {
        self.set_nav_flag(cell, NAV_BUILT_SOLID | NAV_ROAD, false);
        self.refresh_shelter_column(cell.x, cell.z);
    }

    pub fn set_road_cell(&mut self, cell: IVec3, enable: bool) {
        self.set_nav_flag(cell, NAV_ROAD, enable);
    }

    pub fn set_portal_cell(&mut self, cell: IVec3, enable: bool) {
        self.set_nav_flag(cell, NAV_PORTAL, enable);
    }

    //每个门洞格分别记录所属门和锁定状态，开锁或拆门只释放自己的阻挡。
    pub(crate) fn door_cell(&mut self, p: IVec3, id: u32, owner: u8, locked: bool, present: bool) {
        if !self.in_bounds(p.x, p.y, p.z) { return; }
        let previous = self.door_cells.get(&p).copied();
        if !present && previous.is_none_or(|(other, _, _)| other != id) { return; }
        if present {
            self.door_cells.insert(p, (id, owner, locked));
        } else {
            self.door_cells.remove(&p);
        }
        self.set_portal_cell(p, present);
        let blocked = present && locked;
        if previous.is_some_and(|(_, _, old)| old) != blocked {
            if blocked { self.add_collision_box(p, p + IVec3::ONE); }
            else { self.remove_collision_box(p, p + IVec3::ONE); }
        }
    }

    //搬迁物品时，目标格可与自己的旧碰撞区重合，地形和别的物件仍要避开。
    pub(crate) fn blocked_for_move(&self, p: IVec3, own: usize) -> bool {
        if !self.in_bounds(p.x, p.y, p.z) { return true; }
        if self.nav_flags(p.x, p.y, p.z) & (NAV_TERRAIN_SOLID | NAV_BUILT_SOLID) != 0 { return true; }
        let idx = self.occupancy_idx(p.x, p.y, p.z);
        self.entity_occupancy.get(&idx).is_some_and(|count| count.movement as usize > own)
    }

    pub fn add_built_scaffold(&mut self, cell: IVec3) {
        self.set_nav_flag(cell, NAV_SCAFFOLD, true);
    }

    pub fn remove_built_scaffold(&mut self, cell: IVec3) {
        self.set_nav_flag(cell, NAV_SCAFFOLD, false);
    }

    pub fn add_built_ladder(&mut self, cell: IVec3) {
        self.set_nav_flag(cell, NAV_LADDER, true);
    }

    pub fn remove_built_ladder(&mut self, cell: IVec3) {
        self.set_nav_flag(cell, NAV_LADDER, false);
    }

    #[inline]
    pub fn is_ladder(&self, x: i32, y: i32, z: i32) -> bool {
        (self.nav_flags(x, y, z) & NAV_LADDER) != 0
    }

    //没有铺路时，寻路可直接采用普通地面的最低步价。
    pub(crate) fn has_roads(&self) -> bool {
        self.road_cells != 0
    }

    //道路标记在居民脚下的通行格。
    #[inline]
    pub fn is_road(&self, x: i32, y: i32, z: i32) -> bool {
        self.has_roads() && (self.nav_flags(x, y, z) & NAV_ROAD) != 0
    }

    #[inline]
    pub fn is_portal(&self, x: i32, y: i32, z: i32) -> bool {
        (self.nav_flags(x, y, z) & NAV_PORTAL) != 0
    }

    #[inline]
    pub fn is_sheltered(&self, x: i32, y: i32, z: i32) -> bool {
        (self.nav_flags(x, y, z) & NAV_SHELTERED) != 0
    }

    #[inline]
    pub fn is_solid_support(&self, x: i32, y: i32, z: i32) -> bool {
        if !self.in_bounds(x, y, z) {
            return false;
        }
        (self.nav_flags(x, y, z) & (NAV_TERRAIN_SOLID | NAV_BUILT_SOLID | NAV_SCAFFOLD)) != 0
    }

    //支撑消失时只沿当前列下落。没有基岩或楼板的列会落出世界。
    pub(crate) fn landing_y(&self, p: IVec3) -> i32 {
        let mut y = p.y;
        while y > 0 && !self.is_solid_support(p.x, y - 1, p.z) && !self.is_blocked(p.x, y - 1, p.z) {
            y -= 1;
        }
        y
    }

    //窗框供墙面挂件使用，不改变地形承重、通行或战斗视线。
    pub fn window_at(&self, cell: IVec3) -> Option<sh_assets::vanilla::fixtures::WindowFrame> {
        self.window_cells.get(&cell).copied()
    }

    //挂件只能由同一墙面上的窗框承托，不能从侧面或顶部悬挂。
    pub fn supports_fixture(&self, p: IVec3, normal: IVec3, spec: &sh_assets::vanilla::items::FurnitureSpec) -> bool {
        self.fixture_support_at(p)
            || spec.placeable_on_windows && self.window_at(p).is_some_and(|w| w.axis == normal.abs())
    }

    //只对允许挂在窗框上的物件拾取窗洞。
    pub fn raycast_window(&self, origin: Vec3, dir: Vec3, limit: f32, visible: impl Fn(IVec3) -> bool) -> Option<VoxelRayHit> {
        if self.window_cells.is_empty() { return None; }
        Self::trace_cells(origin, dir, limit, |p| self.window_cells.contains_key(&p) && visible(p))
    }

    //施工梯和脚手架会撤走，不能充当家具的永久支撑面。
    pub fn fixture_support_at(&self, p: IVec3) -> bool {
        self.in_bounds(p.x, p.y, p.z) && self.nav_flags(p.x, p.y, p.z) & (NAV_TERRAIN_SOLID | NAV_BUILT_SOLID) != 0
    }

    // 判断指定格是否被地形实心块、已建成建筑方块或实体碰撞盒阻挡
    #[inline]
    pub fn is_blocked(&self, x: i32, y: i32, z: i32) -> bool {
        if !self.in_bounds(x, y, z) {
            return true;
        }
        (self.nav_flags(x, y, z) & (NAV_TERRAIN_SOLID | NAV_BUILT_SOLID | NAV_ENTITY_BLOCKED)) != 0
    }

    // 判断该列地表是否为干燥陆地（支持高海拔山地湖泊，不依赖全局单一水平面高度）
    #[inline]
    pub fn is_dry_ground(&self, x: i32, z: i32) -> bool {
        self.surface_y(x, z)
            .is_some_and(|y| y > 0 && !self.get(x, y + 1, z).is_water())
    }

    //判断指定格是否属于 1 格深可涉水区（浅水可通行但减速、寻路权重提高）
    #[inline]
    pub fn is_shallow_water_stand(&self, x: i32, y: i32, z: i32) -> bool {
        self.in_bounds(x, y, z)
            && self.get(x, y, z) == VoxelMaterial::WaterShallow
            && self.get(x, y - 1, z).is_solid()
    }

    //判断当前格是否位于可游泳的水面。
    #[inline]
    pub fn is_deep_water_swim(&self, x: i32, y: i32, z: i32) -> bool {
        self.in_bounds(x, y + 1, z)
            && self.get(x, y, z).is_water()
            && self.get(x, y + 1, z).is_air()
            && !self.get(x, y - 1, z).is_solid()
    }

    //检查十五格内的遮蔽。镂空屋顶允许借用四邻的顶盖，隔墙的屋檐不算。
    pub fn has_roof(&self, cell: IVec3) -> bool {
        let covered = |p: IVec3| {
            self.is_sheltered(p.x, p.y, p.z) && (1..=15).any(|dy| {
                self.in_bounds(p.x, p.y + dy, p.z)
                    && self.nav_flags(p.x, p.y + dy, p.z) & (NAV_TERRAIN_SOLID | NAV_BUILT_SOLID) != 0
            })
        };
        covered(cell) || [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z].into_iter().any(|dir| {
            let p = cell + dir;
            !self.is_blocked(p.x, p.y, p.z) && covered(p)
        })
    }

    //居民可涉浅水或在深水表层游泳，站板、梯子和门洞允许两格净空。
    #[inline]
    pub fn is_walkable(&self, x: i32, y: i32, z: i32) -> bool {
        if !self.in_bounds(x, y, z) { return false; }
        let chunk = &self.chunks[self.chunk_index(x as usize / CHUNK_SIZE, y as usize / CHUNK_SIZE, z as usize / CHUNK_SIZE)];
        if chunk.nav_dirty {
            return self.walkable_with_support(x, y, z, NAV_SCAFFOLD, NAV_LADDER);
        }
        chunk.stands.as_ref().is_some_and(|cells|
            cells[VoxelChunk::idx(x as usize % CHUNK_SIZE, y as usize % CHUNK_SIZE, z as usize % CHUNK_SIZE)] != 0)
    }

    //先查连通分块的站位结果，只有可走格才查询道路和水深。
    pub(crate) fn walk_costs(&self, p: IVec3) -> Option<(u8, u8)> {
        let IVec3 { x, y, z } = p;
        if !self.is_walkable(x, y, z) { return None; }
        let (straight, diagonal) = if self.is_road(x, y, z) { (8, 11) } else { (10, 14) };
        let foot = self.get(x, y, z);
        if foot.is_water() {
            let solid = self.get(x, y - 1, z).is_solid();
            if !solid && self.get(x, y + 1, z).is_air() { return Some((straight + 55, diagonal + 70)); }
            if foot == VoxelMaterial::WaterShallow && solid { return Some((straight + 28, diagonal + 36)); }
        }
        Some((straight, diagonal))
    }

    //验收撤离路线时扣除临时站板，只有手动搭好的木梯能继续使用。
    pub(crate) fn walkable_after_teardown(&self, p: IVec3, fixed_ladder: bool) -> bool {
        self.walkable_with_support(p.x, p.y, p.z, 0, if fixed_ladder { NAV_LADDER } else { 0 })
    }

    //楼板、有效梯段和门洞只需留出两格净空，其他位置还要让出头顶一格。
    #[inline]
    fn clearance(foot: u8, support: u8, scaffold: u8, ladder: u8) -> i32 {
        if foot & (ladder | NAV_PORTAL) != 0 || support & (NAV_BUILT_SOLID | scaffold) != 0 { 2 } else { 3 }
    }

    //家具落成前按寻路实际使用的净空检查附近居民和已预约的工位。
    pub(crate) fn stand_clearance(&self, p: IVec3) -> i32 {
        Self::clearance(self.nav_flags(p.x, p.y, p.z), self.nav_flags(p.x, p.y - 1, p.z), NAV_SCAFFOLD, NAV_LADDER)
    }

    //支撑与梯子分别影响落脚和头顶净空。
    #[inline]
    fn walkable_with_support(&self, x: i32, y: i32, z: i32, scaffold: u8, ladder: u8) -> bool {
        if y <= 0 || !self.in_bounds(x, y + 2, z) {
            return false;
        }
        let foot_flags = self.nav_flags(x, y, z);
        if (foot_flags & (NAV_BUILT_SOLID | NAV_ENTITY_BLOCKED)) != 0 {
            return false;
        }
        let foot = self.get(x, y, z);
        let swimming = foot.is_water() && self.get(x, y + 1, z).is_air();
        if !(foot.is_air() || foot == VoxelMaterial::WaterShallow || swimming) {
            return false;
        }
        let on_ladder = (foot_flags & ladder) != 0;
        let support_flags = self.nav_flags(x, y - 1, z);
        if !on_ladder && !swimming && (support_flags & (NAV_TERRAIN_SOLID | NAV_BUILT_SOLID | scaffold)) == 0 {
            return false;
        }
        let head1_flags = self.nav_flags(x, y + 1, z);
        if (head1_flags & (NAV_TERRAIN_SOLID | NAV_BUILT_SOLID | NAV_ENTITY_BLOCKED)) != 0 {
            return false;
        }
        if Self::clearance(foot_flags, support_flags, scaffold, ladder) == 3
            && self.is_blocked(x, y + 2, z) {
            return false;
        }
        true
    }

    //同层近距离视线仅检查覆盖矩形内的分块，跨层或有潜在障碍时保留精确射线。
    fn clear_sight_layer(&self, from: Vec3, to: Vec3) -> bool {
        let a = from.floor().as_ivec3();
        let b = to.floor().as_ivec3();
        if a.y != b.y || !self.in_bounds(a.x, a.y, a.z) || !self.in_bounds(b.x, b.y, b.z) {
            return false;
        }
        let y = a.y as usize / CHUNK_SIZE;
        let layer = a.y as usize % CHUNK_SIZE;
        let x0 = a.x.min(b.x) as usize / CHUNK_SIZE;
        let x1 = a.x.max(b.x) as usize / CHUNK_SIZE;
        let z0 = a.z.min(b.z) as usize / CHUNK_SIZE;
        let z1 = a.z.max(b.z) as usize / CHUNK_SIZE;
        for z in z0..=z1 {
            for x in x0..=x1 {
                if self.chunks[self.chunk_index(x, y, z)].sight_cells[layer] != 0 { return false; }
            }
        }
        true
    }

    //判定实心地形、建筑和不透明实体的遮挡，水面不阻挡视线。
    pub fn has_line_of_sight(&self, from: Vec3, to: Vec3) -> bool {
        let delta = to - from;
        let dist = delta.length();
        if dist <= 0.6 || (dist <= 4.0 * CHUNK_SIZE as f32 && self.clear_sight_layer(from, to)) {
            return true;
        }
        match self.raycast_solid(from, delta / dist, dist - 0.35) {
            None => true,
            Some(hit) => hit.distance >= dist - 0.5,
        }
    }

    // 仅检测实心地形与建筑阻挡（忽略水体，用于视线与弹丸碰撞）
    pub fn raycast_solid(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<VoxelRayHit> {
        self.raycast_inner(origin, dir, max_dist, true, |_| false, |_| false)
    }

    // 3D DDA 网格射线检测，命中第一个非空气体素（含水面，用于鼠标拾取）
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<VoxelRayHit> {
        self.raycast_visible(origin, dir, max_dist, |_| false, |_| false)
    }

    //按当前视图分别剔除隐藏的地形和建筑方块。
    pub fn raycast_visible(&self, origin: Vec3, dir: Vec3, max_dist: f32, hidden: impl Fn(IVec3) -> bool, hidden_building: impl Fn(IVec3) -> bool) -> Option<VoxelRayHit> {
        self.raycast_inner(origin, dir, max_dist, false, hidden, hidden_building)
    }

    fn raycast_inner(
        &self,
        origin: Vec3,
        dir: Vec3,
        max_dist: f32,
        solid_only: bool,
        hidden: impl Fn(IVec3) -> bool,
        hidden_building: impl Fn(IVec3) -> bool,
    ) -> Option<VoxelRayHit> {
        Self::trace_cells(origin, dir, max_dist, |cell| {
            if !self.in_bounds(cell.x, cell.y, cell.z) { return false; }
            let flags = self.nav_flags(cell.x, cell.y, cell.z);
            //战斗视线只关心实体，直接复用导航位。拾取射线还要识别水等非空气材质。
            let hit_terrain = if solid_only {
                flags & NAV_TERRAIN_SOLID != 0
            } else {
                cell.y < self.ceiling_y && !self.get(cell.x, cell.y, cell.z).is_air()
            };
            let opaque = solid_only && flags & NAV_ENTITY_BLOCKED != 0 && self.entity_occupancy
                .get(&self.occupancy_idx(cell.x, cell.y, cell.z)).is_some_and(|count| count.opaque > 0);
            opaque || (hit_terrain && !hidden(cell)) || (flags & NAV_BUILT_SOLID != 0 && !hidden_building(cell))
        })
    }

    //按射线穿过网格的顺序逐格判断，让施工、拾取与第一人称互动共用相同的边界。
    pub fn trace_cells(origin: Vec3, dir: Vec3, max_dist: f32,
                       mut hit: impl FnMut(IVec3) -> bool) -> Option<VoxelRayHit> {
        let dir = dir.normalize_or_zero();
        if dir.length_squared() < 1e-6 {
            return None;
        }

        let mut cell = IVec3::new(
            origin.x.floor() as i32,
            origin.y.floor() as i32,
            origin.z.floor() as i32,
        );
        let step = IVec3::new(
            if dir.x >= 0.0 { 1 } else { -1 },
            if dir.y >= 0.0 { 1 } else { -1 },
            if dir.z >= 0.0 { 1 } else { -1 },
        );

        let inv = Vec3::new(
            if dir.x.abs() > 1e-7 { 1.0 / dir.x } else { f32::INFINITY },
            if dir.y.abs() > 1e-7 { 1.0 / dir.y } else { f32::INFINITY },
            if dir.z.abs() > 1e-7 { 1.0 / dir.z } else { f32::INFINITY },
        );
        let t_delta = Vec3::new(inv.x.abs(), inv.y.abs(), inv.z.abs());

        let next_boundary = |o: f32, c: i32, s: i32| -> f32 {
            if s > 0 { (c + 1) as f32 - o } else { o - c as f32 }
        };
        let mut t_max = Vec3::new(
            next_boundary(origin.x, cell.x, step.x) * t_delta.x,
            next_boundary(origin.y, cell.y, step.y) * t_delta.y,
            next_boundary(origin.z, cell.z, step.z) * t_delta.z,
        );

        let mut normal = IVec3::ZERO;
        let mut dist = 0.0;
        while dist <= max_dist {
            if hit(cell) {
                return Some(VoxelRayHit { cell, normal, distance: dist });
            }
            if t_max.x < t_max.y && t_max.x < t_max.z {
                dist = t_max.x;
                t_max.x += t_delta.x;
                cell.x += step.x;
                normal = IVec3::new(-step.x, 0, 0);
            } else if t_max.y < t_max.z {
                dist = t_max.y;
                t_max.y += t_delta.y;
                cell.y += step.y;
                normal = IVec3::new(0, -step.y, 0);
            } else {
                dist = t_max.z;
                t_max.z += t_delta.z;
                cell.z += step.z;
                normal = IVec3::new(0, 0, -step.z);
            }
        }
        None
    }
}

//水域、平原、丘陵和山地四类地貌。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerrainKind {
    Water,
    Plains,
    Foothills,
    Mountains,
}


#[inline]
fn rock_material(band: usize) -> VoxelMaterial {
    match band {
        0 => VoxelMaterial::Rock1,
        1 => VoxelMaterial::Rock2,
        2 => VoxelMaterial::Rock3,
        3 => VoxelMaterial::Rock4,
        4 => VoxelMaterial::Rock5,
        _ => VoxelMaterial::Rock6,
    }
}

//扫描两遍，计算到台阶或水岸的曼哈顿距离并限制最大值。
fn compute_edge_distance_field(
    heights: &[i32],
    water_tops: &[i32],
    sx: usize,
    sz: usize,
    max_d: u8,
) -> Vec<u8> {
    let mut dist = vec![max_d; sx * sz];
    for z in 0..sz {
        for x in 0..sx {
            let idx = x + z * sx;
            let h = heights[idx];
            let wet = water_tops[idx] > 0;
            let boundary = x == 0
                || z == 0
                || x + 1 == sx
                || z + 1 == sz
                || heights[idx - 1] != h
                || heights[idx + 1] != h
                || heights[idx - sx] != h
                || heights[idx + sx] != h
                || (water_tops[idx - 1] > 0) != wet
                || (water_tops[idx + 1] > 0) != wet
                || (water_tops[idx - sx] > 0) != wet
                || (water_tops[idx + sx] > 0) != wet;
            if boundary {
                dist[idx] = 1;
            }
        }
    }
    for z in 0..sz {
        for x in 0..sx {
            let idx = x + z * sx;
            let mut d = dist[idx];
            if x > 0 {
                d = d.min(dist[idx - 1].saturating_add(1));
            }
            if z > 0 {
                d = d.min(dist[idx - sx].saturating_add(1));
            }
            dist[idx] = d.min(max_d);
        }
    }
    for z in (0..sz).rev() {
        for x in (0..sx).rev() {
            let idx = x + z * sx;
            let mut d = dist[idx];
            if x + 1 < sx {
                d = d.min(dist[idx + 1].saturating_add(1));
            }
            if z + 1 < sz {
                d = d.min(dist[idx + sx].saturating_add(1));
            }
            dist[idx] = d.min(max_d);
        }
    }
    dist
}

#[inline]
fn hash3d_u32(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    let mut n = seed
        ^ (x as u32).wrapping_mul(374_761_393)
        ^ (y as u32).wrapping_mul(668_265_263)
        ^ (z as u32).wrapping_mul(2_147_483_647);
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    n ^ (n >> 16)
}
