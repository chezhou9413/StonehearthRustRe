use crate::i18n::{self as lang, ExpectText as _};
use glam::Vec3;
use serde::Serialize;
use serde_json::Value;

use crate::defs::ResourceId;
use crate::error::{AssetError, Result};
use crate::vanilla::goblin_tribute::Piece;
use crate::vanilla::treasure::{LootTable, TableReader};
use crate::vanilla::{fixtures::rotate, items::extract_vec3, landscape_entities::{self, LandscapeEntity}};

//实体色先抽取一个候选，再决定是否放置。地形中的水位不受抽取结果影响。
#[derive(Clone, Debug, Serialize)]
pub struct LandmarkEntity {
    pub tag: &'static str,
    pub chance: f32,
    pub facing: Option<i32>,
    pub choices: Vec<(u32, LandmarkSpawn)>,
    pub ruin: Option<Box<Ruin>>,
}

//废墟中的帐篷和墓室不派兵，保留实体本身的耐久、碰撞和战利品。
#[derive(Clone, Debug, Serialize)]
pub struct Ruin {
    #[serde(skip)]
    pub name: String,
    pub rotations: [Piece; 4],
    pub loot: Option<LootTable>,
    pub guard: Option<crate::vanilla::kingdoms::encounters::Unit>,
}

//可再生植物保留物种，成品按标记选择实物或已安装的实体。
#[derive(Clone, Copy, Debug, Serialize)]
pub enum LandmarkSpawn {
    Flora(u16),
    Item(ResourceId),
    Fixture(ResourceId),
    Ruin,
    NightLight,
    Wolf { sight: f32, health: f32 },
}

//树种、植物的原生尺寸和产物不随玩家选择的群系而变化。
#[derive(Clone, Debug, Serialize)]
pub struct LandmarkFlora {
    pub node: LandscapeEntity,
    pub growth: Option<super::GrowthStep>,
    pub harvestable: bool,
    pub tree: bool,
    pub pickaxe: bool,
    pub scale: f32,
    pub collision: [Option<[i16; 6]>; 4],
}

//地标生成时按物种标识排序，保持权重抽取顺序稳定。
fn weighted_items(group: &Value) -> Vec<(&str, u32)> {
    let mut rows: Vec<_> = group["items"].as_object().into_iter().flat_map(|m| m.values())
        .filter_map(|v| {
            let w = v["weight"].as_u64().unwrap_or(1) as u32;
            Some((v["uri"].as_str()?, w))
        }).filter(|(_, w)| *w > 0).collect();
    rows.sort_by_key(|row| row.0);
    rows
}

//将半格原点和各方位的树干、灌木碰撞区转成相对格坐标。
fn collision(entity: &Value, angle: i32) -> Option<[i16; 6]> {
    let c = &entity["components"];
    let boxes = c["region_collision_shape"]["region"].as_array()?;
    let origin = extract_vec3(c.pointer("/mob/region_origin")).unwrap_or(Vec3::new(0.5, 0.0, 0.5));
    let mut bounds = None;
    for b in boxes {
        let lo = extract_vec3(b.get("min"))? - origin;
        let hi = extract_vec3(b.get("max"))? - origin;
        let (a, b) = (rotate(lo, angle), rotate(hi, angle));
        let (lo, hi) = (a.min(b) + Vec3::splat(0.5), a.max(b) + Vec3::splat(0.5));
        let (min, max) = bounds.unwrap_or((lo, hi));
        bounds = Some((lo.min(min), hi.max(max)));
    }
    let (lo, hi) = bounds?;
    let [x, y, z] = lo.floor().as_ivec3().to_array();
    let [u, v, w] = hi.floor().as_ivec3().to_array();
    Some([x, y, z, u, v, w].map(|n| n as i16))
}

//石堆按实体指定的碰撞模型取占地，渲染与导航都围绕底面中心旋转。
fn rock_collision(reader: &TableReader<'_>, base: &str, file: &str) -> crate::error::Result<[Option<[i16; 6]>; 4]> {
    let path = reader.registry.resolve_uri(file, base)?;
    let model = crate::qb::parse_qb(&path, &reader.vfs.read_bytes(&path)?)?;
    let mut lo = glam::IVec3::MAX;
    let mut hi = glam::IVec3::MIN;
    for matrix in &model.matrices {
        lo = lo.min(matrix.pos);
        hi = hi.max(matrix.pos + glam::IVec3::from_array(matrix.size.map(|n| n as i32)));
    }
    if hi.cmple(lo).any() || (hi - lo).max_element() > i32::from(i16::MAX) {
        return Err(crate::error::AssetError::Definition(lang::trf("assets.vanilla.stonestack_model_occupation_invalid", &[format_args!("{path}")])));
    }
    let [x, y, z] = (hi - lo).to_array().map(|n| n as i16);
    let bounds = |w: i16, d: i16| Some([-w / 2, 0, -d / 2, w - w / 2, y, d - d / 2]);
    Ok([bounds(x, z), bounds(z, x), bounds(x, z), bounds(z, x)])
}

impl LandmarkFlora {
    //读取地表资源的采集动作、产物、碰撞与季节外观。
    pub(in crate::vanilla) fn read(uri: &str, doc: &Value, reader: &TableReader<'_>) -> Option<Self> {
        let registry = reader.registry;
        let path = registry.resolve_uri(uri, "").ok()?;
        let base = registry.entity_json_path(&path);
        let node = landscape_entities::from_entity(reader, uri, &base, doc)?;
        let c = &doc["components"];
        let source = c.get("stonehearth:renewable_resource_node").or_else(|| c.get("stonehearth:resource_node"));
        if source.is_none() && doc["entity_data"]["stonehearth:evolve_data"].is_null() { return None; }
        let pickaxe = source.is_some_and(|s| s["harvester_effect"] == "mine");
        let collision = if pickaxe && let Some(file) = c.pointer("/region_collision_shape/region_from_model/model").and_then(Value::as_str) {
            rock_collision(reader, &base, file).inspect_err(|e| log::error!("{}", lang::trf("assets.vanilla.unable_read_collision_model", &[format_args!("{uri}"), format_args!("{e}")]))).ok()?
        } else {
            [0, 90, 180, 270].map(|a| collision(doc, a))
        };
        Some(Self {
            node, growth: None, harvestable: source.is_some(), pickaxe, collision,
            tree: source.is_some_and(|s| s["harvester_effect"] == "chop"),
            scale: c["render_info"]["scale"].as_f64().unwrap_or(0.1) as f32,
        })
    }
}

impl LandmarkEntity {
    //单个实体和树种掉落表都在加载阶段编译成编号，施法时只按权重取值。
    pub(super) fn read(entry: &Value, reader: &TableReader<'_>, flora: &mut Vec<LandmarkFlora>) -> Result<Self> {
        let (registry, vfs, resources) = (reader.registry, reader.vfs, reader.resources);
        let tag = if entry["fill_voxel_with_water"] == true { "color_water" }
            else if entry["fill_voxel_with_low_water"] == true { "color_water_lowered" }
            else { "null" };
        let mut result = Self {
            tag, chance: entry["placement_chance"].as_f64().unwrap_or(1.0) as f32,
            facing: (entry["facing"] != "random").then(|| entry["facing"].as_i64().unwrap_or(0) as i32),
            choices: Vec::new(),
            ruin: None,
        };
        let uri = entry["loot_bag"].as_str().ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.landmark_missing_drop_list").into()))?;
        let doc = registry.load_merged_json(vfs, uri)?;
        if entry["night_light"] == true {
            result.choices.push((1, LandmarkSpawn::NightLight));
            return Ok(result);
        }
        let guard = entry.get("guard").map(|v| serde_json::from_value(v.clone()))
            .transpose().map_err(|e| AssetError::Definition(lang::trf("assets.vanilla.landmark_type_guard_invalid", &[format_args!("{uri}"), format_args!("{e}")])))?;
        if guard.is_some() || matches!(entry["owner"].as_str(), Some("goblins" | "undead")) {
            let piece = |i: i32| Piece::from_entity(reader, &doc, uri, [0, 0], i as f32 * std::f32::consts::FRAC_PI_2, true);
            let label = doc["entity_data"]["stonehearth:catalog"]["display_name"].as_str().unwrap_or(uri);
            let loot = doc["components"].get("stonehearth:loot_drops").map(|v| reader.read(uri, v)).transpose()?;
            result.ruin = Some(Box::new(Ruin {
                name: crate::i18n::resolve_text(label),
                rotations: [piece(0)?, piece(1)?, piece(2)?, piece(3)?], loot, guard,
            }));
            result.choices.push((1, LandmarkSpawn::Ruin));
            return Ok(result);
        }
        if uri == "stonehearth:monsters:forest:wolf" {
            let read = |path: &str| doc["components"].pointer(path).and_then(Value::as_f64).map(|v| v as f32)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.landmark_guard_missing", &[format_args!("{uri}"), format_args!("{path}")])));
            let sight = read("/sensor_list/sensors/sight/radius")?;
            let health = read("/stonehearth:attributes/max_health/value")?;
            result.choices.push((1, LandmarkSpawn::Wolf { sight, health }));
            return Ok(result);
        }
        let candidates = if let Some(groups) = doc["entries"].as_object() {
            groups.values().flat_map(weighted_items).collect()
        } else { vec![(uri, 1)] };
        let iconic = entry["force_iconic"] == true;
        for (item, weight) in candidates {
            let child;
            let definition = if item == uri { &doc } else {
                child = match registry.load_merged_json(vfs, item) {
                    Ok(child) => child,
                    Err(e) => { log::warn!("{}", lang::trf("assets.vanilla.could_load_landmark_drop_list", &[format_args!("{uri}"), format_args!("{item}"), format_args!("{e}")])); continue; }
                };
                &child
            };
            let id = resources.find(item);
            let c = &definition["components"];
            let spawn = if !iconic && (c.get("stonehearth:resource_node").is_some()
                || c.get("stonehearth:renewable_resource_node").is_some()) {
                let index = if let Some(i) = flora.iter().position(|f| f.node.uri == item) { i }
                    else if let Some(plant) = LandmarkFlora::read(item, definition, reader) {
                        flora.push(plant);
                        flora.len() - 1
                    } else { log::warn!("{}", lang::trf("assets.vanilla.landmark_plantation_lack_model_collection", &[format_args!("{item}")])); continue; };
                LandmarkSpawn::Flora(u16::try_from(index).expect_text("assets.vanilla.groundmark_species_number_out_range"))
            } else if let Some(id) = id {
                if !iconic && resources.get(id).meta.furniture.is_some() { LandmarkSpawn::Fixture(id) }
                else { LandmarkSpawn::Item(id) }
            } else {
                log::debug!("{}", lang::trf("assets.vanilla.landmark_entity_definition_collection_furniture", &[format_args!("{item}")]));
                continue;
            };
            result.choices.push((weight, spawn));
        }
        Ok(result)
    }
}
