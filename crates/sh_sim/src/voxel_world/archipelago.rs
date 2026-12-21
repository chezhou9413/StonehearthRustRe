use super::{FeatureCell, vanilla_gen::{LcgRng, MACRO_BLOCK_SIZE, MICRO_W, simplex_2d}};
use glam::{IVec2, Vec2};
use rayon::prelude::*;
use sh_assets::{biomes::Archipelago, vanilla::terrain::TerrainProfile};

//海拱的方向和跨度由两岸位置决定。
#[derive(Clone, Debug)]
struct Arch {
    center: IVec2,
    axis: Vec2,
    span: f32,
    rise: f32,
    bend: f32,
}

//预览和实际地形共用原版宏块及同一组海峡地标。
#[derive(Clone, Debug)]
pub(super) struct Isles {
    pub layout: Archipelago,
    seed: u32,
    gates: Vec<Arch>,
}

//海岸两端逐渐变平，保留能建镇的整层草甸。
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Isles {
    //在海湾入口寻找两端有岩岸、垂直方向有足够飞行净空的海峡。
    pub fn new(layout: &Archipelago, seed: u32, map: &[i32]) -> Self {
        let mut rng = LcgRng::new(seed ^ 0xBA71_57AC);
        let mut candidates = Vec::new();
        let step = MACRO_BLOCK_SIZE as i32;
        let rows = (map.len() / MICRO_W) as i32;
        let height = |p: IVec2| map[p.y as usize * MICRO_W + p.x as usize];
        for z in 4..rows - 4 {
            for x in 4..MICRO_W as i32 - 4 {
                let center = IVec2::new(x, z);
                if height(center) >= layout.sea { continue; }
                for axis in [IVec2::X, IVec2::Y, IVec2::ONE, IVec2::new(1, -1)] {
                    let across = IVec2::new(-axis.y, axis.x);
                    if [-2, -1, 1, 2].iter().any(|&d| height(center + across * d) >= layout.sea)
                        || [-1, 1].iter().any(|&d| height(center + axis * d) >= layout.sea) { continue; }
                    let steps = if axis.length_squared() == 1 { 3 } else { 2 };
                    let a = height(center - axis * steps);
                    let b = height(center + axis * steps);
                    if a.max(b) < layout.sea { continue; }
                    let score = a.min(b) + a.max(b) / 3 + rng.range_usize(90) as i32;
                    candidates.push((score, Arch {
                        center: center * step,
                        axis: axis.as_vec2().normalize(),
                        span: 89.0 + rng.next_f32() * 29.0,
                        rise: 49.0 + rng.next_f32() * 27.0,
                        bend: (rng.next_f32() - 0.5) * 26.0,
                    }));
                }
            }
        }
        candidates.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        let mut gates: Vec<Arch> = Vec::new();
        for (_, gate) in candidates {
            if gates.iter().all(|g| (g.center - gate.center).length_squared() > 550 * 550) {
                gates.push(gate);
            }
        }
        Self { layout: layout.clone(), seed, gates }
    }

    //沿原版台阶做局部插值。近岸海床按相对海拔取样，防止高崖把海峡挤成细缝。
    fn surface(&self, map: &[i32], pos: Vec2, detailed: i32, profile: TerrainProfile) -> i32 {
        let sea = self.layout.sea;
        let wave = |size: f32, salt| simplex_2d(pos.x / size, pos.y / size, self.seed ^ salt);
        let warp = Vec2::new(wave(113.0, 11), wave(127.0, 12)) * 14.0
            + Vec2::new(wave(31.0, 13), wave(35.0, 14)) * 4.2;
        let grid = (pos + warp) / MACRO_BLOCK_SIZE as f32;
        let cell = grid.floor().as_ivec2();
        if cell.x < 0 || cell.y < 0 || cell.x + 1 >= MICRO_W as i32
            || cell.y + 1 >= (map.len() / MICRO_W) as i32 { return sea - 7; }
        let i = cell.y as usize * MICRO_W + cell.x as usize;
        let corners = [map[i], map[i+1], map[i+MICRO_W], map[i+MICRO_W+1]];
        if corners.iter().all(|&h| h < sea) { return sea - 7; }
        let plain = profile.plains_max();
        let high = profile.foothills_max();
        let border = wave(66.0, 18);
        let grit = wave(15.0, 19);
        let width = 0.79 + 0.21 * border;
        let t = (grid - cell.as_vec2() - Vec2::splat(0.5)) / width + Vec2::splat(0.5);
        let (u, v) = (smooth(t.x), smooth(t.y));
        let [a,b,c,d] = corners.map(|h| if h < sea { (sea - plain) as f32 } else { (h - sea) as f32 });
        let mut h = sea as f32 + (a + (b-a)*u)*(1.0-v) + (c + (d-c)*u)*v;
        if h > plain as f32 {
            //山脚接回原版岩突，山脊沿冲沟露出不同高度的岩层。
            let weight = smooth((h - plain as f32) / 24.0);
            h += ((detailed as f32 - h).clamp(-12.0, 12.0) * 0.38 + grit * 2.6) * weight;
            h -= (border + 0.19 * grit).abs() * (h - high as f32).max(0.0) * 0.21;
        }
        (h.round() as i32).clamp(sea - 7, profile.peak())
    }

    //只遍历每座拱桥占用的局部范围，拱顶与洞口沿同一条弯曲的岩脊变化。
    pub fn sculpt(&self, micro: &[i32], heights: &mut [i32], width: usize,
                  origin: IVec2, stride: i32, profile: TerrainProfile) -> Vec<i32> {
        let rows = heights.len() / width;
        heights.par_chunks_mut(width).enumerate().for_each(|(z, row)| {
            for (x, h) in row.iter_mut().enumerate() {
                let pos = origin + IVec2::new(x as i32, z as i32) * stride;
                *h = self.surface(micro, pos.as_vec2(), *h, profile);
            }
        });
        let mut openings = if stride == 1 { vec![0; heights.len()] } else { Vec::new() };
        for gate in &self.gates {
            let center = gate.center - origin;
            let bound = IVec2::new(width as i32, rows as i32);
            let lo = ((center - IVec2::splat(140)) / stride).max(IVec2::ZERO);
            let hi = ((center + IVec2::splat(140)) / stride).min(bound);
            for z in lo.y..hi.y {
                for x in lo.x..hi.x {
                    let pos = origin + IVec2::new(x, z) * stride;
                    let diff = (pos - gate.center).as_vec2();
                    let u = diff.dot(gate.axis) / gate.span;
                    if u.abs() >= 1.0 { continue; }
                    let cross = gate.axis.perp_dot(diff) + gate.bend * (1.0 - u*u);
                    let n = simplex_2d(pos.x as f32 * 0.037, pos.y as f32 * 0.037, self.seed);
                    let v = (cross + n * 4.0) / (14.0 + u.abs() * 30.0);
                    let edge = u*u + v*v;
                    if edge >= 1.0 { continue; }
                    let idx = z as usize * width + x as usize;
                    let shoulders = smooth((u.abs() - 0.27) / 0.43) * (43.0 + gate.bend * 2.0 * u);
                    let roof = gate.rise + 28.0 + shoulders - edge * 15.0 + n * 5.0;
                    let coast = smooth((edge - 0.68) * 3.2) * smooth((u.abs() - 0.5) * 3.0);
                    let cap = self.layout.sea + (roof * (1.0 - coast)) as i32;
                    heights[idx] = heights[idx].max(cap.min(profile.peak()));
                    let throat = (u + 0.026 * n) / 0.41;
                    if stride == 1 && throat.abs() < 1.0 {
                        let vault = 8.0 + (gate.rise - 8.0) * (1.0 - throat*throat).sqrt() + n * 3.0;
                        openings[idx] = (self.layout.sea + vault as i32).min(heights[idx] - 6);
                    }
                }
            }
        }
        openings
    }

    //飞行目标使用落地区坐标，排除地图边缘被截断的洞口。
    pub fn gates(&self, origin: IVec2, size: IVec2) -> Vec<IVec2> {
        self.gates.iter().map(|g| g.center - origin)
            .filter(|&p| p.min(size - p).min_element() >= 64).collect()
    }

    //只在临海的迎风崖下布置上升气流，优先选落差大、崖前水面宽的岸段。
    pub fn updrafts(&self, heights: &[i32], width: usize) -> Vec<IVec2> {
        let r = self.layout.lift_radius as usize;
        let sea = self.layout.sea;
        let mut shores = Vec::new();
        for z in (24..heights.len() / width - 24).step_by(8) {
            let h = |x: usize| heights[z * width + x];
            for x in (r..width - r - 12).step_by(8) {
                if h(x) >= sea || h(x - r/2) >= sea || h(x + r/3) >= sea { continue; }
                let top = h(x + r).max(h(x + r + 12));
                if top <= sea + 80 { continue; }
                shores.push((top, IVec2::new(x as i32, z as i32)));
            }
        }
        shores.sort_by_key(|(h, _)| std::cmp::Reverse(*h));
        let mut lifts = Vec::new();
        for (_, pos) in shores {
            if lifts.iter().all(|&p: &IVec2| (pos - p).length_squared() > 390 * 390) {
                lifts.push(pos);
            }
        }
        lifts
    }

    //用海床高度区分浅滩和深水。
    pub fn feature(&self, height: i32) -> FeatureCell {
        if height >= self.layout.sea { FeatureCell::None }
        else if height < self.layout.sea - 2 { FeatureCell::WaterDeep }
        else { FeatureCell::WaterShallow }
    }
}
