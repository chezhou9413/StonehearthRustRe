use super::{CHUNK_SIZE, CHUNK_VOLUME, ChunkNav, ChunkVoxels, NAV_TERRAIN_SOLID, VoxelChunk, VoxelMaterial};
use super::vanilla_gen::{LcgRng, simplex_2d};
use glam::{IVec2, Vec2};
use sh_assets::{biomes::Cavern, vanilla::terrain::TerrainProfile};

//大地图和实景以同一个绝对坐标河道为准，逐行计算曲线，不在每个体素上求三角函数。
#[derive(Clone, Copy, Debug)]
pub(super) struct CavernLayout {
    seed: u32,
    spacing: i32,
    width: f32,
    phase: f32,
}

//浅滩连续横跨水道，居民不需要先在两岸架桥。
pub(super) struct Channel {
    spacing: i32,
    axis: i32,
    radius: i32,
    ford: bool,
}

impl CavernLayout {
    //河道和岩柱使用同一世界种子，换落点不移动地貌。
    pub(super) fn new(cave: &Cavern, seed: u32) -> Self {
        Self { seed, spacing: i32::from(cave.river_spacing), width: f32::from(cave.river_width),
            phase: (seed.wrapping_mul(2654435761) >> 16) as f32 * 0.0001 }
    }

    //选址图按地貌格采样，落地时按逐列相同的绝对坐标生成。每段河间岩带单独取种子。
    pub(super) fn sculpt(&self, heights: &mut [i32], width: usize, origin: IVec2, stride: i32, profile: TerrainProfile) {
        let floor = profile.plains_max();
        let relief = profile.peak() - floor;
        //原有山地作为洞厅内的低台，给接顶石柱留出明显的高度差。
        for h in heights.iter_mut() {
            if *h > profile.foothills_max() {
                *h = profile.foothills_max() + (*h - profile.foothills_max()) / 3;
            }
        }
        let end = origin + IVec2::new(width as i32, (heights.len() / width) as i32) * stride;
        let step = 144;
        for band in (origin.y.div_euclid(step) - 1)..=end.y.div_euclid(step) + 1 {
            let mid = band * step + step / 2;
            let bend = self.row(mid).axis;
            let first = (origin.x - bend).div_euclid(self.spacing) - 2;
            let last = (end.x - bend).div_euclid(self.spacing) + 2;
            for lane in first..=last {
                let seed = self.seed ^ (band as u32).wrapping_mul(0x85ebca6b) ^ (lane as u32).wrapping_mul(0x9e3779b9);
                let mut rng = LcgRng::new(seed);
                let z = mid + (rng.next_f32() * 86.0) as i32 - 43;
                let x = self.row(z).axis + lane * self.spacing
                    + (self.spacing as f32 * (0.29 + 0.42 * rng.next_f32())) as i32;
                let center = Vec2::new(x as f32, z as f32);
                let axis = Vec2::from_angle(rng.next_f32() * std::f32::consts::TAU);
                let length = 31.0 + 23.0 * rng.next_f32();
                let radius = 20.0 + 13.0 * rng.next_f32();
                //长脊、双柱和单峰错列，侧峰沿不同方向延伸，避免同心圆锥。
                let shape = rng.range_usize(3);
                let mut stamp = |at: Vec2, dir: Vec2, radii: Vec2, strength: f32| {
                    let margin = radii.max_element() * 1.45;
                    let min = ((at - origin.as_vec2() - margin) / stride as f32).floor().as_ivec2().max(IVec2::ZERO);
                    let max = ((at - origin.as_vec2() + margin) / stride as f32).ceil().as_ivec2()
                        .min(IVec2::new(width as i32, (heights.len() / width) as i32));
                    for iz in min.y..max.y {
                        let wz = origin.y + iz * stride;
                        let channel = self.row(wz);
                        for ix in min.x..max.x {
                            let wx = origin.x + ix * stride;
                            let bank = channel.bank(wx);
                            if bank < 9 { continue; }
                            let point = Vec2::new(wx as f32, wz as f32);
                            let p = point - at;
                            let d = Vec2::new(dir.dot(p), dir.perp_dot(p)).abs() / radii;
                            let facet = d.max_element() + 0.37 * d.min_element();
                            if facet > 1.42 { continue; }
                            //两档噪声分别切出大裂面和小岩齿，沿河收低山脚，留出连续通路。
                            let r = facet + 0.175 * simplex_2d(point.x * 0.041, point.y * 0.041, seed)
                                + 0.055 * simplex_2d(point.x * 0.135, point.y * 0.135, !seed);
                            let tier = if r < 0.48 { 1.0 } else if r < 0.57 { 0.72 }
                                else if r < 0.69 { 0.51 } else if r < 0.83 { 0.32 }
                                else if r < 0.98 { 0.17 } else if r < 1.12 { 0.075 } else { continue };
                            let rise = relief as f32 * tier * strength * ((bank - 8) as f32 / 16.0).min(1.0);
                            let h = &mut heights[iz as usize * width + ix as usize];
                            *h = (*h).max(floor + rise.round() as i32);
                        }
                    }
                };
                stamp(center, axis, Vec2::new(length, radius), 1.0);
                let side = axis.perp();
                match shape {
                    0 => stamp(center + axis * length * 0.82, axis, Vec2::new(length, radius * 0.72), 1.0),
                    1 => stamp(center + side * (radius * 1.42), side, Vec2::new(radius, length * 0.55), 1.0),
                    _ => stamp(center - axis * length * 0.66, side, Vec2::new(radius * 1.28, 19.0), 0.76),
                }
                let spur = (axis - side).normalize();
                stamp(center - side * radius * 0.76, spur, Vec2::new(length * 0.72, 15.0), 0.56);
            }
        }
    }

    //两个波长控制主弯和浅湾，河宽随岩层改变。
    pub(super) fn row(self, z: i32) -> Channel {
        let t = z as f32 * 0.016 + self.phase;
        let bend = 29.0 * t.sin() + 9.0 * (2.7 * t + self.phase).sin() + self.phase * 41.0;
        Channel {
            spacing: self.spacing,
            axis: bend.round() as i32,
            radius: (self.width * (0.52 + 0.14 * (t * 1.9).cos())).round() as i32,
            ford: (z + (self.phase * 70.0) as i32).rem_euclid(72) < 8,
        }
    }
}

impl Channel {
    //负数位于水中，正数是离岸距离。
    pub(super) fn bank(&self, x: i32) -> i32 {
        let d = (x - self.axis).rem_euclid(self.spacing);
        d.min(self.spacing - d) - self.radius
    }

    //岸边留可涉水带，河心加深。
    pub(super) fn deep(&self, bank: i32) -> bool {
        bank < -2 && !self.ford
    }
}

impl VoxelChunk {
    //整块基岩封顶，保持压缩存储。地面高度缓存仍指向洞底。
    pub(super) fn seal_roof(&mut self) {
        self.voxels = ChunkVoxels::Uniform(VoxelMaterial::Bedrock);
        self.nav_flags = ChunkNav::Uniform(NAV_TERRAIN_SOLID);
        self.solid_count = CHUNK_VOLUME as u16;
        self.sight_cells = [(CHUNK_SIZE * CHUNK_SIZE) as u16; CHUNK_SIZE];
    }
}
