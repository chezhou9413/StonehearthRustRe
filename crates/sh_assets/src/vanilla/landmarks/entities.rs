use glam::Vec3;
use serde::Serialize;
use serde_json::Value;

use crate::defs::ResourceId;
use crate::vanilla::treasure::TableReader;
use crate::vanilla::{fixtures::rotate, items::extract_vec3, landscape_entities::{self, LandscapeEntity}};

//实体色先抽取一个候选，再决定是否放置。地形中的水位不受抽取结果影响。
#[derive(Clone, Debug, Serialize)]
pub struct LandmarkEntity {
    pub tag: &'static str,
    pub chance: f32,
    pub facing: Option<i32>,
    pub choices: Vec<(u32, LandmarkSpawn)>,
}

//可再生植物保留物种，成品按标记选择实物或已安装的实体。
#[derive(Clone, Copy, Debug, Serialize)]
pub enum LandmarkSpawn {
    Flora(u16),
    Item(ResourceId),
    Fixture(ResourceId),
}

//树种、植物的原生尺寸和产物不随玩家选择的群系而变化。
#[derive(Clone, Debug, Serialize)]
pub struct LandmarkFlora {
    pub node: LandscapeEntity,
    pub growth: Option<super::GrowthStep>,
    pub harvestable: bool,
    pub tree: bool,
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

impl LandmarkFlora {
    //读取一株植物的基础产物、伴生掉落和季节外观。
    pub(super) fn read(uri: &str, doc: &Value, reader: &TableReader<'_>) -> Option<Self> {
        let registry = reader.registry;
        let path = registry.resolve_uri(uri, "").ok()?;
        let base = registry.entity_json_path(&path);
        let node = landscape_entities::from_entity(reader, uri, &base, doc)?;
        let c = &doc["components"];
        let source = c.get("stonehearth:renewable_resource_node").or_else(|| c.get("stonehearth:resource_node"));
        if source.is_none() && doc["entity_data"]["stonehearth:evolve_data"].is_null() { return None; }
        Some(Self {
            node, growth: None, harvestable: source.is_some(),
            tree: source.is_some_and(|s| s["harvester_effect"] == "chop"),
            scale: c["render_info"]["scale"].as_f64().unwrap_or(0.1) as f32,
            collision: [0, 90, 180, 270].map(|a| collision(doc, a)),
        })
    }
}

impl LandmarkEntity {
    //单个实体和树种掉落表都在加载阶段编译成编号，施法时只按权重取值。
    pub(super) fn read(entry: &Value, reader: &TableReader<'_>, flora: &mut Vec<LandmarkFlora>) -> Self {
        let (registry, vfs, resources) = (reader.registry, reader.vfs, reader.resources);
        let tag = if entry["fill_voxel_with_water"] == true { "color_water" }
            else if entry["fill_voxel_with_low_water"] == true { "color_water_lowered" }
            else { "null" };
        let mut result = Self {
            tag, chance: entry["placement_chance"].as_f64().unwrap_or(1.0) as f32,
            facing: (entry["facing"] != "random").then(|| entry["facing"].as_i64().unwrap_or(0) as i32),
            choices: Vec::new(),
        };
        let Some(uri) = entry["loot_bag"].as_str() else { return result; };
        let doc = match registry.load_merged_json(vfs, uri) {
            Ok(doc) => doc,
            Err(e) => { log::warn!("无法加载地标实体或掉落表 {uri}，{e}"); return result; }
        };
        let candidates = if let Some(groups) = doc["entries"].as_object() {
            groups.values().flat_map(weighted_items).collect()
        } else { vec![(uri, 1)] };
        let iconic = entry["force_iconic"] == true;
        for (item, weight) in candidates {
            let child;
            let definition = if item == uri { &doc } else {
                child = match registry.load_merged_json(vfs, item) {
                    Ok(child) => child,
                    Err(e) => { log::warn!("无法加载地标掉落表 {uri} 中的 {item}，{e}"); continue; }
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
                    } else { log::warn!("地标植株 {item} 缺少模型或采集定义"); continue; };
                LandmarkSpawn::Flora(u16::try_from(index).expect("地标物种编号超出范围"))
            } else if let Some(id) = id {
                if !iconic && resources.get(id).meta.furniture.is_some() { LandmarkSpawn::Fixture(id) }
                else { LandmarkSpawn::Item(id) }
            } else {
                log::debug!("地标实体 {item} 没有可用的采集、家具或物品定义");
                continue;
            };
            result.choices.push((weight, spawn));
        }
        result
    }
}
