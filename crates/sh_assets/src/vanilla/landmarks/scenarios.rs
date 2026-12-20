use crate::i18n as lang;
use glam::{IVec2, IVec3};
use serde::Serialize;
use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::palette::BiomeKind;
use crate::vanilla::treasure::TableReader;

use super::LandmarkFlora;

//栖息地按地貌格分类，已占用格不计入平原密度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Habitat {
    Mountains,
    Forest,
    Plains,
    Foothills,
    Water,
    Occupied,
    None,
}

impl Habitat {
    pub const ALL: [Self; 7] = [
        Self::Mountains, Self::Forest, Self::Plains, Self::Foothills, Self::Water, Self::Occupied, Self::None,
    ];

    //定义只在加载时解析一次。
    fn parse(key: &str) -> Result<Self> {
        Ok(match key {
            "mountains" => Self::Mountains,
            "forest" => Self::Forest,
            "plains" => Self::Plains,
            "foothills" => Self::Foothills,
            "water" => Self::Water,
            "occupied" => Self::Occupied,
            "none" => Self::None,
            _ => return Err(AssetError::Definition(lang::trf("assets.vanilla.i_t_identify_habitat", &[format_args!("{key}")]))),
        })
    }
}

//每张地图只抽取一次分类数量上限，同块互斥关系由索引给出。
#[derive(Debug, Clone, Serialize)]
pub struct ScenarioCategory {
    pub name: String,
    pub density: f64,
    pub limits: Vec<usize>,
    pub excludes: Vec<usize>,
    pub priority: Option<i32>,
    pub revealed: bool,
}

impl ScenarioCategory {
    //固定优先级的场景先放，余下的随机排序。
    pub(super) fn read(doc: &Value) -> Result<Vec<Self>> {
        let map = doc.as_object().ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.missing_scene_classification").into()))?;
        let mut keys: Vec<_> = map.iter().filter(|(_, v)| v["location_type"] == "surface").map(|(k, _)| k).collect();
        keys.sort_unstable();
        keys.iter().map(|&name| {
            let row = &map[name];
            let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.scene_classification_s_invalid", &[format_args!("{name}"), format_args!("{key}")]));
            let limit = |v: &Value| v.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| invalid("max_count"));
            let limits = match &row["max_count"] {
                Value::Null => vec![],
                Value::Array(values) if !values.is_empty() => values.iter().map(limit).collect::<Result<_>>()?,
                v => vec![limit(v)?],
            };
            let excludes = strings(&row["prevents_categories_in_same_tile"]).map(|other| {
                keys.iter().position(|&key| key == other).ok_or_else(|| invalid("prevents_categories_in_same_tile"))
            }).collect::<Result<_>>()?;
            let priority = if row["priority"] == "random" { None } else {
                Some(row["priority"].as_i64().and_then(|i| i32::try_from(i).ok()).ok_or_else(|| invalid("priority"))?)
            };
            Ok(Self {
                name: name.clone(), limits, excludes, priority,
                density: row["density"].as_f64().filter(|&d| d >= 0.0).ok_or_else(|| invalid("density"))? / 100.0,
                revealed: match row["activation_type"].as_str() {
                    Some("revealed") => true,
                    Some("immediate") => false,
                    _ => return Err(invalid("activation_type")),
                },
            })
        }).collect()
    }
}

//地形、动物巢群和天然实体共用同一张占地图。
#[derive(Debug, Clone, Serialize)]
pub enum ScenarioKind {
    Brush { brush: String, mask: Option<String>, translation: IVec3, rotation: Option<i32> },
    Nest { animals: Vec<String>, count: [u32; 2] },
    Cluster { species: Vec<u16>, count: [u32; 2], footprint: i32 },
}

//地标的权重允许小数，按占用的地貌格面积折算。
#[derive(Debug, Clone, Serialize)]
pub struct Landmark {
    pub category: usize,
    pub biomes: Vec<String>,
    pub habitats: Vec<Habitat>,
    pub size: IVec2,
    pub weight: f64,
    pub unique: bool,
    pub flat: bool,
    pub overwrite: usize,
    pub kind: ScenarioKind,
}

//读取场景定义中的名称数组。
fn strings(v: &Value) -> impl Iterator<Item = &str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str)
}

impl Landmark {
    //空的群系列表适用于全部群系。
    pub fn supports(&self, biome: BiomeKind, id: &str) -> bool {
        self.biomes.is_empty() || self.biomes.iter().any(|s| s == id || s == biome.key()
            || s.strip_prefix("stonehearth:biome:") == Some(biome.key()))
    }

    //解析已合并的场景定义，实体按资源节点保留碰撞、可开采次数和产物。
    pub(super) fn read(d: &Value, file: &str, reader: &TableReader<'_>, categories: &[ScenarioCategory],
        flora: &mut Vec<LandmarkFlora>) -> Result<Self> {
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.scene_s_invalid", &[format_args!("{file}"), format_args!("{key}")]));
        let category = categories.iter().position(|c| d["category"].as_str() == Some(c.name.as_str()))
            .ok_or_else(|| invalid("category"))?;
        let dim = |v: &Value| v.as_u64().and_then(|n| i32::try_from(n).ok()).filter(|&i| i > 0);
        let size = IVec2::new(dim(&d["size"]["width"]).ok_or_else(|| invalid("width"))?,
            dim(&d["size"]["length"]).ok_or_else(|| invalid("length"))?);
        let data = &d["data"];
        let quantity = |key: &str| -> Result<[u32; 2]> {
            let min = dim(&data[key]["min"]).ok_or_else(|| invalid(key))?;
            let max = dim(&data[key]["max"]).filter(|&v| v >= min).ok_or_else(|| invalid(key))?;
            Ok([min as u32, max as u32])
        };
        let kind = if let Some(path) = data["brush"].as_str() {
            let t = &data["translation"];
            let rotation = match &data["rotation"] {
                Value::Null => Some(0),
                v if v == "random" => None,
                v => Some(v.as_i64().filter(|n| n % 90 == 0).ok_or_else(|| invalid("rotation"))? as i32),
            };
            ScenarioKind::Brush {
                brush: reader.registry.resolve_uri(path, file)?,
                mask: data["brush_mask"].as_str().map(|p| reader.registry.resolve_uri(p, file)).transpose()?,
                translation: IVec3::from_array(["x","y","z"].map(|k| t[k].as_i64().unwrap_or(0) as i32)),
                rotation,
            }
        } else if data["critter_type"].is_array() {
            let animals: Vec<_> = strings(&data["critter_type"]).map(str::to_owned).collect();
            if animals.is_empty() { return Err(invalid("critter_type")); }
            ScenarioKind::Nest { animals, count: quantity("num_critters")? }
        } else {
            let mut species = Vec::new();
            for uri in strings(&data["entity_type"]) {
                let index = match flora.iter().position(|f| f.node.uri == uri) {
                    Some(index) => index,
                    None => {
                        let doc = reader.registry.load_merged_json(reader.vfs, uri)?;
                        let entity = LandmarkFlora::read(uri, &doc, reader).ok_or_else(|| invalid(uri))?;
                        flora.push(entity);
                        flora.len() - 1
                    }
                };
                species.push(u16::try_from(index).map_err(|_| invalid("entity_type"))?);
            }
            if species.is_empty() { return Err(invalid("entity_type")); }
            let footprint = dim(&data["entity_footprint_length"]).ok_or_else(|| invalid("entity_footprint_length"))?;
            ScenarioKind::Cluster { species, count: quantity("quantity")?, footprint }
        };
        Ok(Self {
            category, size, kind,
            habitats: strings(&d["habitat_types"]).map(Habitat::parse).collect::<Result<_>>()?,
            biomes: strings(&d["biomes"]).map(str::to_owned).collect(),
            unique: d["unique"] == true, flat: d["allow_nonflat"] != true,
            weight: d["weight"].as_f64().filter(|&w| w >= 0.0).ok_or_else(|| invalid("weight"))?,
            overwrite: d["overwrite_occupied_size"].as_u64().unwrap_or(0) as usize,
        })
    }
}
