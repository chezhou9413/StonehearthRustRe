use crate::i18n as lang;
use super::{MonsterTuningDef, ScaledNumber, TableReader, resolve_text};
use std::collections::{BTreeMap, HashMap};
use crate::error::{AssetError, Result};
use crate::vanilla::enemy_moves::EnemyMoves;

//特殊物种的任务模板与直接生成的实体共用近战、骨架和音效读取流程。
#[derive(Debug, Default, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Creatures {
    pub early_hard_raid: EarlyRaid,
    pub(super) templates: HashMap<String, String>,
    pub(super) entities: Vec<String>,
    #[serde(default)]
    pub spawns: BTreeMap<String, SpawnDef>,
    #[serde(default)]
    pub spawn_chance: Option<[f32; 3]>,
    //模组扩展单位（怪物/中立活体）声明，由引擎按实体 JSON 解析成可生成目录。
    #[serde(default)]
    pub mod_units: Vec<super::ModUnitDef>,
}

//困难模式小型城镇的普通袭击倍率，剧情首领不使用。
#[derive(Debug, Default, Clone, Copy, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct EarlyRaid {
    pub max_population: usize,
    pub health: f32,
    pub attack: f32,
}

//掉落实体的战斗形态与属性模板分别声明，多种外观可以共用同一份调校。
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnDef {
    pub role: crate::vanilla::raids::PartyRole,
    pub tuning: String,
    #[serde(default)]
    pub entity_model: bool,
    pub idle_clip: Option<String>,
    pub run_clip: Option<String>,
    pub outfit: Option<String>,
    pub outfit_variant: Option<String>,
}

//同一战斗形态的变种可以指定自己的模型和基础动作。
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnRig {
    pub rig: String,
    pub idle: String,
    pub run: String,
}

impl super::MonstersAndGmCatalog {
    //只在加载时展开模型和骨架引用，运行时按实体编号稳定选取。
    pub(super) fn read_spawn_model(&mut self, reader: &TableReader<'_>, uri: &str,
        doc: &serde_json::Value, rig: Option<&str>) -> Result<()> {
        let (registry, vfs) = (reader.registry, reader.vfs);
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.entities_encountering_invalid_model_action", &[format_args!("{uri}")]));
        let rig = rig.ok_or_else(invalid)?;
        let table = registry.load_merged_json(vfs, rig)?;
        let root = registry.resolve_uri(table["animation_root"].as_str().ok_or_else(invalid)?, "")?;
        let spec = &reader.resources.creatures.spawns[uri];
        let clips = SpawnRig {
            rig: rig.into(),
            idle: spec.idle_clip.clone().unwrap_or_else(|| format!("{root}/idle_breathe.json")),
            run: spec.run_clip.clone().unwrap_or_else(|| format!("{root}/run.json")),
        };
        for path in [&clips.idle, &clips.run] {
            if !vfs.contains_file(path) { return Err(AssetError::NotFound(path.clone())); }
        }
        let mut models = |model: &serde_json::Value| -> Result<Vec<String>> {
            let choices = if model["type"] == "one_of" {
                model["items"].as_array().filter(|items| !items.is_empty()).ok_or_else(invalid)?.as_slice()
            } else { std::slice::from_ref(model) };
            let mut paths = Vec::with_capacity(choices.len());
            for entry in choices {
                let path = registry.resolve_uri(entry.as_str().ok_or_else(invalid)?, "")?;
                if !vfs.contains_file(&path) { return Err(AssetError::NotFound(path)); }
                if self.spawn_rigs.get(&path).is_some_and(|other| other != &clips) {
                    return Err(AssetError::Definition(lang::trf("assets.vanilla.corresponds_different_encounters", &[format_args!("{path}")])));
                }
                self.spawn_rigs.insert(path.clone(), clips.clone());
                paths.push(path);
            }
            Ok(paths)
        };
        let body = models(&doc["components"]["model_variants"]["default"]["models"][0])?;
        if let Some(outfit) = &spec.outfit {
            let item = registry.load_merged_json(vfs, outfit)?;
            let variant = spec.outfit_variant.as_deref().unwrap_or("default");
            let clothes = models(&item["components"]["model_variants"][variant]["models"][0])?;
            self.spawn_outfits.insert(uri.to_owned(), clothes);
        }
        self.spawn_models.insert(uri.to_owned(), body);
        Ok(())
    }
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
        let early = self.early_hard_raid;
        if early.max_population == 0 || ![early.health, early.attack].into_iter().all(|v| v.is_finite() && v > 0.0) {
            return Err(AssetError::Definition("sh_core:creature_combat.early_hard_raid 需要正数人口上限、生命和攻击倍率".into()));
        }
        let (registry, vfs) = (reader.registry, reader.vfs);
        let mut sources = BTreeMap::new();
        for uri in self.templates.values() { sources.insert(uri, false); }
        for (uri, spawn) in &self.spawns {
            if spawn.entity_model { sources.insert(uri, false); }
        }
        for uri in &self.entities { sources.insert(uri, true); }
        for (uri, standalone) in sources {
            let doc = registry.load_merged_json(vfs, uri)?;
            if standalone {
                catalog.monsters.insert(uri.clone(), MonsterTuningDef::from_entity(reader, uri, &doc)?);
            }
            let parts = &doc["components"];
            let Some(models) = parts["model_variants"]["default"]["models"].as_array() else { continue };
            let Some(base) = models.first().and_then(serde_json::Value::as_str) else { continue };
            let invalid = || AssetError::Definition(lang::trf("assets.vanilla.appearance_candidate_skeleton_path_invalid", &[format_args!("{uri}")]));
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
                return Err(AssetError::Definition(lang::trf("assets.vanilla.s_definition_appearance_monster_conflict", &[format_args!("{base}")])));
            }
            catalog.body_variants.insert(base, body);
        }
        Ok(())
    }
}

impl MonsterTuningDef {
    //装备与固有护甲相加后乘倍率，负修正只能抵消防护。
    pub fn defense(&self, id: u32, innate_multiplier: f32, score: u32) -> f32 {
        let innate = self.military.as_ref().map_or(self.armor, |(_, armor)| armor.evaluate(score));
        ((innate * innate_multiplier + self.moves.gear_armor(id)) * self.armor_multiplier).round().max(0.0)
    }

    //没有独立模板的物种从实体取得属性、装备和掉落。
    fn from_entity(reader: &TableReader<'_>, uri: &str, doc: &serde_json::Value) -> Result<Self> {
        let (vfs, registry) = (reader.vfs, reader.registry);
        let parts = &doc["components"];
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.combat_entities_s_invalid", &[format_args!("{uri}"), format_args!("{key}")]));
        let number = |v: &serde_json::Value, key: &str| v.as_f64().map(|n| n as f32)
            .filter(|v| v.is_finite()).ok_or_else(|| invalid(key));
        let attr = |key: &str| number(&parts["stonehearth:attributes"][key]["value"], key);
        let fixed = |base| ScaledNumber { base, increase_by: 0.0, interval: 0.0, max_val: base };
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
        let moves = EnemyMoves::read(vfs, registry, uri, &gear, Some((uri, doc)))?;
        if moves.melee(0).is_none() || moves.clips().next().is_none() {
            return Err(invalid(lang::tr("assets.vanilla.melee_action")));
        }
        let loot_drops = parts.get("stonehearth:loot_drops").map(|table| reader.read(uri, table)).transpose()?;
        let label = doc["entity_data"]["stonehearth:catalog"]["display_name"].as_str().ok_or_else(|| invalid("display_name"))?;
        Ok(Self {
            key: uri.to_owned(), display_name: resolve_text(label), moves, armor, armor_multiplier, loot_drops, military: None,
            population: doc["sh_core:population"].as_str().unwrap_or_default().to_owned(),
            max_health: fixed(attr("max_health")?), muscle: fixed(attr("muscle")?), exp_reward: fixed(attr("exp_reward")?),
            menace: attr("menace")?, courage: fixed(attr("courage")?), speed: attr("speed")?,
            target_armor: 1.0, difficulty: Default::default(),
            scale: Some(number(&parts["render_info"]["scale"], "scale")?),
        })
    }
}
