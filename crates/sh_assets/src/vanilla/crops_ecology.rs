use crate::i18n as lang;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::defs::{CropCatalog, ResourceCatalog, ResourceId};
use crate::error::AssetError;
use crate::i18n::resolve_text;
use crate::manifest::ModRegistry;
use crate::palette::{BiomeKind, Season};
use crate::vanilla::constants::parse_duration_hours;
use super::treasure::{LootTable, TableReader};
use super::weather::{Forecast, WeatherDef};
use crate::vfs::ModVfs;

//单个生态季节的名称、说明、时长、天气权重与起始天。
#[derive(Debug, Clone)]
pub struct BiomeSeasonConfig {
    pub season: Season,
    pub display_name: String,
    pub description: String,
    pub start_day: u32,
    pub duration_days: u32,
    pub forecast: Forecast,
}

//单个地形生态的完整参数（名称、初始季、四季时长与说明、生长/腐烂倍率、采矿掉落表）。
#[derive(Debug, Clone)]
pub struct BiomeEcologyConfig {
    pub id: String,
    pub biome: BiomeKind,
    pub display_name: String,
    pub description: String,
    pub default_starting_season: Season,
    pub growth_duration_multiplier: f32,
    pub weather: Vec<WeatherDef>,
    pub decay_multiplier: f32,
    pub seasons: [BiomeSeasonConfig; 4],
    pub mining_loot_by_kind: BTreeMap<String, LootTable>,
}

impl BiomeEcologyConfig {
    //按季节返回该生态对应的季节配置。
    pub fn season_config(&self, season: Season) -> &BiomeSeasonConfig {
        &self.seasons[season as usize]
    }
}

//开局及外来居民使用的属性点分配范围。
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct AttrDistribution {
    pub allocated_min: u8,
    pub allocated_max: u8,
    pub mind_min: u8,
    pub mind_max: u8,
    pub body_min: u8,
    pub body_max: u8,
    pub spirit_min: u8,
    pub spirit_max: u8,
}

impl Default for AttrDistribution {
    fn default() -> Self {
        Self {
            allocated_min: 5,
            allocated_max: 9,
            mind_min: 1,
            mind_max: 6,
            body_min: 1,
            body_max: 6,
            spirit_min: 1,
            spirit_max: 6,
        }
    }
}

//猎场种类的编号固定，显示顺序和捕兽者等级按王国定义读取。
#[derive(Debug, Clone, serde::Serialize)]
pub struct TrappingOption {
    pub ordinal: u32,
    pub level: u8,
    pub name: String,
    pub icon: String,
}

//单个派系的人口、宠物名库与起始物资配置。
#[derive(Debug, Clone)]
pub struct KingdomStartConfig {
    pub kingdom_idx: u8,
    pub kingdom_uri: String,
    pub display_name: String,
    pub description: String,
    pub quote: String,
    pub starting_talisman: Option<ResourceId>,
    pub starting_talisman_uri: String,
    pub starting_talisman_name: String,
    pub starting_talisman_icon: Option<String>,
    pub starting_resource: Option<ResourceId>,
    pub starting_resource_uri: String,
    pub starting_resource_name: String,
    pub starting_resource_icon: Option<String>,
    pub camp_standard_uri: String,
    pub attr_dist: AttrDistribution,
    pub initial_crops: BTreeSet<String>,
    pub male_names: Vec<String>,
    pub female_names: Vec<String>,
    pub surnames: Vec<String>,
    pub pet_names: BTreeMap<String, Vec<String>>,
    pub trapping_options: Vec<TrappingOption>,
    pub town_pieces: [Vec<String>; 3],
    pub hostile_to_animals: bool,
    pub preferred_skin_indices: Vec<u8>,
}

//单个物资包（Loadout）物品定义。
#[derive(Debug, Clone)]
pub struct LoadoutEntryDef {
    pub resource: Option<ResourceId>,
    pub uri: String,
    pub icon_path: Option<String>,
    pub gold: u32,
    pub amount: usize,
    pub display_name: String,
}

//单个派系开局物资包定义（含说明、提示、印章与插图）。
#[derive(Debug, Clone)]
pub struct LoadoutPackDef {
    pub key: String,
    pub display_name: String,
    pub description: String,
    pub tooltip: String,
    pub seal_image: Option<String>,
    pub splash_image: Option<String>,
    pub items: Vec<LoadoutEntryDef>,
}

impl LoadoutPackDef {
    //统计该物资包提供的开局金币总量。
    pub fn starting_gold(&self) -> u32 {
        self.items.iter().map(|e| e.gold).sum()
    }
}

//牧场动物、饲料和地面食物各自提供对应的数据。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PastureAnimalDef {
    pub uri: String,
    #[serde(skip)]
    pub display_name: String,
    pub min_population: u32,
    pub max_population: Option<u32>,
    pub level_requirement: u8,
    pub products: Option<super::animal_products::PastureProducts>,
    pub max_per_100_sq: f32,
    pub base_repro_hours: f32,
    pub min_repro_hours: f32,
    pub feed_resource: Option<ResourceId>,
    #[serde(skip)]
    pub feed_model: String,
    pub feed_servings: u8,
    pub calorie_gain: f32,
    pub eat_loops: u8,
    pub stages: super::pasture::Stages,
}

//生态、农牧、矿脉与三派系开局完整参数表
#[derive(Debug, Clone)]
pub struct EcologyCatalog {
    pub biomes: Vec<BiomeEcologyConfig>,
    pub kingdoms: [KingdomStartConfig; 3],
    pub loadouts_by_kingdom: [Vec<LoadoutPackDef>; 3],
    pub pasture_animals: Vec<PastureAnimalDef>,
    pub pasture_indices: Vec<usize>,
}

impl EcologyCatalog {
    //饲料堆按字节同步，加载时拒绝越界和无效周期。
    pub(super) fn validate_animal_zones(&self, social: &super::social::SocialRules) -> crate::error::Result<()> {
        for def in &self.pasture_animals {
            def.stages.validate_social(&def.uri, social)?;
            if def.min_population == 0 {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.pasture_nm_population_must_positive", &[format_args!("{}", def.uri)])));
            }
            if def.max_population.is_some_and(|n| n < def.min_population) {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.pasture_max_population_less_than", &[format_args!("{}", def.uri)])));
            }
            if [def.max_per_100_sq, def.base_repro_hours, def.min_repro_hours, def.calorie_gain]
                .iter().any(|v| !v.is_finite() || *v <= 0.0) || def.feed_servings == 0 || def.eat_loops == 0
            {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.pasture_invalid_density_fertility_cycle", &[format_args!("{}", def.uri)])));
            }
        }
        Ok(())
    }

    //缺少实物会导致名册承诺的材料、食物或职业信物无法发放。
    pub(super) fn validate_loadouts(&self) -> crate::error::Result<()> {
        for kingdom in &self.kingdoms {
            let name = &kingdom.kingdom_uri;
            if kingdom.starting_talisman.is_none() || kingdom.starting_resource.is_none() {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.t_decipher_opening_token_base", &[format_args!("{name}"),
                    format_args!("{}", kingdom.starting_talisman_uri),
                    format_args!("{}", kingdom.starting_resource_uri)])));
            }
        }
        Ok(())
    }

    //客户端和独立服务端在加载阶段解析各群系的采矿、牧场和生长规则。
    pub(super) fn load(reader: &TableReader<'_>, crops: &CropCatalog) -> crate::error::Result<Self> {
        let (vfs, registry, resources) = (reader.vfs, reader.registry, reader.resources);
        let biomes = resources.biomes.iter().map(|b| load_biome_config(reader, b.kind, &b.ecology))
            .collect::<crate::error::Result<Vec<_>>>()?;

        let initial_crops_doc = registry.load_merged_json(vfs, "stonehearth:farmer:initial_crops").ok();
        let start = |index, kingdom| load_kingdom_start(vfs, registry, resources, crops, initial_crops_doc.as_ref(), index, kingdom);
        let (ascendancy, base) = start(0, "stonehearth:kingdoms:ascendancy")?;
        let (rayyas, desert) = start(1, "rayyas_children:kingdoms:rayyas_children")?;
        let (alliance, north) = start(2, "northern_alliance:kingdoms:northern_alliance")?;
        let kingdoms = [ascendancy, rayyas, alliance];
        let loadouts_by_kingdom = [base, desert, north];

        let pasture_animals = load_pasture_animals(reader)?;
        let index = |uri: &str| pasture_animals.iter().position(|d| d.uri == uri)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_shortage_livestock_rangelands", &[format_args!("{uri}")])));
        //与存档中的 LivestockKind 顺序一致，模拟与绘制时直接按编号访问。
        let mut pasture_indices = vec![index("stonehearth:sheep")?, index("stonehearth:poyo")?, index("stonehearth:rabbit")?];
        //牧场配置的 99 已用作屠宰命令，其余物种按 URI 排序。
        if pasture_animals.len() > 99 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.total_number_pasture_animals_cannot").into()));
        }
        for i in 0..pasture_animals.len() {
            if !pasture_indices.contains(&i) { pasture_indices.push(i); }
        }

        Ok(Self {
            biomes,
            kingdoms,
            loadouts_by_kingdom,
            pasture_animals,
            pasture_indices,
        })
    }

    pub fn biome(&self, kind: BiomeKind) -> &BiomeEcologyConfig {
        &self.biomes[kind.slot as usize]
    }
}

fn parse_season_key(s: &str) -> Season {
    match s.to_ascii_lowercase().as_str() {
        "spring" => Season::Spring,
        "summer" => Season::Summer,
        "autumn" | "fall" => Season::Autumn,
        _ => Season::Winter,
    }
}

//编译群系的季节、天气和采矿表。
fn load_biome_config(
    reader: &TableReader<'_>,
    biome: BiomeKind,
    uri: &str,
) -> crate::error::Result<BiomeEcologyConfig> {
    let (vfs, registry) = (reader.vfs, reader.registry);
    let doc = registry.load_merged_json(vfs, uri)?;
    let display_name = doc
        .get("display_name")
        .and_then(|v| v.as_str())
        .map(resolve_text)
        .unwrap_or_else(|| biome.label().to_string());
    let description = doc
        .get("description")
        .and_then(|v| v.as_str())
        .map(resolve_text)
        .unwrap_or_else(|| biome.description().to_string());
    let default_starting_season = doc
        .get("default_starting_season")
        .and_then(|v| v.as_str())
        .map(parse_season_key)
        .unwrap_or_else(|| biome.default_season());
    let growth_duration_multiplier = match doc.get("growth_duration_multiplier") {
        Some(value) => value.as_f64().map(|v| v as f32).filter(|v| *v > 0.0 && v.is_finite())
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.growth_time_multiplier_effective", &[format_args!("{uri}"), format_args!("{value}")])))?,
        None => 1.0,
    };
    let decay_multiplier = doc
        .get("decay_multiplier")
        .and_then(|v| v.as_f64())
        .unwrap_or(1.0) as f32;

    let weather = WeatherDef::load_all(vfs, registry, &doc["seasons"])?;
    let mut starts = [0, 0, 0, 0, 84];
    for season in [Season::Spring, Season::Summer, Season::Autumn, Season::Winter] {
        starts[season as usize] = doc["seasons"][season.key()]["start_day"].as_u64()
            .filter(|&day| day < 84)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_start_date_invalid", &[format_args!("{uri}"), format_args!("{}", season.key())])))? as u32;
    }
    if starts[0] != 0 || starts.windows(2).any(|p| p[0] >= p[1]) {
        return Err(AssetError::Definition(lang::trf("assets.vanilla.four_seasons_scheduled_order_day", &[format_args!("{uri}")])));
    }
    let read_season = |season: Season| -> crate::error::Result<BiomeSeasonConfig> {
        let s_obj = doc.pointer(&format!("/seasons/{}", season.key()));
        let start_day = starts[season as usize];
        let duration_days = starts[season as usize + 1] - start_day;
        let s_name = s_obj
            .and_then(|v| v.get("display_name"))
            .and_then(|v| v.as_str())
            .map(resolve_text)
            .filter(|s| !s.is_empty() && !s.starts_with("i18n("))
            .unwrap_or_else(|| lang::trf("assets.vanilla.season", &[format_args!("{}", season.label())]));
        let s_desc = s_obj
            .and_then(|v| v.get("description"))
            .and_then(|v| v.as_str())
            .map(resolve_text)
            .filter(|s| !s.starts_with("i18n("))
            .unwrap_or_default();
        let forecast = Forecast::read(&doc["seasons"][season.key()]["weather"], &format!("{uri} {}", season.key()), &weather, duration_days)?;
        Ok(BiomeSeasonConfig {
            season,
            display_name: s_name,
            description: s_desc,
            start_day,
            duration_days,
            forecast,
        })
    };
    let seasons = [
        read_season(Season::Spring)?, read_season(Season::Summer)?,
        read_season(Season::Autumn)?, read_season(Season::Winter)?,
    ];

    //沙漠和极地在基础表上覆盖部分矿物权重，合并后保留完整的抽取组与数量。
    let loot_uri = registry.resolve_uri(doc["mining_loot_table"].as_str()
        .unwrap_or("stonehearth:mining:base_loot_table"), uri)?;
    let loot = registry.load_merged_json(vfs, &loot_uri)?;
    let blocks = loot["mineable_blocks"].as_object()
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_mineable_blocks", &[format_args!("{loot_uri}")])))?;
    let mut mining_loot_by_kind = BTreeMap::new();
    for (kind, table) in blocks {
        mining_loot_by_kind.insert(kind.clone(), reader.read(&format!("{loot_uri}.{kind}"), table)?);
    }

    Ok(BiomeEcologyConfig {
        id: reader.resources.biomes[biome.slot as usize].id.clone(),
        biome,
        weather,
        display_name,
        description,
        default_starting_season,
        growth_duration_multiplier,
        decay_multiplier,
        seasons,
        mining_loot_by_kind,
    })
}

//按王国的猎场索引读取合并后的图标、名称、展示顺序和职业要求。
fn trapping_options(vfs: &ModVfs, registry: &ModRegistry, doc: &Value, kingdom: &str)
    -> crate::error::Result<Vec<TrappingOption>>
{
    let uri = doc["trappable_animals"].as_str()
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_index_hunting_grounds", &[format_args!("{kingdom}")])))?;
    let catalog = registry.load_merged_json(vfs, uri)?;
    let grounds = registry.load_merged_json(vfs, super::trapping::GROUNDS)?;
    let extra = &grounds["components"]["stonehearth:trapping_grounds"]["trappable_animals"];
    let read = |key: &str| -> crate::error::Result<TrappingOption> {
        let row = extra.get(key).unwrap_or(&catalog["trappable_animals"][key]);
        let invalid = |field: &str| AssetError::Definition(lang::trf("assets.vanilla.s_invalid", &[format_args!("{uri}"), format_args!("{key}"), format_args!("{field}")]));
        Ok(TrappingOption {
            ordinal: row["ordinal"].as_u64().and_then(|v| u32::try_from(v).ok()).ok_or_else(|| invalid("ordinal"))?,
            level: row["level_requirement"].as_u64().and_then(|v| u8::try_from(v).ok())
                .ok_or_else(|| invalid("level_requirement"))?,
            name: resolve_text(row["name"].as_str().ok_or_else(|| invalid("name"))?),
            icon: row["icon"].as_str().ok_or_else(|| invalid("icon"))?.trim_start_matches('/').to_owned(),
        })
    };
    super::trapping::TARGETS.iter().take_while(|&&key| matches!(key, "critters" | "bugs") || extra.get(key).is_some())
        .map(|&key| read(key)).collect()
}

//从同一份王国人口定义生成开局配置和驯养规则。
fn load_kingdom_start(
    vfs: &ModVfs,
    registry: &ModRegistry,
    resources: &ResourceCatalog,
    crops: &CropCatalog,
    initial_crops_doc: Option<&Value>,
    kingdom_idx: u8,
    kingdom_uri: &str,
) -> crate::error::Result<(KingdomStartConfig, Vec<LoadoutPackDef>)> {
    let doc = registry.load_merged_json(vfs, kingdom_uri)?;
    //未声明专属物资表的王国沿用公共表。继承、替换与移除均由清单合并一次完成。
    let loadouts = match doc.get("loadouts") {
        None => "stonehearth:loadouts",
        Some(value) => value.as_str().filter(|s| !s.trim().is_empty()).ok_or_else(||
            AssetError::Definition(lang::trf("assets.vanilla.list_must_valid", &[format_args!("{kingdom_uri}")])))?,
    };
    let packs = load_loadouts(vfs, registry, resources, loadouts)?;
    let pet_names: BTreeMap<String, Vec<String>> = serde_json::from_value(doc["pet_names"].clone())
        .map_err(|e| AssetError::Definition(lang::trf("assets.vanilla.pet_library_invalid", &[format_args!("{kingdom_uri}"), format_args!("{e}")])))?;
    if pet_names.get("default").is_none_or(Vec::is_empty)
        || pet_names.values().flatten().any(|name| name.trim().is_empty()) {
        return Err(AssetError::Definition(lang::trf("assets.vanilla.missing_default_pet_name_blank", &[format_args!("{kingdom_uri}")])));
    }
    let display_name = doc
        .get("display_name")
        .and_then(|v| v.as_str())
        .map(resolve_text)
        .unwrap_or_default();
    let description = doc
        .get("description")
        .and_then(|v| v.as_str())
        .map(resolve_text)
        .unwrap_or_default();
    let quote = doc
        .get("quote")
        .and_then(|v| v.as_str())
        .map(resolve_text)
        .unwrap_or_default();
    let starting_talisman_uri = doc
        .get("starting_talisman")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let starting_talisman = if starting_talisman_uri.is_empty() {
        None
    } else {
        resources.find(&starting_talisman_uri)
    };
    let starting_talisman_name = starting_talisman
        .map(|rid| resources.get(rid).display_name.clone())
        .unwrap_or_default();
    let starting_talisman_icon = starting_talisman
        .and_then(|rid| resources.get(rid).icon_path.clone());

    let starting_resource_uri = doc
        .get("starting_resource")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let starting_resource = if starting_resource_uri.is_empty() {
        None
    } else {
        resources.find(&starting_resource_uri)
    };
    let starting_resource_name = starting_resource
        .map(|rid| resources.get(rid).display_name.clone())
        .unwrap_or_default();
    let starting_resource_icon = starting_resource
        .and_then(|rid| resources.get(rid).icon_path.clone());

    let mut initial_crops = BTreeSet::new();
    if let Some(list) = initial_crops_doc.and_then(|ic| ic.pointer(&format!("/crops_by_kingdom/{kingdom_uri}"))) {
        crate::defs::collect_initial_crops(list, &mut initial_crops);
    }
    if initial_crops.is_empty() {
        for c in &crops.items {
            if c.is_initial_default {
                initial_crops.insert(c.key.clone());
            }
        }
    }

    let male_names = doc
        .pointer("/roles/default/male/given_names")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let female_names = doc
        .pointer("/roles/default/female/given_names")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let surnames = doc
        .pointer("/roles/default/surnames")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let hostile_to_animals = doc
        .pointer("/amenity_to/animals")
        .and_then(|v| v.as_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("hostile"));
    let mut preferred_skin_indices: Vec<u8> = doc
        .pointer("/roles/default/male/uri")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str())
                .map(|uri_s| {
                    if uri_s.contains("male_3") {
                        2u8
                    } else if uri_s.contains("male_2") {
                        1u8
                    } else {
                        0u8
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    if preferred_skin_indices.is_empty() {
        preferred_skin_indices = vec![0, 1, 2];
    }

    let camp_standard_uri = doc
        .get("camp_standard")
        .and_then(|v| v.as_str())
        .unwrap_or("stonehearth:camp_standard")
        .to_string();
    let mut attr_dist = AttrDistribution::default();
    if let Some(ad) = doc.pointer("/roles/default/attribute_distribution") {
        if let Some(v) = ad.pointer("/allocated_points/min").and_then(|x| x.as_u64()) { attr_dist.allocated_min = v as u8; }
        if let Some(v) = ad.pointer("/allocated_points/max").and_then(|x| x.as_u64()) { attr_dist.allocated_max = v as u8; }
        if let Some(v) = ad.pointer("/point_limits/mind/min").and_then(|x| x.as_u64()) { attr_dist.mind_min = v as u8; }
        if let Some(v) = ad.pointer("/point_limits/mind/max").and_then(|x| x.as_u64()) { attr_dist.mind_max = v as u8; }
        if let Some(v) = ad.pointer("/point_limits/body/min").and_then(|x| x.as_u64()) { attr_dist.body_min = v as u8; }
        if let Some(v) = ad.pointer("/point_limits/body/max").and_then(|x| x.as_u64()) { attr_dist.body_max = v as u8; }
        if let Some(v) = ad.pointer("/point_limits/spirit/min").and_then(|x| x.as_u64()) { attr_dist.spirit_min = v as u8; }
        if let Some(v) = ad.pointer("/point_limits/spirit/max").and_then(|x| x.as_u64()) { attr_dist.spirit_max = v as u8; }
    }

    let town_pieces = ["optional_prefix", "town_name", "suffix"].map(|part| {
        doc["town_pieces"][part].as_array().into_iter().flatten()
            .filter_map(Value::as_str).map(str::to_owned).collect()
    });
    let kingdom = KingdomStartConfig {
        town_pieces,
        pet_names,
        trapping_options: trapping_options(vfs, registry, &doc, kingdom_uri)?,
        kingdom_idx,
        kingdom_uri: kingdom_uri.to_string(),
        display_name,
        description,
        quote,
        starting_talisman,
        starting_talisman_uri,
        starting_talisman_name,
        starting_talisman_icon,
        starting_resource,
        starting_resource_uri,
        starting_resource_name,
        starting_resource_icon,
        camp_standard_uri,
        attr_dist,
        initial_crops,
        male_names,
        female_names,
        surnames,
        hostile_to_animals,
        preferred_skin_indices,
    };
    Ok((kingdom, packs))
}

//按文字与图像的声明来源解析开局物资，客户端与服务端使用同一组物品编号。
pub(super) fn load_loadouts(
    vfs: &ModVfs,
    registry: &ModRegistry,
    resources: &ResourceCatalog,
    uri: &str,
) -> crate::error::Result<Vec<LoadoutPackDef>> {
    let doc = registry.load_merged_json(vfs, uri)?;
    let map = doc.get("loadouts").and_then(Value::as_object)
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_start_up_material_tables", &[format_args!("{uri}")])))?;
    if map.is_empty() {
        return Err(AssetError::Definition(lang::trf("assets.vanilla.lack_start_up_kits", &[format_args!("{uri}")])));
    }
    let mut packs: Vec<(i32, LoadoutPackDef)> = Vec::new();
    for (key, val) in map {
        let ord = (val.get("ordinal").and_then(|v| v.as_f64()).unwrap_or(10.0) * 100.0) as i32;
        let display_name = val
            .get("display_name")
            .and_then(|v| v.as_str())
            .map(resolve_text)
            .unwrap_or_else(|| key.clone());
        let description = val
            .get("description")
            .and_then(|v| v.as_str())
            .map(resolve_text)
            .unwrap_or_default();
        let tooltip = val
            .get("tooltip")
            .and_then(|v| v.as_str())
            .map(resolve_text)
            .filter(|s| !s.starts_with("i18n("))
            .unwrap_or_default();
        let seal_image = val
            .get("seal")
            .and_then(|v| v.as_str())
            .and_then(|s| registry.resolve_uri(s, uri).ok())
            .filter(|p| vfs.contains_file(p));
        let splash_image = val
            .get("splash")
            .and_then(|v| v.as_str())
            .and_then(|s| registry.resolve_uri(s, uri).ok())
            .filter(|p| vfs.contains_file(p));
        let mut items = Vec::new();
        if let Some(content) = val.get("content").and_then(|v| v.as_object()) {
            let mut c_list: Vec<(i32, &String, &Value)> = content
                .iter()
                .filter(|(ck, cv)| ck.as_str() != "mixintypes" && cv.is_object())
                .map(|(ck, cv)| ((cv.get("ordinal").and_then(|x| x.as_f64()).unwrap_or(99.0) * 100.0) as i32, ck, cv))
                .collect();
            c_list.sort_by_key(|x| x.0);
            for (_, ck, cv) in c_list {
                let typ = cv.get("type").and_then(|v| v.as_str()).unwrap_or("entity");
                let amount = cv.get("amount").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
                let item_uri = cv.get("uri").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let res_id = if typ != "gold" && !item_uri.is_empty() {
                    Some(resources.find(&item_uri).ok_or_else(|| {
                        AssetError::Definition(lang::trf("assets.vanilla.material_kit_missing_items",
                            &[format_args!("{uri}"), format_args!("{key}"), format_args!("{item_uri}")]))
                    })?)
                } else {
                    None
                };
                let item_name = cv.get("display_name").and_then(Value::as_str).map(resolve_text)
                    .or_else(|| res_id.map(|id| resources.get(id).display_name.clone())).unwrap_or_else(|| ck.clone());
                let icon_path = cv
                    .get("icon")
                    .and_then(|v| v.as_str())
                    .and_then(|s| registry.resolve_uri(s, uri).ok())
                    .filter(|p| vfs.contains_file(p))
                    .or_else(|| res_id.and_then(|rid| resources.get(rid).icon_path.clone()));
                if typ == "gold" {
                    if amount == 0 { continue; }
                    items.push(LoadoutEntryDef {
                        resource: None,
                        uri: item_uri,
                        icon_path,
                        gold: amount as u32,
                        amount: 1,
                        display_name: item_name,
                    });
                } else if !item_uri.is_empty() {
                    items.push(LoadoutEntryDef {
                        resource: res_id,
                        uri: item_uri,
                        icon_path,
                        gold: 0,
                        amount,
                        display_name: item_name,
                    });
                }
            }
        }
        packs.push((
            ord,
            LoadoutPackDef {
                key: key.clone(),
                display_name,
                description,
                tooltip,
                seal_image,
                splash_image,
                items,
            },
        ));
    }
    packs.sort_by_key(|x| x.0);
    Ok(packs.into_iter().map(|x| x.1).collect())
}

//牧场巡查周期与物种定义来自同一份合并文档。
pub(crate) const PASTURE_DEFINITION: &str = "stonehearth/jobs/shepherd/shepherd_pasture/shepherd_pasture.json";

//饲料袋与散落的饲料堆是两个实体，只有放到牧场后才按份数消耗。
fn load_pasture_animals(reader: &TableReader<'_>) -> crate::error::Result<Vec<PastureAnimalDef>> {
    let (vfs, registry, resources) = (reader.vfs, reader.registry, reader.resources);
    let doc = registry.load_merged_json(vfs, PASTURE_DEFINITION)?;
    //沙漠清单只决定该地形下的外观，不能让覆盖泄漏到其他世界。
    let desert = registry.load_merged_json(vfs, "stonehearth/data/biome/desert/manifest.json")?;
    let map = doc.pointer("/components/stonehearth:shepherd_pasture/pasture_data")
        .and_then(Value::as_object)
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_definition_range_animals", &[format_args!("{PASTURE_DEFINITION}")])))?;
    let mut out = Vec::with_capacity(map.len());
    for (uri, val) in map {
        let invalid = |field: &str| AssetError::Definition(lang::trf("assets.vanilla.pasture_s_invalid", &[format_args!("{uri}"), format_args!("{field}")]));
        let duration = |key: &str| val[key].as_str().and_then(parse_duration_hours).ok_or_else(|| invalid(key));
        let feed = val["feed_uri"].as_str().ok_or_else(|| invalid("feed_uri"))?;
        let ground = format!("{feed}:ground");
        let feed_doc = registry.load_merged_json(vfs, &ground)?;
        let data = &feed_doc["entity_data"]["stonehearth:animal_feed"];
        let feed_model = super::items::extract_qb_path(vfs, registry, &feed_doc, &ground)
            .ok_or_else(|| invalid(lang::tr("assets.vanilla.feed_model")))?;
        let feed_servings = feed_doc["components"]["stonehearth:stacks"]["max_stacks"].as_u64()
            .and_then(|n| u8::try_from(n).ok()).ok_or_else(|| invalid("max_stacks"))?;
        let eat_loops = data["effect_loops"].as_u64().and_then(|n| u8::try_from(n).ok())
            .ok_or_else(|| invalid("effect_loops"))?;
        let stages = super::pasture::Stages::load(vfs, registry, uri, val["reproduction_uri"].as_str(), &desert["overrides"])?;
        out.push(PastureAnimalDef {
            uri: uri.clone(),
            products: val.get("sh_core:animal_products")
                .map(|row| super::animal_products::PastureProducts::read(reader, uri, row)).transpose()?,
            display_name: val["name"].as_str().map(resolve_text).unwrap_or_else(|| uri.clone()),
            min_population: val["min_population"].as_u64().and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| invalid("min_population"))?,
            max_population: val.get("max_population").map(|n| n.as_u64()
                .and_then(|v| u32::try_from(v).ok()).ok_or_else(|| invalid("max_population"))).transpose()?,
            level_requirement: val.get("level_requirement").map(|n| n.as_u64()
                .and_then(|v| u8::try_from(v).ok()).ok_or_else(|| invalid("level_requirement"))).transpose()?.unwrap_or(0),
            max_per_100_sq: val["max_num_per_10_square_unit"].as_f64()
                .ok_or_else(|| invalid("max_num_per_10_square_unit"))? as f32,
            base_repro_hours: duration("base_reproduction_period")?,
            min_repro_hours: duration("min_reproduction_period")?,
            feed_resource: resources.find(feed),
            feed_model,
            feed_servings,
            calorie_gain: data["calorie_gain"].as_f64().ok_or_else(|| invalid("calorie_gain"))? as f32,
            eat_loops,
            stages,
        });
    }
    out.sort_by(|a, b| a.uri.cmp(&b.uri));
    Ok(out)
}
