use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{IVec2, IVec3};
use sh_assets::{defs::ResourceCatalog, vanilla::landmarks::Landmarks};
use crate::{EmbarkConfig, GameWorld};
use super::{FEATURE_BLOCK_SIZE, MAP_TILE, VanillaWorldBlueprint, VoxelMaterial, hash3d_u32, scenery::material};
use super::vanilla_gen::TILES_X;

impl VoxelMaterial {
    //水平剖面保留原生矿脉和由地层目录分配的矿石。
    pub fn is_ore(self) -> bool {
        matches!(self, Self::CopperVein | Self::TinVein | Self::IronVein | Self::SilverVein | Self::GoldVein | Self::CoalVein)
            || self.mineral_index().is_some()
    }

    //采矿结算和指针提示共用同一个矿种标识。
    pub fn ore_key(self, catalog: &Landmarks) -> Option<&str> {
        Some(match self {
            Self::CopperVein => "copper_ore",
            Self::TinVein => "tin_ore",
            Self::IronVein => "iron_ore",
            Self::SilverVein => "silver_ore",
            Self::GoldVein => "gold_ore",
            Self::CoalVein => "coal",
            _ => &catalog.minerals.get(self.mineral_index()?)?.kind,
        })
    }
}

impl GameWorld {
    //只标注矿脉，普通岩石的随机伴生矿不作为矿种提示。
    pub fn ore_name(&self, mat: VoxelMaterial) -> Option<&str> {
        use sh_assets::vanilla::treasure::Reward;
        let data = self.resources.vanilla.as_ref()?;
        if let Some(i) = mat.mineral_index() && let Some(name) = data.landmarks.minerals.get(i)?.name.as_deref() {
            return Some(name);
        }
        let key = mat.ore_key(&data.landmarks)?;
        let biome = data.ecology.biome(self.biome);
        let table = biome.mining_loot_by_kind.get(key)?;
        let (_, id) = table.0.iter().flat_map(|group| &group.items)
            .filter_map(|entry| match &entry.reward {
                Reward::Item(id) => Some((entry.weight, *id)),
                _ => None,
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))?;
        Some(&self.resources.get(id).display_name)
    }
}

//单层矿带按起点和末端的闭区间铺设，直角处向后多铺一个半径。
pub(crate) struct Vein {
    pub lo: IVec3,
    pub hi: IVec3,
}

impl Vein {
    //折线段的终点也是下一段的起点。
    fn segment(start: IVec3, dir: IVec3, side: IVec3, length: i32, radius: i32, connect: bool) -> (Self, IVec3) {
        let end = start + dir * (length - 1);
        let a = start - side * radius - if connect { dir * radius } else { IVec3::ZERO };
        let b = end + side * radius;
        (Self { lo: a.min(b), hi: a.max(b) }, end)
    }
}

//沿随机选出的正交方向延伸矿脉。
fn rotate(p: IVec3, turns: i32) -> IVec3 {
    match turns.rem_euclid(4) {
        1 => IVec3::new(-p.z, p.y, p.x),
        2 => IVec3::new(-p.x, p.y, -p.z),
        3 => IVec3::new(p.z, p.y, -p.x),
        _ => p,
    }
}

//以高位缩放到闭区间，短矿脉允许折段的两个端点逆序。
fn range(state: &mut u32, a: i32, b: i32) -> i32 {
    let count = u64::from(a.abs_diff(b)) + 1;
    a.min(b) + ((u64::from(GameWorld::draw_u32(state)) * count) >> 32) as i32
}

//每个采矿层留一格顶岩，水平矿带从主矿体中间两层向外延伸。
pub(crate) fn network(state: &mut u32, height: i32, count: [u32; 2], length: [u32; 2],
    radius: i32, lode: [u32; 2]) -> Vec<Vein>
{
    let rx = range(state, lode[0] as i32, lode[1] as i32);
    let rz = range(state, lode[0] as i32, lode[1] as i32);
    let mut slices = vec![
        Vein { lo: IVec3::new(-rx, 0, -rz), hi: IVec3::new(rx, height - 2, rz) },
        Vein { lo: IVec3::new(-rx - 1, 1, -rz - 1), hi: IVec3::new(rx + 1, height - 3, rz + 1) },
    ];
    let n = range(state, count[0] as i32, count[1] as i32);
    for _ in 0..n {
        let bent = GameWorld::draw_u32(state) < 1 << 31;
        let len = range(state, length[0] as i32, length[1] as i32);
        let turn = range(state, 0, 3);
        let dir = rotate(IVec3::X, turn);
        let side = rotate(IVec3::Z, turn) * (2 * range(state, 0, 1) - 1);
        let start = IVec3::Y * range(state, 1, 2);
        if bent {
            let half = (length[0] / 2) as i32;
            let bend_at = range(state, half, len - radius);
            let offset = range(state, 12, half);
            let (a, corner) = Vein::segment(start, dir, side, bend_at, radius, false);
            let (b, corner) = Vein::segment(corner, side, dir, offset, radius, true);
            let (c, _) = Vein::segment(corner, dir, side, len - bend_at + 1, radius, true);
            slices.extend([a, b, c]);
        } else {
            slices.push(Vein::segment(start, dir, side, len, radius, false).0);
        }
    }
    slices
}

//场景占地按特征格向上取整。选择权重除以面积，避免大矿床挤掉小矿床。
struct Candidate {
    index: usize,
    ore: VoxelMaterial,
    size: IVec2,
    cumulative: f64,
}

//位置和形状种子在建图时确定，探索顺序不会改变矿床的种类和走向。
pub(crate) struct Deposit {
    index: usize,
    origin: IVec3,
    seed: u32,
    ore: VoxelMaterial,
    pub lo: IVec2,
    pub hi: IVec2,
}

const DEPTH: i32 = 6;
const STEP: i32 = FEATURE_BLOCK_SIZE as i32;
const TILE: i32 = MAP_TILE as i32;

//每个可用的地下采矿层对应一个候选位置，高山最多计入最上面的六层。
fn collect_sites(bp: &VanillaWorldBlueprint, tile: IVec2, height: i32, sites: &mut Vec<IVec3>) {
    let minimum = bp.profile.mountains.step_size * 2;
    sites.clear();
    for z in 0..TILE / STEP {
        for x in 0..TILE / STEP {
            let p = tile + IVec2::new(x, z) * STEP + IVec2::splat(STEP / 2);
            let elevation = bp.underground_rock_at(p.x, p.y);
            let bottom = bp.micro_elevation_at(p.x, p.y) + i32::from(bp.rock_layers != super::RockLayers::Aligned)
                - i32::from(bp.thickness_at(p.x, p.y));
            let levels = ((elevation - minimum.max(bottom)) / height).min(DEPTH);
            let end = elevation / height;
            for slice in end - levels..end {
                sites.push(IVec3::new(p.x, slice * height, p.y));
            }
        }
    }
}

impl VanillaWorldBlueprint {
    //按大地图的绝对瓦片播种。相邻瓦片也能伸入当前落地区，换落点不会截断边界矿脉。
    pub(crate) fn plan_ores(&self, cfg: &EmbarkConfig, resources: &ResourceCatalog) -> Vec<Option<Deposit>> {
        let offset = crate::embark::landing_offset(cfg.landing_norm, self.width(), self.rows);
        let data = resources.vanilla.as_ref().expect_text("sim.world.production_mineral_deposits_landmarks_requires");
        let catalog = &data.landmarks;
        let height = data.constants.construction.mine_cell_height;
        let mut deposits = Vec::new();
        let mut pool = Vec::new();
        let mut total = 0.0;
        let mut reach = 0;
        for (index, spec) in catalog.ores.iter().enumerate() {
            if spec.weight == 0.0 || !spec.biomes.is_empty()
                && !spec.biomes.iter().any(|b| b == &self.biome_id || b == self.biome.key()
                    || b.strip_prefix("stonehearth:biome:") == Some(self.biome.key())) { continue; }
            let Some(ore) = material(&spec.kind, catalog).filter(|m| m.is_solid() && *m != VoxelMaterial::Bedrock) else {
                log::warn!("{}", lang::trf("sim.voxel_world.t_identify_mineral_deposits", &[format_args!("{}", spec.kind)]));
                continue;
            };
            let size = IVec2::from_array(spec.size.map(|v| v.div_ceil(FEATURE_BLOCK_SIZE as u32) as i32));
            total += spec.weight / (f64::from(size.x) * f64::from(size.y));
            reach = reach.max((spec.length[1] as i32).max(12) + spec.radius).max(spec.lode[1] as i32 + 1);
            pool.push(Candidate { index, ore, size, cumulative: total });
        }
        if pool.is_empty() || catalog.ore_density == 0.0 { return deposits; }

        let size = IVec2::splat(self.width() as i32);
        let pad = IVec2::splat(reach);
        //矿带可以从邻块延伸过来，但大地图以外没有矿床，不能重复使用边缘柱的岩层高度。
        let first = (offset - pad).div_euclid(IVec2::splat(TILE)).max(IVec2::ZERO);
        let last = (offset + size - IVec2::ONE + pad).div_euclid(IVec2::splat(TILE))
            .min(IVec2::new(TILES_X as i32 - 1, self.rows as i32 * STEP / TILE - 1));
        let mut sites = Vec::with_capacity((TILE / STEP * TILE / STEP * DEPTH) as usize);
        let mut occupied: Vec<(i32, IVec2, IVec2)> = Vec::new();
        for tz in first.y..=last.y {
            for tx in first.x..=last.x {
                let tile = IVec2::new(tx, tz) * TILE;
                collect_sites(self, tile, height, &mut sites);
                if sites.is_empty() { continue; }
                occupied.clear();
                let mut state = hash3d_u32(tx, 0, tz, self.seed);
                let expected = sites.len() as f64 * catalog.ore_density;
                let attempts = expected as usize + usize::from(unit(&mut state) < expected.fract());
                for _ in 0..attempts {
                    let roll = unit(&mut state) * total;
                    let entry = &pool[pool.partition_point(|c| c.cumulative <= roll)];
                    let site = sites[range(&mut state, 0, sites.len() as i32 - 1) as usize];
                    let center = IVec2::new(site.x, site.z);
                    let lo = (center - tile) / STEP - entry.size / 2;
                    let hi = lo + entry.size;
                    if occupied.iter().any(|&(y, a, b)| y == site.y && lo.cmplt(b).all() && a.cmplt(hi).all()) { continue; }
                    occupied.push((site.y, lo, hi));
                    let local = center - offset;
                    if local.cmplt(-pad).any() || local.cmpge(size + pad).any() { continue; }

                    //矿体在地图外但矿带可伸入时，从对应的边缘地貌格触发。
                    let start = (tile + lo * STEP - offset).div_euclid(IVec2::splat(STEP));
                    let end = size / STEP;
                    deposits.push(Some(Deposit {
                        index: entry.index,
                        origin: IVec3::new(local.x, site.y, local.y),
                        seed: hash3d_u32(site.x, site.y, site.z, self.seed),
                        ore: entry.ore,
                        lo: start.clamp(IVec2::ZERO, end - IVec2::ONE),
                        hi: (start + entry.size).clamp(IVec2::ONE, end),
                    }));
                }
            }
        }
        deposits
    }
}

impl GameWorld {
    //读档、客机和房主按同一顺序生成矿脉，普通矿格不单独写入存档或网络差分。
    pub(crate) fn reveal_ore(&mut self, id: u32) -> Result<(), &'static str> {
        let mut deposit = self.terrain.deposits.get_mut(id as usize).ok_or(lang::tr("sim.voxel_world.deposit_number_beyond_map"))?
            .take().ok_or(lang::tr("sim.voxel_world.repeat_activation_discovered_deposits"))?;
        let data = self.resources.vanilla.as_ref().expect_text("sim.voxel_world.activation_deposits_requires_topography");
        let spec = &data.landmarks.ores[deposit.index];
        let veins = network(&mut deposit.seed, data.constants.construction.mine_cell_height,
            spec.count, spec.length, spec.radius, spec.lode);
        for part in veins {
            self.paint_ore(deposit.origin + part.lo, deposit.origin + part.hi, deposit.ore);
        }
        self.terrain.known_ores.push(id);
        Ok(())
    }

    //只替换自然实心地层。已挖空、已改造或由地标覆盖的格子以实际地形差分为准。
    fn paint_ore(&mut self, lo: IVec3, hi: IVec3, ore: VoxelMaterial) {
        let lo = lo.max(IVec3::Y);
        let terrain = &mut self.terrain;
        let hi = hi.min(IVec3::new(terrain.size_x(), terrain.size_y(), terrain.size_z()) - IVec3::ONE);
        if lo.cmpgt(hi).any() { return; }
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                for x in lo.x..=hi.x {
                    let old = terrain.get(x, y, z);
                    let p = IVec3::new(x, y, z);
                    if old.is_solid() && old != VoxelMaterial::Bedrock && old != ore && !self.voxel_diffs.contains_key(&p) {
                        terrain.set_voxel(p, ore);
                    }
                }
            }
        }
    }
}

//生成左闭右开的权重抽样值。
fn unit(state: &mut u32) -> f64 {
    f64::from(GameWorld::draw_u32(state)) / 4294967296.0
}
