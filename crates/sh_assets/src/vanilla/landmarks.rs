use std::{collections::{BTreeMap, HashMap}, sync::Arc};
use glam::IVec3;
use serde_json::Value;
use crate::{palette::BiomeKind, qb::{QbModel, parse_qb}, vfs::ModVfs};

mod entities;
mod growth;
pub use entities::{LandmarkEntity, LandmarkFlora, LandmarkSpawn};
pub use growth::GrowthStep;

//地表场景声明的地形刷、适用群系与落址条件。
#[derive(Debug, Clone)]
pub struct Landmark {
    pub brush: String,
    pub mask: Option<String>,
    pub biomes: Vec<String>,
    pub habitats: Vec<String>,
    pub size: [i32; 2],
    pub translation: IVec3,
    pub weight: u32,
    pub unique: bool,
    pub flat: bool,
    pub rotation: Option<i32>,
}

impl Landmark {
    //空白群系列表适用于全部群系。
    pub fn supports(&self, biome: BiomeKind) -> bool {
        self.biomes.is_empty() || self.biomes.iter().any(|s| s.rsplit(':').next() == Some(biome.key()))
    }
}

//原版十一种野生动物巢群都占一个地貌格，按栖息地和群系过滤后抽取。
#[derive(Debug, Clone)]
pub struct WildlifeNest {
    pub habitats: Vec<String>,
    pub biomes: Vec<String>,
    pub weight: u32,
    pub animals: Vec<String>,
    pub min: u32,
    pub max: u32,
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
    pub wildlife: Vec<WildlifeNest>,
    pub wildlife_density: f32,
}

impl std::fmt::Debug for Landmarks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Landmarks").field("entries", &self.entries.len()).finish()
    }
}

impl Landmarks {
    //从场景索引读取地表地标，颜色的含义由地形标记表提供。
    pub(super) fn load(vfs: &Arc<ModVfs>, reader: &super::treasure::TableReader<'_>) -> Self {
        let registry = reader.registry;
        let mut out = Self {
            vfs: Arc::clone(vfs), terrain_tags: HashMap::new(), entities: BTreeMap::new(),
            flora: Vec::new(), saplings: BTreeMap::new(), entries: Vec::new(),
            wildlife: Vec::new(), wildlife_density: 0.0,
        };
        let index = "stonehearth/scenarios/scenario_index.json";
        let Ok(doc) = registry.load_merged_json(vfs, index) else { return out; };
        let Some(scenarios) = doc.pointer("/static/scenarios").and_then(Value::as_array) else { return out; };
        if let Some(percent) = doc.pointer("/static/categories/wildlife/density").and_then(Value::as_f64) {
            out.wildlife_density = percent as f32 / 100.0;
        }
        let Ok(blocks) = registry.load_merged_json(vfs, "stonehearth:landmark_blocks") else { return out; };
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
                let spec = LandmarkEntity::read(entry, reader, &mut out.flora);
                out.entities.insert(color, spec);
            }
        }
        for key in ["color_water", "color_water_lowered", "color_mimic_tag"] {
            if let Some(c) = blocks[key].as_str().and_then(color) { out.terrain_tags.insert(c, key.into()); }
        }
        for link in scenarios.iter().filter_map(Value::as_str) {
            let Ok(file) = registry.resolve_uri(link, index) else { continue; };
            let Ok(d) = registry.load_merged_json(vfs, &file) else { continue; };
            let strings = |k: &str| d[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
            if d["category"] == "wildlife" {
                let data = &d["data"];
                let count = &data["num_critters"];
                let animals: Vec<_> = data["critter_type"].as_array().into_iter().flatten()
                    .filter_map(Value::as_str).map(str::to_owned).collect();
                let (Some(min), Some(max), Some(weight)) = (count["min"].as_u64(), count["max"].as_u64(), d["weight"].as_u64())
                    else { log::warn!("巢群 {file} 缺少数量或权重"); continue; };
                if animals.is_empty() || min == 0 || min > max {
                    log::warn!("巢群 {file} 的动物清单或范围无效");
                    continue;
                }
                out.wildlife.push(WildlifeNest {
                    habitats: strings("habitat_types"), biomes: strings("biomes"),
                    weight: weight as u32, animals, min: min as u32, max: max as u32,
                });
                continue;
            }
            if !matches!(d["category"].as_str(), Some("terrain_feature_common" | "terrain_feature_rare")) { continue; }
            let Some(brush) = d.pointer("/data/brush").and_then(Value::as_str) else { continue; };
            let Ok(brush) = registry.resolve_uri(brush, &file) else { continue; };
            let mask = d["data"]["brush_mask"].as_str().map(|p| p.trim_start_matches('/').to_owned());
            let t = &d["data"]["translation"];
            let size = ["width", "length"].map(|k| d["size"][k].as_i64().unwrap_or(0) as i32);
            if size.iter().any(|&v| v < 1) { continue; }
            out.entries.push(Landmark { brush, mask, biomes: strings("biomes"), habitats: strings("habitat_types"), size,
                translation: IVec3::from_array(["x","y","z"].map(|k| t[k].as_i64().unwrap_or(0) as i32)),
                weight: d["weight"].as_u64().unwrap_or(1) as u32, unique: d["unique"].as_bool().unwrap_or(false),
                flat: !d["allow_nonflat"].as_bool().unwrap_or(false), rotation: d["data"]["rotation"].as_i64().map(|a| a as i32 / 90) });
        }
        out
    }

    //按需打开当前落点使用的本地刷子。
    pub fn brush(&self, path: &str) -> crate::error::Result<QbModel> {
        parse_qb(path, &self.vfs.read_bytes(path)?)
    }
}
