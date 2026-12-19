use std::{collections::{BTreeMap, HashMap}, sync::Arc};
use serde_json::Value;
use crate::error::{AssetError, Result};
use crate::{qb::{QbModel, parse_qb}, vfs::ModVfs};

mod scenarios;
pub use scenarios::{Habitat, Landmark, ScenarioCategory, ScenarioKind};

mod entities;
mod growth;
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
        let invalid = |key: &str| AssetError::Definition(format!("矿床 {file} 的 {key} 无效"));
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
    pub entities: BTreeMap<[u8; 3], LandmarkEntity>,
    pub flora: Vec<LandmarkFlora>,
    pub saplings: BTreeMap<crate::defs::ResourceId, u16>,
    pub entries: Vec<Landmark>,
    pub categories: Vec<ScenarioCategory>,
    pub ores: Vec<OreDeposit>,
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
            .ok_or_else(|| AssetError::Definition(format!("{index} 缺少静态场景列表")))?;
        let density = |key: &str| doc["static"]["categories"][key]["density"].as_f64()
            .filter(|&n| n >= 0.0).map(|n| n / 100.0)
            .ok_or_else(|| AssetError::Definition(format!("{index} 的 {key} 密度无效")));
        let mut out = Self {
            vfs: Arc::clone(vfs), terrain_tags: HashMap::new(), entities: BTreeMap::new(),
            flora: Vec::new(), saplings: BTreeMap::new(), entries: Vec::new(),
            categories: ScenarioCategory::read(&doc["static"]["categories"])?,
            ores: Vec::new(), ore_density: density("ore")?,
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
        Ok(out)
    }

    //按需打开当前落点使用的本地刷子。
    pub fn brush(&self, path: &str) -> crate::error::Result<QbModel> {
        parse_qb(path, &self.vfs.read_bytes(path)?)
    }
}
