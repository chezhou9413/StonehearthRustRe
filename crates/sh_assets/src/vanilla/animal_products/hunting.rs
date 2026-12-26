use crate::i18n as lang;
use super::{AssetError, LootTable, Result, TableReader, Value};
use crate::vanilla::jobs::BattleRules;
use serde::Serialize;

//只有带避险和逃跑行为的动物才会主动躲开来者。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Avoidance {
    pub courage: f32,
    pub sight: f32,
    pub min_distance: f32,
    pub max_distance: f32,
    pub avoid_neutral: bool,
}

//捕兽可额外收获物资，击杀掉落由捕兽和直接狩猎共用。
#[derive(Debug, Clone, Serialize)]
pub struct HuntSpecies {
    pub max_health: f32,
    pub speed: f32,
    pub menace: f32,
    pub avoidance: Option<Avoidance>,
    pub trap_harvest: Option<LootTable>,
    pub loot: LootTable,
}

impl HuntSpecies {
    //加载时解析合并后的行为包和视野，避险判定不再查找资源标识。
    pub(in crate::vanilla) fn read(reader: &TableReader<'_>, uri: &str, doc: &Value) -> Result<Self> {
        let components = &doc["components"];
        let data = &doc["entity_data"];
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.wildlife_s_invalid", &[format_args!("{uri}"), format_args!("{key}")]));
        let number = |value: &Value, key: &str, allow_zero: bool| {
            value.as_f64().map(|n| n as f32)
                .filter(|n| n.is_finite() && (*n > 0.0 || (allow_zero && *n == 0.0)))
                .ok_or_else(|| invalid(key))
        };
        let attribute = |key: &str, allow_zero| number(&components["stonehearth:attributes"][key]["value"], key, allow_zero);
        let packs = data["stonehearth:ai_packs"]["packs"].as_array();
        let has = |name: &str| packs.is_some_and(|list| list.iter().any(|p| p == name));
        let avoidance = if has("stonehearth:ai_pack:wimpy") && has("stonehearth:ai_pack:panic:flee") {
            let observer = &data["stonehearth:observers:avoid_threatening_entities"];
            let min_distance = number(&observer["min_avoidance_distance"], "min_avoidance_distance", false)?;
            let max_distance = number(&observer["max_avoidance_distance"], "max_avoidance_distance", false)?;
            if max_distance < min_distance { return Err(invalid("max_avoidance_distance")); }
            Some(Avoidance {
                courage: attribute("courage", true)?,
                sight: BattleRules::sight(doc, uri)?,
                min_distance,
                max_distance,
                avoid_neutral: observer["treat_neutral_as_hostile"].as_bool().unwrap_or(false),
            })
        } else { None };
        Ok(Self {
            max_health: attribute("max_health", false)?,
            speed: attribute("speed", false)?,
            menace: attribute("menace", true)?,
            avoidance,
            trap_harvest: data.get("stonehearth:harvest_beast_loot_table")
                .map(|table| reader.read(uri, table)).transpose()?,
            loot: reader.read(uri, &components["stonehearth:loot_drops"])?,
        })
    }
}
