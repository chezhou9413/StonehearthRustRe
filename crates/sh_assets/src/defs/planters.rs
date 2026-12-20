use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use super::ResourceId;
use crate::{error::{AssetError, Result}, vanilla::{constants::wait_hours, treasure::{LootTable, TableReader}}};

//家具与栽培目录共用作物表。季节和语言切换不会改变编号。
#[derive(Debug, Clone, Serialize)]
pub struct Planters {
    pub job: String,
    pub aura: Option<Aura>,
    pub cooldown: f32,
    pub decay_interval: [f32; 2],
    pub decay: f32,
    pub crops: Vec<PottedCrop>,
    pub pots: BTreeMap<String, Pot>,
}

//花盆照料结束后的心情光环与继续照料的冷却独立计时。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aura {
    pub duration: u32,
    pub interval: u32,
    pub radius: f32,
    pub thought: String,
    pub label: String,
    pub hours: f32,
    pub happiness: i32,
    pub statistic: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PottedCrop {
    pub key: String,
    pub name: String,
    pub hidden: bool,
    pub category: String,
    pub quality_scale: Option<Box<crate::vanilla::recipes::QualityScale>>,
    pub level: u8,
    pub item: ResourceId,
    pub plant: Option<ResourceId>,
    pub seed: Option<ResourceId>,
    pub growth: [f32; 2],
    pub bonus: Option<[f32; 2]>,
    pub regrow: usize,
    pub extra: Option<LootTable>,
    pub bonus_loot: Option<LootTable>,
    pub pollination: bool,
    pub tend: f32,
    pub scale: f32,
    pub stages: Vec<Stage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub random: bool,
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub model: String,
    pub offset: [f32; 3],
    pub rotation: Option<f32>,
    pub scale: f32,
    pub glow: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    pub offset: [f32; 3],
    pub rotation: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Pot {
    pub choices: Vec<usize>,
    pub clear: bool,
    pub initial: Option<usize>,
    pub harvest: bool,
    pub tending: bool,
    pub yield_count: u16,
    pub capacity: u16,
    pub scale: f32,
    pub slots: Vec<Slot>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    job: String, cooldown: String, decay_interval: String, decay: f32,
    aura: Option<Aura>,
    crops: BTreeMap<String, Crop>, pots: BTreeMap<String, Vessel>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Crop {
    name: String, category: String, level: u8,
    #[serde(default)] hidden: bool,
    quality_scale: Option<Box<crate::vanilla::recipes::QualityScale>>,
    item: String, plant: Option<String>, seed: Option<String>,
    growth: String, bonus: Option<String>, regrow: usize,
    extra: Option<Value>, bonus_loot: Option<Value>,
    pollination: bool, tend: f32, scale: f32, stages: Vec<Stage>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Vessel {
    choices: Vec<String>, clear: bool, initial: Option<String>, harvest: bool, tending: bool,
    yield_count: u16, capacity: u16, scale: f32, slots: Vec<Slot>,
}

impl Planters {
    //把物品和阶段引用编译成索引，提前拦截缺失的种子、产物和模型。
    pub(super) fn load(reader: &TableReader<'_>, doc: &Value) -> Result<Option<Self>> {
        let Some(data) = doc.get("sh_core:planters") else { return Ok(None) };
        let src: Source = serde_json::from_value(data.clone())
            .map_err(|e| AssetError::Definition(format!("栽培容器定义无效，{e}")))?;
        let duration = |s: &str| wait_hours(s).ok_or_else(|| AssetError::Definition(format!("栽培时长无效 {s}")));
        let cooldown = duration(&src.cooldown)?;
        if src.aura.as_ref().is_some_and(|a| a.duration < a.interval || a.interval == 0
            || !a.radius.is_finite() || a.radius <= 0.0 || a.thought.is_empty() || a.label.is_empty()
            || !a.hours.is_finite() || a.hours <= 0.0 || a.statistic.is_empty()) {
            return Err(AssetError::Definition("栽培照料光环的范围、想法或持续时间无效".into()));
        }
        if cooldown[1] != 0.0 || !src.decay.is_finite() || src.decay > 0.0 || src.job.is_empty() {
            return Err(AssetError::Definition("栽培职业、固定照料间隔或品质衰减无效".into()));
        }
        let mut crops = Vec::new();
        let mut keys = BTreeMap::new();
        for (key, c) in src.crops {
            let item = |uri: &String| reader.resources.find(uri).ok_or_else(||
                AssetError::Definition(format!("盆栽 {key} 引用了未知物品 {uri}")));
            if key.is_empty() || c.level == 0 || !(1..=c.stages.len()).contains(&c.regrow)
                || c.stages.len() < 2 || c.regrow == c.stages.len()
                || !c.tend.is_finite() || c.tend < 0.0 || !c.scale.is_finite() || c.scale <= 0.0 {
                return Err(AssetError::Definition(format!("盆栽 {key} 的生长阶段、等级或倍率无效")));
            }
            for s in &c.stages {
                if s.parts.is_empty() || s.parts.iter().any(|p| !p.model.ends_with(".qb")
                    || !reader.vfs.contains_file(&p.model) || !p.scale.is_finite() || p.scale <= 0.0
                    || p.offset.into_iter().chain(p.rotation).any(|n| !n.is_finite())) {
                    return Err(AssetError::Definition(format!("盆栽 {key} 的模型或偏移无效")));
                }
            }
            keys.insert(key.clone(), crops.len());
            crops.push(PottedCrop {
                item: item(&c.item)?, plant: c.plant.as_ref().map(item).transpose()?,
                seed: c.seed.as_ref().map(item).transpose()?,
                growth: duration(&c.growth)?, bonus: c.bonus.as_deref().map(duration).transpose()?,
                extra: c.extra.as_ref().map(|v| reader.read(&key, v)).transpose()?,
                bonus_loot: c.bonus_loot.as_ref().map(|v| reader.read(&key, v)).transpose()?,
                key, name: c.name, hidden: c.hidden, category: c.category, quality_scale: c.quality_scale, level: c.level,
                regrow: c.regrow - 1, pollination: c.pollination, tend: c.tend, scale: c.scale, stages: c.stages,
            });
        }
        let mut pots = BTreeMap::new();
        for (uri, p) in src.pots {
            if !reader.resources.find(&uri).is_some_and(|r| reader.resources.get(r).meta.furniture.is_some())
                || p.slots.is_empty() || p.yield_count == 0 || p.capacity == 0
                || !p.scale.is_finite() || p.scale <= 0.0 || (p.initial.is_none() && p.choices.is_empty())
                || p.slots.iter().any(|s| !s.rotation.is_finite() || s.offset.iter().any(|n| !n.is_finite())) {
                return Err(AssetError::Definition(format!("栽培容器 {uri} 的定义无效")));
            }
            let index = |k: &String| keys.get(k).copied().ok_or_else(||
                AssetError::Definition(format!("容器 {uri} 引用了未知作物 {k}")));
            let initial = p.initial.as_ref().map(index).transpose()?;
            let choices = p.choices.iter().map(index).collect::<Result<_>>()?;
            pots.insert(uri, Pot { initial, choices, clear: p.clear, harvest: p.harvest, tending: p.tending,
                yield_count: p.yield_count, capacity: p.capacity, scale: p.scale, slots: p.slots });
        }
        Ok(Some(Self { job: src.job, cooldown: cooldown[0], decay_interval: duration(&src.decay_interval)?,
            decay: src.decay, aura: src.aura, crops, pots }))
    }
}
