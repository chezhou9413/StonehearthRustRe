use crate::i18n as lang;
use std::{collections::{BTreeMap, HashMap}, sync::Arc};
use serde_json::Value;
use crate::error::{AssetError, Result};
use crate::{qb::{QbModel, parse_qb}, vfs::ModVfs};

mod scenarios;
pub use scenarios::{Habitat, Landmark, ScenarioCategory, ScenarioKind};

mod minerals;
pub use minerals::{Mineral, MINERAL_SLOTS};

mod entities;
mod growth;
mod vines;
pub use vines::{Vine, VineFaces};
pub mod vegetation;
pub use entities::{LandmarkEntity, LandmarkFlora, LandmarkSpawn, Ruin};
pub use growth::GrowthStep;

//矿床的占地、分支与主矿体范围。
#[derive(Debug, Clone, serde::Serialize)]
pub struct OreDeposit {
    pub kind: String,
    pub biomes: Vec<String>,
    pub size: [u32; 2],
    pub weight: f64,
    pub count: [u32; 2],
    pub length: [u32; 2],
    pub radius: i32,
    pub lode: [u32; 2],
}

impl OreDeposit {
    //加载时校验矿脉、主矿体与矿床尺寸，生成区块时直接使用数值。
    fn read(doc: &Value, biomes: Vec<String>, file: &str) -> Result<Self> {
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.mineral_deposits_s_invalid", &[format_args!("{file}"), format_args!("{key}")]));
        let number = |obj: &Value, key: &str| obj[key].as_u64()
            .and_then(|n| u32::try_from(n).ok()).filter(|&n| n <= i32::MAX as u32).ok_or_else(|| invalid(key));
        let data = &doc["data"];
        let range = |key: &str| {
            let lo = number(data, &format!("{key}_min"))?;
            let hi = number(data, &format!("{key}_max"))?;
            if lo > hi { return Err(invalid(key)); }
            Ok([lo, hi])
        };
        let size = [number(&doc["size"], "width")?, number(&doc["size"], "length")?];
        if size.contains(&0) { return Err(invalid("size")); }
        let length = range("vein_length")?;
        if length[0] == 0 { return Err(invalid("vein_length")); }
        Ok(Self {
            kind: doc["kind"].as_str().ok_or_else(|| invalid("kind"))?.into(),
            weight: doc["weight"].as_f64().filter(|&w| w >= 0.0).ok_or_else(|| invalid("weight"))?,
            biomes, size, length, count: range("num_veins")?, radius: number(data, "vein_radius")? as i32,
            lode: range("mother_lode_radius")?,
        })
    }
}


//只保留刷子的引用，选址成功后才从本机挂载包解码。
#[derive(Clone)]
pub struct Landmarks {
    vfs: Arc<ModVfs>,
    pub terrain_tags: HashMap<[u8; 3], String>,
    tag_colors: HashMap<String, [u8; 3]>,
    pub entities: BTreeMap<[u8; 3], LandmarkEntity>,
    pub(crate) local_colors: std::collections::BTreeSet<[u8; 3]>,
    pub(crate) palettes: BTreeMap<String, BTreeMap<[u8; 3], [u8; 3]>>,
    pub flora: Vec<LandmarkFlora>,
    pub aquatic_roe: Vec<u16>,
    pub vines: BTreeMap<u16, VineFaces>,
    pub stumps: BTreeMap<String, u16>,
    pub gathering: BTreeMap<String, u16>,
    pub foraging_spots: std::collections::BTreeSet<u16>,
    pub saplings: BTreeMap<crate::defs::ResourceId, u16>,
    pub entries: Vec<Landmark>,
    pub categories: Vec<ScenarioCategory>,
    pub ores: Vec<OreDeposit>,
    pub minerals: Vec<Mineral>,
    pub ore_density: f64,
}

impl std::fmt::Debug for Landmarks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Landmarks").field("entries", &self.entries.len()).finish()
    }
}

impl Landmarks {
    //地表地标、巢群与地下矿床共用场景索引。
    pub(super) fn load(vfs: &Arc<ModVfs>, reader: &super::treasure::TableReader<'_>) -> Result<Self> {
        let registry = reader.registry;
        let index = "stonehearth/scenarios/scenario_index.json";
        let doc = registry.load_merged_json(vfs, index)?;
        let scenarios = doc.pointer("/static/scenarios").and_then(Value::as_array)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_static_scene_list", &[format_args!("{index}")])))?;
        let density = |key: &str| doc["static"]["categories"][key]["density"].as_f64()
            .filter(|&n| n >= 0.0).map(|n| n / 100.0)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_density_invalid", &[format_args!("{index}"), format_args!("{key}")])));
        let mut out = Self {
            vfs: Arc::clone(vfs), terrain_tags: HashMap::new(), tag_colors: HashMap::new(), entities: BTreeMap::new(),
            aquatic_roe: Vec::new(), vines: BTreeMap::new(), gathering: BTreeMap::new(), foraging_spots: Default::default(),
            stumps: BTreeMap::new(),
            local_colors: Default::default(), palettes: BTreeMap::new(), flora: Vec::new(), saplings: BTreeMap::new(), entries: Vec::new(),
            categories: ScenarioCategory::read(&doc["static"]["categories"])?,
            ores: Vec::new(), ore_density: density("ore")?,
            minerals: Mineral::load(reader)?,
        };
        let blocks = registry.load_merged_json(vfs, "stonehearth:landmark_blocks")?;
        let color = |s: &str| {
            let v = u32::from_str_radix(s.strip_prefix('#')?, 16).ok()?;
            Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
        };
        if let Some(table) = blocks.as_object() {
            let mut markers = BTreeMap::new();
            for (key, entry) in table {
                let Some(c) = color(key) else { continue };
                if let Some(tag) = entry["terrain_tag"].as_str() {
                    out.terrain_tags.insert(c, tag.into());
                    out.tag_colors.entry(tag.to_owned()).or_insert(c);
                } else if entry.get("loot_bag").is_some() {
                    markers.insert(c, entry);
                }
            }
            //先按颜色排序，避免 JSON 对象的键顺序改变已保存的物种编号。
            for (color, entry) in markers {
                let spec = LandmarkEntity::read(entry, reader, &mut out.flora)?;
                out.entities.insert(color, spec);
            }
        }
        for key in ["color_water", "color_water_lowered", "color_mimic_tag"] {
            if let Some(c) = blocks[key].as_str().and_then(color) { out.terrain_tags.insert(c, key.into()); }
        }
        //同一颜色在不同画刷里可以代表不同树种。把独立色表编成互不冲突的标记编号。
        let mut palettes = BTreeMap::<String, Vec<&str>>::new();
        for item in &reader.resources.items {
            let Some(super::geomancy::Geomancy::Landmark { brush, .. }) = &item.meta.geomancy else { continue };
            if item.uri.starts_with("stonehearth:") { continue; }
            let doc = registry.load_merged_json(vfs, &item.uri)?;
            if let Some(key) = doc.pointer("/components/stonehearth:landmark/landmark/landmark_block_types")
                .and_then(Value::as_str).filter(|key| *key != "stonehearth:landmark_blocks") {
                palettes.entry(key.to_owned()).or_default().push(brush);
            }
        }
        let mut next = 0u32;
        for (key, brushes) in palettes {
            let table: BTreeMap<String, Value> = registry.definition(vfs, &key)?;
            let mut remap = BTreeMap::new();
            for (name, entry) in table {
                let Some(rgb) = color(&name) else { continue };
                let id = loop {
                    if next > 0xff_ffff { return Err(AssetError::Definition(lang::trf("assets.vanilla.over_top_top_colour_table", &[format_args!("{key}")]))); }
                    let [_, r, g, b] = next.to_be_bytes();
                    next += 1;
                    if !out.entities.contains_key(&[r,g,b]) && !out.terrain_tags.contains_key(&[r,g,b]) { break [r,g,b]; }
                };
                if let Some(tag) = entry["terrain_tag"].as_str() {
                    out.terrain_tags.insert(id, tag.into());
                } else if entry.get("loot_bag").is_some() {
                    out.entities.insert(id, LandmarkEntity::read(&entry, reader, &mut out.flora)?);
                } else { continue; }
                out.local_colors.insert(id);
                remap.insert(rgb, id);
            }
            for brush in brushes { out.palettes.insert(brush.to_owned(), remap.clone()); }
        }
        for link in scenarios.iter().filter_map(Value::as_str) {
            let file = registry.resolve_uri(link, index)?;
            let d = registry.load_merged_json(vfs, &file)?;
            if d["category"] == "ore" {
                if d["habitat_types"].as_array().is_some_and(|h| h.iter().any(|v| v == "mountains")) {
                    let biomes = d["biomes"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
                    out.ores.push(OreDeposit::read(&d, biomes, &file)?);
                }
            } else {
                let scenario = Landmark::read(&d, &file, reader, &out.categories, &mut out.flora)?;
                out.entries.push(scenario);
            }
        }
        if let Some(g) = &reader.resources.activities.gathering {
            let spots = std::iter::once(&g.default).chain(g.regions.values().flat_map(|s| s.values()));
            for uri in g.nodes.iter().chain(spots.map(|s| &s.uri)) {
                if out.gathering.contains_key(uri) { continue; }
                let spot = !g.nodes.contains(uri);
                let mut doc = registry.load_merged_json(vfs, uri)?;
                //觅食点只显示任务图标，不需要地面实体模型。
                if spot && doc["components"]["model_variants"].is_null() {
                    doc["components"]["model_variants"] = serde_json::json!({});
                }
                let invalid = || AssetError::Definition(lang::trf("assets.vanilla.s_effective_ground_collection", &[format_args!("{uri}")]));
                let mut flora = LandmarkFlora::read(uri, &doc, reader)
                    .filter(|s| s.harvestable && (s.node.harvest.is_some() || s.node.loot.is_some()))
                    .ok_or_else(invalid)?;
                let id = u16::try_from(out.flora.len()).map_err(|_| invalid())?;
                if spot || doc["components"]["region_collision_shape"]["region_collision_type"] == "none" {
                    flora.collision = [None; 4];
                }
                if spot { out.foraging_spots.insert(id); }
                out.gathering.insert(uri.clone(), id);
                out.flora.push(flora);
            }
        }
        //地图生态表可以引用没有出现在地表植被表里的矿晶与洞穴植物。
        for entry in &reader.resources.modifiers.map_ecology {
            if entry.kind != crate::modifiers::habitats::Kind::Plant || out.flora.iter().any(|f| f.node.uri == entry.uri) {
                continue;
            }
            let doc = registry.load_merged_json(vfs, &entry.uri)?;
            let plant = LandmarkFlora::read(&entry.uri, &doc, reader)
                .ok_or_else(|| AssetError::Definition(format!("地图生态植株 {} 没有可用模型或采集定义", entry.uri)))?;
            out.flora.push(plant);
        }
        //受精卵沿用采集点的掉落、预约和采集动画，孵化由水生物种控制。
        for species in &reader.resources.activities.aquatic {
            let doc = registry.load_merged_json(vfs, &species.roe)?;
            let invalid = || AssetError::Definition(lang::trf("assets.vanilla.s_valid_underwater_collection", &[format_args!("{}", species.roe)]));
            let mut flora = LandmarkFlora::read(&species.roe, &doc, reader)
                .filter(|s| s.harvestable && doc["components"]["region_collision_shape"]["region_collision_type"] == "none")
                .ok_or_else(invalid)?;
            flora.collision = [None; 4];
            out.aquatic_roe.push(u16::try_from(out.flora.len()).map_err(|_| invalid())?);
            out.flora.push(flora);
        }
        Ok(out)
    }

    //按需打开当前落点使用的本地刷子。
    pub fn brush(&self, path: &str) -> crate::error::Result<QbModel> {
        parse_qb(path, &self.vfs.read_bytes(path)?)
    }

    // Brushes store palette/terrain marker colors; map them to natural preview colors.
    // None means air (the null tag) and should not be drawn in previews.
    pub fn preview_color(&self, brush: &str, source: [u8; 3]) -> Option<[u8; 3]> {
        let lookup = self.palettes.get(brush).and_then(|p| p.get(&source).copied())
            .or_else(|| (!self.local_colors.contains(&source)).then_some(source));
        let Some(rgb) = lookup else { return Some([124, 104, 72]); };
        if self.entities.contains_key(&rgb) { return Some([214, 176, 96]); }
        match self.terrain_tags.get(&rgb).map(String::as_str) {
            Some("null") => None,
            // 「沿用原地形」的标记区不画任何东西，露出底色即可。
            Some("color_mimic_tag") => None,
            // 水与浅水在画刷里只是 #0000FF/#0001FF 占位色，预览换成和游戏里一致的自然水色。
            Some("color_water") => Some([48, 129, 178]),
            Some("color_water_lowered") => Some([78, 173, 214]),
            Some(tag) if self.local_colors.contains(&rgb) => {
                Some(self.tag_colors.get(tag).copied().unwrap_or([124, 104, 72]))
            }
            Some(_) => Some(rgb),
            None if rgb == source => Some(source),
            None => Some(self.tag_colors.get("dirt").copied().unwrap_or([124, 104, 72])),
        }
    }

    pub fn preview_model(&self, brush: &str, model: &mut QbModel) {
        for m in &mut model.matrices {
            for v in &mut m.voxels {
                if v[3] == 0 { continue; }
                match self.preview_color(brush, [v[0], v[1], v[2]]) {
                    Some(rgb) => { v[0] = rgb[0]; v[1] = rgb[1]; v[2] = rgb[2]; }
                    None => { v[3] = 0; }
                }
            }
        }
    }

    pub fn preview_brush(&self, path: &str) -> crate::error::Result<QbModel> {
        let mut model = self.brush(path)?;
        self.preview_model(path, &mut model);
        Ok(model)
    }
}
