use sh_assets::i18n as lang;
use std::ffi::c_void;
use sh_assets::{defs::ResourceCatalog, map_options::MapSettings, native::{Point, abi::{self, MapCell, MapProfile}}, vanilla::terrain::TerrainProfile};
use super::{FEATURE_BLOCK_SIZE, FEAT_W, FeatureCell, MAP_TILE, MAX_MAP_TILES, SETTLEMENT_WIDTH};

//建图只在整张图的阶段边界调用模组，回调不能访问运行中的世界。
struct Access<'a> {
    settings: &'a MapSettings,
    op: u32,
    data: *mut c_void,
}

//向当前回调开放只读选项和本阶段的工作区。
unsafe extern "C" fn request(ctx: *mut c_void, op: u32, key: abi::Text<'_>, _: abi::Text<'_>, _: i64) -> i64 {
    let access = unsafe { &*ctx.cast::<Access>() };
    if op == access.op { return access.data as i64; }
    if op == abi::GET && let Some(id) = unsafe { key.read() } && let Some(&value) = access.settings.get(id) {
        return i64::from(value);
    }
    abi::INVALID
}

//预览、开局和重建均按当前群系展开默认值。
pub(super) struct Generator<'a> {
    resources: &'a ResourceCatalog,
    biome: &'a str,
    seed: u32,
    settings: MapSettings,
}

impl<'a> Generator<'a> {
    //来自客户端、存档或命令行的选项都要通过相同的范围校验。
    pub fn new(resources: &'a ResourceCatalog, biome: &'a str, seed: u32, values: &MapSettings) -> Result<Self, String> {
        let mut settings = MapSettings::new();
        for def in &resources.map_options {
            let value = values.get(&def.id).copied().unwrap_or_else(|| def.initial(biome));
            if value > def.max { return Err(lang::trf("sim.voxel_world.map_options_overceeding_ceiling", &[format_args!("{}", def.id), format_args!("{}", def.max)])); }
            settings.insert(def.id.clone(), value);
        }
        if let Some(id) = values.keys().find(|id| !settings.contains_key(*id)) {
            return Err(lang::trf("sim.voxel_world.unregistered_map_options", &[format_args!("{id}")]));
        }
        Ok(Self { resources, biome, seed, settings })
    }

    //回调失败就终止本次建图，避免预览和实际世界采用不同的规则。
    pub(super) fn invoke(&self, point: Point, op: u32, data: *mut c_void, args: [f64; 4]) -> Result<(), String> {
        let mut access = Access { settings: &self.settings, op, data };
        for hook in self.resources.native.hooks(point) {
            if !hook.def.subject.is_empty() && hook.def.subject != self.biome { continue; }
            let mut call = abi::Call::new(self.biome, f64::from(self.seed));
            call.context = std::ptr::from_mut(&mut access).cast();
            call.service = Some(request);
            call.args = args;
            if hook.invoke(&mut call) != abi::CONTINUE {
                return Err(lang::trf("sim.voxel_world.map_generation_echoes_implementation_failed", &[format_args!("{}", hook.def.id)]));
            }
        }
        Ok(())
    }

    //只允许覆盖本次建图的副本，避免把临时设置写回群系目录。
    pub fn profile(&self, profile: TerrainProfile) -> Result<MapProfile, String> {
        let noise = profile.noise_map_settings;
        let mut p = MapProfile {
            tiles: (SETTLEMENT_WIDTH / MAP_TILE) as u8, lakes: 1, valleys: 1,
            octaves: noise.octaves, plains_percent: profile.plains_percentage,
            persistence: noise.persistence_ratio, bandlimit: noise.bandlimit, aspect_ratio: noise.aspect_ratio,
            relief: 1.0, rock_shift: 0, land_density: 1.0, water_density: 1.0,
        };
        if self.resources.native.hooks(Point::MapProfile).is_empty() { return Ok(p); }
        self.invoke(Point::MapProfile, abi::MAP_PROFILE, std::ptr::from_mut(&mut p).cast(), [0.0; 4])?;
        if !(1..=MAX_MAP_TILES).contains(&usize::from(p.tiles)) || p.lakes > 1 || p.valleys > 1
            || !(1.0..=100.0).contains(&p.plains_percent) || !(1..=8).contains(&p.octaves)
            || ![p.persistence, p.aspect_ratio, p.bandlimit, p.relief].iter().all(|&v| v.is_finite() && v > 0.0)
            || !(-profile.peak()..=profile.peak()).contains(&p.rock_shift)
            || ![p.land_density, p.water_density].iter().all(|v| (0.0..=100.0).contains(v)) {
            return Err(lang::trf("sim.voxel_world.cluster_invalid_map_generation_parameter", &[format_args!("{}", self.biome)]));
        }
        Ok(p)
    }

    //水域和地层厚度在植被落点抽取前一次写回，禁止改动已经量化的高程。
    pub fn features(&self, p: TerrainProfile, elevations: &[i32], features: &mut [FeatureCell]) -> Result<Vec<u16>, String> {
        if self.resources.native.hooks(Point::MapFeatures).is_empty() { return Ok(Vec::new()); }
        let mut cells: Vec<_> = elevations.iter().zip(features.iter()).map(|(&elevation, feature)| MapCell {
            elevation,
            terrain: if elevation <= p.plains_max() { 0 } else if elevation <= p.foothills_max() { 1 } else { 2 },
            water: match feature { FeatureCell::WaterDeep => 2, FeatureCell::WaterShallow => 1, _ => 0 },
            thickness: u16::MAX,
        }).collect();
        let args = [FEAT_W as f64, (cells.len() / FEAT_W) as f64, FEATURE_BLOCK_SIZE as f64, MAP_TILE as f64];
        self.invoke(Point::MapFeatures, abi::MAP_CELLS, cells.as_mut_ptr().cast(), args)?;
        for (cell, feature) in cells.iter().zip(features) {
            *feature = match (cell.thickness, cell.water) {
                (0, 0) => FeatureCell::Void,
                (_, 0) => FeatureCell::None,
                (1.., 1) => FeatureCell::WaterShallow,
                (1.., 2) => FeatureCell::WaterDeep,
                _ => return Err(lang::trf("sim.voxel_world.cluster_water_body_empty_marking", &[format_args!("{}", self.biome)])),
            };
        }
        if cells.iter().all(|c| c.thickness == u16::MAX) { return Ok(Vec::new()); }
        Ok(cells.into_iter().map(|c| c.thickness).collect())
    }
}
