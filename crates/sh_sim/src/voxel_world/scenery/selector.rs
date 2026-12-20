use glam::IVec2;
use sh_assets::vanilla::landmarks::{Habitat, Landmark, Landmarks, ScenarioKind};

use super::super::{FEAT_W, FEATURE_BLOCK_SIZE, FeatureCell, MAP_TILE, TerrainKind, VanillaWorldBlueprint};
use super::Site;

const SIDE: usize = MAP_TILE / FEATURE_BLOCK_SIZE;
const STEP: i32 = FEATURE_BLOCK_SIZE as i32;

//同一块内先放立即生效的场景，标出占地后再放探索时激活的场景。
struct Tile {
    habitat: [Habitat; SIDE * SIDE],
    height: [i32; SIDE * SIDE],
}

impl Tile {
    //山地优先，其次是水面和森林，已有植物或岩堆的格子单独标记。
    fn new(bp: &VanillaWorldBlueprint, origin: IVec2) -> Self {
        let mut tile = Self { habitat: [Habitat::None; SIDE * SIDE], height: [0; SIDE * SIDE] };
        for i in 0..SIDE * SIDE {
            let p = origin + IVec2::new((i % SIDE) as i32, (i / SIDE) as i32) * STEP;
            //落点可能偏移半个地貌格，四角中任一处没有地面就不能摆放场景。
            if !bp.thickness.is_empty() && [p, p + IVec2::X * (STEP - 1), p + IVec2::Y * (STEP - 1),
                p + IVec2::splat(STEP - 1)].iter().any(|q| bp.thickness_at(q.x, q.y) == 0) {
                tile.height[i] = -1;
                continue;
            }
            let (x, z) = bp.world_to_feat(p.x, p.y);
            let index = x + z * FEAT_W;
            tile.height[i] = bp.elevation_map[index];
            tile.habitat[i] = match (bp.terrain_kind_of(tile.height[i]), bp.feature_map[index]) {
                (TerrainKind::Mountains, _) => Habitat::Mountains,
                (_, FeatureCell::WaterDeep | FeatureCell::WaterShallow) => Habitat::Water,
                (_, FeatureCell::Tree(..) | FeatureCell::Thinned(_)) => Habitat::Forest,
                (TerrainKind::Plains, FeatureCell::None) => Habitat::Plains,
                (TerrainKind::Foothills, FeatureCell::None) => Habitat::Foothills,
                _ => Habitat::Occupied,
            };
        }
        tile
    }

    //仅向东、向南检查相连的障碍，超过允许规模即停止。
    fn can_overwrite(&self, x: usize, z: usize, left: &mut usize) -> bool {
        if x >= SIDE || z >= SIDE || self.habitat[z * SIDE + x] != Habitat::Occupied { return true; }
        if *left == 0 { return false; }
        *left -= 1;
        self.can_overwrite(x + 1, z, left) && self.can_overwrite(x, z + 1, left)
    }

    //所有覆盖格都要满足栖息地和高度要求，不能只检查中心点。
    fn fits(&self, spec: &Landmark, x: usize, z: usize, w: usize, h: usize) -> bool {
        let elevation = self.height[z * SIDE + x];
        for j in z..z + h {
            for i in x..x + w {
                let k = j * SIDE + i;
                if self.height[k] < 0 || spec.flat && self.height[k] != elevation { return false; }
                if spec.habitats.contains(&self.habitat[k]) { continue; }
                let mut limit = spec.overwrite;
                if self.habitat[k] != Habitat::Occupied || limit <= 1 || !self.can_overwrite(i, j, &mut limit) {
                    return false;
                }
            }
        }
        true
    }

    //从合格的左上角等概率抽取一个，再在地貌格的剩余边距中随机偏移。
    fn place(&mut self, spec: &Landmark, state: &mut u32) -> Option<IVec2> {
        let [w, h] = dimensions(spec);
        if w > SIDE || h > SIDE { return None; }
        let mut sites = [0usize; SIDE * SIDE];
        let mut count = 0;
        for z in 0..=SIDE - h {
            for x in 0..=SIDE - w {
                if !self.fits(spec, x, z, w, h) { continue; }
                sites[count] = z * SIDE + x;
                count += 1;
            }
        }
        if count == 0 { return None; }
        let index = sites[roll(state, count)];
        for row in 0..h {
            let start = index + row * SIDE;
            self.habitat[start..start + w].fill(Habitat::Occupied);
        }
        let slack = IVec2::new(w as i32, h as i32) * STEP - spec.size;
        let jitter = IVec2::from_array(slack.to_array().map(|v| roll(state, v as usize + 1) as i32));
        Some(IVec2::new((index % SIDE) as i32, (index / SIDE) as i32) * STEP + jitter)
    }
}

//体素尺寸向上取整到地貌格。
fn dimensions(spec: &Landmark) -> [usize; 2] {
    spec.size.to_array().map(|v| (v as usize).div_ceil(FEATURE_BLOCK_SIZE))
}

//使用随机数高位，避免按二的幂取模时出现固定周期。
fn roll(state: &mut u32, len: usize) -> usize {
    ((crate::GameWorld::draw_u32(state) as u64 * len as u64) >> 32) as usize
}

//场景抽样使用左闭右开的单位区间。
fn unit(state: &mut u32) -> f64 {
    f64::from(crate::GameWorld::draw_u32(state)) / 4294967296.0
}

//瓦片与随机优先级场景都按种子打乱，避免地标堆在地图一角。
fn shuffle<T>(state: &mut u32, values: &mut [T]) {
    for i in (1..values.len()).rev() {
        values.swap(i, roll(state, i + 1));
    }
}

//全图共享分类余量和唯一地标，重建地图不消费城镇模拟的随机序列。
struct Selection<'a> {
    catalog: &'a Landmarks,
    remaining: Vec<usize>,
    densities: Vec<f64>,
    enabled: Vec<bool>,
    state: u32,
}

impl Selection<'_> {
    //每个栖息地的抽取次数由面积和密度决定，小数部分只抽一次。
    fn candidates(&mut self, tile: &Tile, revealed: bool) -> Vec<usize> {
        let mut volumes = [0usize; Habitat::ALL.len()];
        for &kind in &tile.habitat { volumes[kind as usize] += 1; }
        let entries = &self.catalog.entries;
        let categories = &self.catalog.categories;
        let mut ordered = Vec::new();
        let mut random = Vec::new();
        let mut pool = Vec::new();
        for (category, rules) in categories.iter().enumerate() {
            if rules.revealed != revealed || self.remaining[category] == 0 || self.densities[category] == 0.0 { continue; }
            for habitat in Habitat::ALL {
                let volume = volumes[habitat as usize];
                if volume == 0 { continue; }
                pool.clear();
                let mut total = 0.0;
                for (i, spec) in entries.iter().enumerate() {
                    if spec.category != category || !self.enabled[i] || !spec.habitats.contains(&habitat) { continue; }
                    let [w, h] = dimensions(spec);
                    total += spec.weight / (w * h) as f64;
                    pool.push((total, i));
                }
                if pool.is_empty() { continue; }
                let expected = volume as f64 * self.densities[category];
                let count = expected as usize + usize::from(expected.fract() > 0.0 && unit(&mut self.state) < expected.fract());
                for _ in 0..count {
                    let ticket = unit(&mut self.state) * total;
                    let index = pool[pool.partition_point(|&(w, _)| w <= ticket)].1;
                    if rules.priority.is_some() { ordered.push(index); } else { random.push(index); }
                }
            }
        }
        ordered.sort_by(|&i, &j| {
            let (a, b) = (&entries[i], &entries[j]);
            let area = |v: &Landmark| i64::from(v.size.x) * i64::from(v.size.y);
            categories[b.category].priority.cmp(&categories[a.category].priority)
                .then_with(|| area(b).cmp(&area(a))).then_with(|| a.weight.total_cmp(&b.weight))
        });
        shuffle(&mut self.state, &mut random);
        ordered.extend(random);
        ordered
    }

    //同一占地状态下找不到落点的候选只扫描一次。
    fn place(&mut self, tile: &mut Tile, origin: IVec2, revealed: bool, out: &mut Vec<Site>) {
        let mut excluded = vec![false; self.remaining.len()];
        let mut failed = vec![false; self.enabled.len()];
        for index in self.candidates(tile, revealed) {
            let spec = &self.catalog.entries[index];
            let category = spec.category;
            if failed[index] || !self.enabled[index] || excluded[category] || self.remaining[category] == 0 { continue; }
            let Some(offset) = tile.place(spec, &mut self.state) else {
                failed[index] = true;
                continue;
            };
            failed.fill(false);
            for &blocked in &self.catalog.categories[category].excludes { excluded[blocked] = true; }
            self.remaining[category] -= 1;
            if spec.unique { self.enabled[index] = false; }
            let angle = match &spec.kind {
                ScenarioKind::Brush { rotation, .. } => rotation.unwrap_or_else(|| roll(&mut self.state, 4) as i32 * 90),
                _ => 0,
            };
            out.push(Site { index, origin: origin + offset, angle });
        }
    }
}

//按开局地图范围抽取场景，读档和联机重建时沿用同一顺序。
pub(super) fn select(size: IVec2, offset: IVec2, bp: &VanillaWorldBlueprint, catalog: &Landmarks) -> Vec<Site> {
    let mut state = super::super::hash3d_u32(offset.x, 1, offset.y, bp.seed);
    //地表装饰和水景分别调节，保留探索场景、巢穴和矿床的原有分布。
    let (remaining, densities) = catalog.categories.iter().map(|c| {
        let factor = if c.revealed { 1.0 } else if c.name.contains("water") {
            f64::from(bp.settings.water_density)
        } else { f64::from(bp.settings.land_density) };
        let count = if c.limits.is_empty() { usize::MAX } else {
            (c.limits[roll(&mut state, c.limits.len())] as f64 * factor).ceil() as usize
        };
        (count, (c.density * factor).min(1.0))
    }).unzip();
    let enabled = catalog.entries.iter().map(|s| s.supports(bp.biome, &bp.biome_id) && s.weight > 0.0).collect();
    let mut selection = Selection { catalog, remaining, densities, enabled, state };
    let mut tiles = Vec::new();
    for z in 0..size.y / MAP_TILE as i32 {
        for x in 0..size.x / MAP_TILE as i32 { tiles.push(IVec2::new(x, z) * MAP_TILE as i32); }
    }
    shuffle(&mut selection.state, &mut tiles);
    let mut sites = Vec::new();
    for origin in tiles {
        let mut tile = Tile::new(bp, origin + offset);
        selection.place(&mut tile, origin, false, &mut sites);
        selection.place(&mut tile, origin, true, &mut sites);
    }
    sites
}
