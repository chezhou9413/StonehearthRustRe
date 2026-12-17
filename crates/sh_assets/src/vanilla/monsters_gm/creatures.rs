use super::{MonsterTuningDef, ScaledNumber, TableReader, resolve_text};
use std::collections::{BTreeMap, HashMap};
use crate::error::{AssetError, Result};
use crate::vanilla::enemy_moves::EnemyMoves;

//特殊物种的任务模板与直接生成的实体共用近战、骨架和音效读取流程。
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Creatures {
    pub templates: HashMap<String, String>,
    pub entities: Vec<String>,
}

//同一基础模型可以叠加多组独立外观，每组只选一个部件。
#[derive(Debug, Clone, PartialEq)]
pub struct BodyVariants {
    pub rig: String,
    pub groups: Vec<Vec<String>>,
}

impl Creatures {
    //同一物种的多个遭遇共用一份实体定义，独立实体同时读取战斗属性和外观。
    pub(super) fn load_entities(&self, reader: &TableReader<'_>, catalog: &mut super::MonstersAndGmCatalog) -> Result<()> {
        let (registry, vfs) = (reader.registry, reader.vfs);
        let mut sources = BTreeMap::new();
        for uri in self.templates.values() { sources.insert(uri, false); }
        for uri in &self.entities { sources.insert(uri, true); }
        for (uri, standalone) in sources {
            let doc = registry.load_merged_json(vfs, uri)?;
            if standalone {
                catalog.monsters.insert(uri.clone(), MonsterTuningDef::from_entity(reader, uri, &doc)?);
            }
            let parts = &doc["components"];
            let Some(models) = parts["model_variants"]["default"]["models"].as_array() else { continue };
            let Some(base) = models.first().and_then(serde_json::Value::as_str) else { continue };
            let invalid = || AssetError::Definition(format!("{uri} 的外观候选或骨架路径无效"));
            let mut groups = Vec::new();
            for group in models.iter().skip(1).filter(|v| v["type"] == "one_of") {
                let choices = group["items"].as_array().filter(|g| !g.is_empty()).ok_or_else(invalid)?;
                let mut paths = Vec::with_capacity(choices.len());
                for choice in choices {
                    let path = registry.resolve_uri(choice.as_str().ok_or_else(invalid)?, "")?;
                    if !vfs.contains_file(&path) { return Err(AssetError::NotFound(path)); }
                    paths.push(path);
                }
                groups.push(paths);
            }
            if groups.is_empty() { continue; }
            let table = parts["render_info"]["animation_table"].as_str().ok_or_else(invalid)?;
            let path = registry.resolve_uri(table, "")?;
            let rig = registry.entity_json_path_in(vfs, &path).into_owned();
            let base = registry.resolve_uri(base, "")?;
            let body = BodyVariants { rig, groups };
            if catalog.body_variants.get(&base).is_some_and(|other| other != &body) {
                return Err(AssetError::Definition(format!("{base} 对应了冲突的怪物外观定义")));
            }
            catalog.body_variants.insert(base, body);
        }
        Ok(())
    }
}

impl MonsterTuningDef {
    //装备与固有护甲相加后乘倍率，负修正只能抵消防护。
    pub fn defense(&self, id: u32, innate_multiplier: f32) -> f32 {
        ((self.armor * innate_multiplier + self.moves.gear_armor(id)) * self.armor_multiplier).round().max(0.0)
    }

    //没有独立模板的物种从实体取得属性、装备和掉落。
    fn from_entity(reader: &TableReader<'_>, uri: &str, doc: &serde_json::Value) -> Result<Self> {
        let (vfs, registry) = (reader.vfs, reader.registry);
        let parts = &doc["components"];
        let invalid = |key: &str| AssetError::Definition(format!("战斗实体 {uri} 的 {key} 无效"));
        let number = |v: &serde_json::Value, key: &str| v.as_f64().map(|n| n as f32)
            .filter(|v| v.is_finite()).ok_or_else(|| invalid(key));
        let attr = |key: &str| number(&parts["stonehearth:attributes"][key]["value"], key);
        let fixed = |base| ScaledNumber { base, increase_by: 0.0, per_net_worth: 0.0, max_val: base };
        let items = parts["stonehearth:equipment"]["items"].as_array().ok_or_else(|| invalid("equipment.items"))?;
        let attributes = &parts["stonehearth:attributes"];
        let mut armor = attributes.get("additive_armor_modifier").map(|_| attr("additive_armor_modifier")).transpose()?.unwrap_or(0.0);
        let armor_multiplier = attributes.get("multiplicative_armor_modifier")
            .map(|_| attr("multiplicative_armor_modifier")).transpose()?.unwrap_or(1.0);
        let mut main = None;
        for item in items {
            let key = item.as_str().ok_or_else(|| invalid("equipment.items"))?;
            let piece = registry.load_merged_json(vfs, key)?;
            if piece["components"]["stonehearth:equipment_piece"]["slot"] == "mainhand" {
                main = Some(key);
            } else if let Some(value) = piece["entity_data"]["stonehearth:combat:armor_data"].get("base_damage_reduction") {
                armor += number(value, "base_damage_reduction")?;
            }
        }
        let weapon = main.ok_or_else(|| invalid("mainhand"))?;
        let gear = serde_json::json!({ "equipment": { "weapon": weapon } });
        let moves = EnemyMoves::read(vfs, registry, uri, &gear, Some(uri))?;
        if moves.melee(0).is_none() || moves.clips().next().is_none() {
            return Err(invalid("近战动作"));
        }
        let loot_drops = parts.get("stonehearth:loot_drops").map(|table| reader.read(uri, table)).transpose()?;
        let label = doc["entity_data"]["stonehearth:catalog"]["display_name"].as_str().ok_or_else(|| invalid("display_name"))?;
        Ok(Self {
            key: uri.to_owned(), display_name: resolve_text(label), moves, armor, armor_multiplier, loot_drops,
            max_health: fixed(attr("max_health")?), muscle: fixed(attr("muscle")?), exp_reward: fixed(attr("exp_reward")?),
            menace: attr("menace")?, courage: fixed(attr("courage")?), speed: attr("speed")?,
            target_armor: 1.0, difficulty: Default::default(),
            scale: Some(number(&parts["render_info"]["scale"], "scale")?),
        })
    }
}
