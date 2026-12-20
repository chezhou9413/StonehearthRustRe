use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use super::{ResourceId, ResourceCatalog};
use crate::{error::{AssetError, Result}, vanilla::{constants::{parse_duration_hours, wait_hours}, treasure::{LootTable, TableReader}}};

//可授粉设备与可再生资源节点共用主产物及附加掉落。
#[derive(Clone, Debug, Serialize)]
pub struct Pollinator {
    pub period: [f32; 2],
    pub range: i32,
    pub targets: u32,
    pub gain: u16,
    pub loss: u16,
    pub thresholds: [u16; 3],
    pub max_score: u16,
    pub chances: [f32; 4],
    pub active: [bool; 4],
    pub plant_cooldown_hours: Option<f32>,
    pub planter_max_gain: u16,
    pub product: ResourceId,
    pub bonus: Option<LootTable>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    period: String, range: i32, targets: u32, gain: u16, loss: u16, thresholds: [u16; 3],
    max_score: u16, chances: [f32; 4], active: [bool; 4],
    plant_buff: Option<String>,
    #[serde(default)]
    planter_max_gain: u16,
}

impl Pollinator {
    //设备目录按实体标识编译，运行时只访问已安装设备。
    pub(super) fn load(reader: &TableReader<'_>, doc: &Value) -> Result<BTreeMap<String, Self>> {
        let mut result = BTreeMap::new();
        let Some(entries) = doc.get("sh_core:pollinators") else { return Ok(result) };
        for (uri, row) in entries.as_object().ok_or_else(|| AssetError::Definition("授粉设备目录须为对象".into()))? {
            let invalid = || AssetError::Definition(format!("授粉设备 {uri} 的时长、范围、升级表或产物无效"));
            let s: Source = serde_json::from_value(row.clone())
                .map_err(|e| AssetError::Definition(format!("授粉设备 {uri} 无效，{e}")))?;
            if s.range <= 0 || s.targets == 0 || s.thresholds[0] == 0 || s.thresholds[2] > s.max_score
                || s.thresholds.windows(2).any(|v| v[0] >= v[1]) || s.chances.iter().any(|p| !(0.0..=1.0).contains(p))
                || !reader.resources.find(uri).is_some_and(|id| reader.resources.get(id).meta.furniture.is_some()) {
                return Err(invalid());
            }
            let entity = reader.registry.load_merged_json(reader.vfs, uri)?;
            let node = &entity["components"]["stonehearth:renewable_resource_node"];
            let product = node["resource"].as_str().and_then(|name| reader.resources.find(name)).ok_or_else(invalid)?;
            let bonus = node.get("resource_loot_table").map(|t| reader.read(uri, t)).transpose()?;
            let plant_cooldown_hours = s.plant_buff.as_ref().map(|buff| {
                let data = reader.registry.load_merged_json(reader.vfs, buff)?;
                data["duration"].as_str().and_then(parse_duration_hours)
                    .filter(|h| h.is_finite() && *h > 0.0)
                    .ok_or_else(|| AssetError::Definition(format!("授粉设备 {uri} 的植株状态 {buff} 缺少持续时间")))
            }).transpose()?;
            result.insert(uri.clone(), Self {
                period: wait_hours(&s.period).ok_or_else(invalid)?, range: s.range, targets: s.targets,
                gain: s.gain, loss: s.loss, thresholds: s.thresholds, max_score: s.max_score, chances: s.chances,
                active: s.active, plant_cooldown_hours, planter_max_gain: s.planter_max_gain, product, bonus,
            });
        }
        Ok(result)
    }
}

//巨型作物在播种时记录农夫资格，收获时按各自的普通和特殊产物结算。
#[derive(Clone, Debug, Serialize)]
pub struct GiantCrop {
    pub level: u8, pub chance: f32, pub scale: f32, pub count: u16,
    pub harvest_basket: bool,
    pub products: Vec<(ResourceId, u16)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Giant {
    level: u8, chance: f32, scale: f32, count: u16,
    #[serde(default)] harvest_basket: bool,
    products: BTreeMap<String, u16>,
}

impl GiantCrop {
    //特殊产物逐项检查，避免成熟后才发现缺少模型或物品。
    pub(super) fn read(row: &Value, key: &str, items: &ResourceCatalog) -> Result<Self> {
        let raw: Giant = serde_json::from_value(row.clone())
            .map_err(|e| AssetError::Definition(format!("巨型作物 {key} 无效，{e}")))?;
        let mut products = Vec::new();
        for (uri, n) in raw.products {
            let id = items.find(&uri).filter(|_| n > 0)
                .ok_or_else(|| AssetError::Definition(format!("巨型作物 {key} 的产物 {uri} 或数量无效")))?;
            products.push((id, n));
        }
        if !(0.0..=1.0).contains(&raw.chance) || !raw.scale.is_finite() || raw.scale <= 0.05
            || (raw.count == 0 && products.is_empty() && !raw.harvest_basket) {
            return Err(AssetError::Definition(format!("巨型作物 {key} 的概率、缩放或数量无效")));
        }
        Ok(Self { level: raw.level, chance: raw.chance, scale: raw.scale, count: raw.count,
            harvest_basket: raw.harvest_basket, products })
    }
}
