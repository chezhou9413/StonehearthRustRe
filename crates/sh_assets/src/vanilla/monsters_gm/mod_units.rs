use serde_json::Value;

use super::{MonsterModifiers, MonsterTuningDef, MonstersAndGmCatalog, ScaledNumber, TableReader};
use crate::error::{AssetError, Result};
use crate::i18n::resolve_text;
use crate::vanilla::enemy_moves::EnemyMoves;

//模组清单可追加的单位声明：kind=monster/critter，entity 是实体别名，base 是沿用行为的基础怪物。
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModUnitDef {
    pub kind: String,
    pub entity: String,
    #[serde(default)]
    pub base: Option<String>,
    //模组自带的调校文件，读取其中的属性、装备与掉落；缺省沿用实体自身字段。
    #[serde(default)]
    pub tuning: Option<String>,
    pub difficulty: Option<[MonsterModifiers; 3]>,
    //中文字典之外的直接显示名覆盖，用于同模型多阶段的怪物。
    #[serde(default)]
    pub name: Option<String>,
    //实体没有装备表时由清单补充主手武器。
    #[serde(default)]
    pub weapon: Option<String>,
    //能攻击的宠物：在创造栏里可调属性与升级，放出来会主动攻击附近的敌人。
    #[serde(default)]
    pub attack: bool,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub aquatic: bool,
    pub idle: Option<String>,
    pub run: Option<String>,
    pub variant: Option<String>,
    pub summon: Option<Summon>,
    pub attack_clip: Option<String>,
    #[serde(default)]
    pub effects: std::collections::BTreeMap<String, UnitEffect>,
}

//骨骼留空时使用脚下位置，挂点特效随实体动作同步采样。
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct UnitEffect {
    pub source: String,
    pub bone: Option<String>,
}

//普通玩法的调用入口、费用和数量均由单位包声明。
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Summon {
    pub action: String,
    pub item: String,
    pub count: u16,
    pub radius: u8,
    pub limit: u8,
}

//模组怪物在创造物品栏与渲染时使用的真实定义，战斗数值已同步写入怪物模板表。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ModMonsterDef {
    pub key: String,
    pub entity: String,
    pub tuning_key: String,
    #[serde(skip)]
    pub display_name: String,
    pub model: String,
    pub models: Vec<String>,
    pub rig: String,
    pub idle: String,
    pub run: String,
    pub scale: f32,
    pub base_kind: String,
    pub max_health: f32,
    pub armor: f32,
    pub speed: f32,
}

//模组中立活体（螃蟹、海龟等）的外观、骨架和基础速度。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ModCritterDef {
    pub key: String,
    pub entity: String,
    #[serde(skip)]
    pub display_name: String,
    pub model: String,
    pub models: Vec<String>,
    pub rig: String,
    pub idle: String,
    pub run: String,
    pub scale: f32,
    pub speed: f32,
    pub attack: bool,
    pub aquatic: bool,
    pub profile: crate::modifiers::companion::Companion,
    pub attack_clip: Option<String>,
    pub max_health: f32,
    pub power: f32,
    pub armor: f32,
}

struct UnitLook {
    display_name: String,
    models: Vec<String>,
    rig: String,
    idle: String,
    run: String,
    scale: Option<f32>,
}

fn number(value: &Value, key: &str, default: f32) -> f32 {
    value
        .get(key)
        .and_then(|v| v.get("value").or_else(|| v.get("base")).and_then(Value::as_f64).or_else(|| v.as_f64()))
        .map(|n| n as f32)
        .filter(|n| n.is_finite())
        .unwrap_or(default)
}

//读取实体合并后的展示名、模型列表、骨架和默认动作路径。
fn look_unit(reader: &TableReader<'_>, unit: &ModUnitDef) -> Result<(Value, UnitLook)> {
    let entity = unit.entity.as_str();
    let (vfs, registry) = (reader.vfs, reader.registry);
    let doc = registry.load_merged_json(vfs, entity)?;
    let parts = &doc["components"];
    let name = doc["entity_data"]["stonehearth:catalog"]["display_name"]
        .as_str()
        .map(resolve_text)
        .unwrap_or_else(|| entity.to_owned());
    let variant = unit.variant.as_deref().or_else(|| parts["render_info"]["model_variant"].as_str()).unwrap_or("default");
    //部分模组实体标了 model_variant（如女性骷髅标 female），模型却仍只写在 default 下。
    let variants = &parts["model_variants"];
    let chosen = variants.get(variant).filter(|v| v.get("models").is_some())
        .unwrap_or(&variants["default"]);
    let node = &chosen["models"][0];
    let mut models = Vec::new();
    if let Some(list) = node.get("items").and_then(Value::as_array).or_else(|| node.as_array()) {
        for entry in list {
            let raw = entry.as_str().ok_or_else(|| AssetError::Definition(format!("{entity} 模型列表要求路径")))?;
            models.push(registry.resolve_uri(raw, "")?);
        }
    } else if let Some(raw) = node.as_str() {
        models.push(registry.resolve_uri(raw, "")?);
    }
    for path in &models {
        if !vfs.contains_file(path) { return Err(AssetError::Definition(format!("{entity} 模型不存在，{path}"))); }
    }
    if models.is_empty() {
        return Err(AssetError::Definition(format!("模组单位缺少模型：{entity}")));
    }
    let table = parts["render_info"]["animation_table"]
        .as_str()
        .ok_or_else(|| AssetError::Definition(format!("模组单位缺少动作表：{entity}")))?;
    let table_path = registry.resolve_uri(table, "")?;
    let json = registry.entity_json_path_in(vfs, &table_path).into_owned();
    let rig_doc = registry.load_merged_json(vfs, &json)?;
    let anim_root = registry.resolve_uri(
        rig_doc["animation_root"]
            .as_str()
            .ok_or_else(|| AssetError::Definition(format!("模组骨架缺少动作目录：{json}")))?,
        "",
    )?;
    //部分模组骨架（如暗烛节蝙蝠）用 idle.json 而非 idle_breathe.json 作为待机动作。
    let breathe = format!("{anim_root}/idle_breathe.json");
    let idle = if vfs.contains_file(&breathe) { breathe } else { format!("{anim_root}/idle.json") };
    let idle = unit.idle.as_deref().map(|path| registry.resolve_uri(path, "")).transpose()?.unwrap_or(idle);
    let run = unit.run.as_deref().map(|path| registry.resolve_uri(path, "")).transpose()?
        .unwrap_or_else(|| format!("{anim_root}/run.json"));
    if !vfs.contains_file(&idle) || !vfs.contains_file(&run) {
        return Err(AssetError::Definition(format!("模组骨架缺少待机/移动动作：{json}")));
    }
    let scale = parts["render_info"]["scale"].as_f64().map(|n| n as f32);
    Ok((doc, UnitLook { display_name: name, models, rig: json, idle, run, scale }))
}

//按槽位收集主手与技能装备，调校表和清单可补充实体缺少的武器。
fn collect_gear(reader: &TableReader<'_>, doc: &Value, tuning: Option<&Value>, unit: &ModUnitDef) -> Result<(String, Vec<String>)> {
    let mut main: Option<String> = None;
    let mut skills = Vec::new();
    if let Some(items) = doc["components"]["stonehearth:equipment"]["items"].as_array() {
        for item in items {
            let Some(uri) = item.as_str() else { continue };
            let piece = reader.registry.load_merged_json(reader.vfs, uri)?;
            let slot = piece["components"]["stonehearth:equipment_piece"]["slot"].as_str().unwrap_or("");
            if slot == "mainhand" && main.is_none() {
                main = Some(uri.to_owned());
            } else if slot == "skills" {
                skills.push(uri.to_owned());
            }
        }
    }
    if main.is_none() && let Some(weapons) = tuning.and_then(|t| t.get("equipment")).and_then(|e| e.get("weapon")) {
        let list = weapons.as_array().map_or_else(|| std::slice::from_ref(weapons), |a| a.as_slice());
        for w in list.iter().filter_map(Value::as_str) {
            let piece = reader.registry.load_merged_json(reader.vfs, w)?;
            let slot = piece["components"]["stonehearth:equipment_piece"]["slot"].as_str().unwrap_or("mainhand");
            if slot == "skills" { skills.push(w.to_owned()); }
            else if main.is_none() { main = Some(w.to_owned()); }
        }
    }
    if main.is_none() && let Some(w) = &unit.weapon {
        main = Some(w.clone());
    }
    let main = main.ok_or_else(|| AssetError::Definition(format!("模组怪物缺少主手武器：{}", unit.entity)))?;
    Ok((main, skills))
}

impl MonstersAndGmCatalog {
    //按最终合并顺序登记，重复或无法解析的单位在开局前报出具体别名。
    pub(super) fn load_mod_units(&mut self, reader: &TableReader<'_>, modes: &[super::difficulty::Difficulty; 3]) -> Result<()> {
        let units = &reader.resources.creatures.mod_units;
        let mut keys = std::collections::HashSet::new();
        for (index, unit) in units.iter().enumerate() {
            let uri = &unit.entity;
            if index >= usize::from(u16::MAX) || uri.is_empty() || !keys.insert(uri) {
                return Err(AssetError::Definition(format!("sh_core:creature_combat.mod_units[{index}] 单位重复、为空或过多，{uri}")));
            }
            if let Some(rule) = &unit.summon {
                let r = reader.resources;
                if !(1..=32).contains(&rule.radius) || !(1..=64).contains(&rule.limit)
                    || rule.count == 0 || r.find(&rule.item).is_none()
                    || !r.native.hooks(crate::native::Point::Action).iter().any(|h| h.def.id == rule.action) {
                    return Err(AssetError::Definition(format!("{uri} 召唤动作、费用、距离或存活数量无效")));
                }
            }
            for fx in unit.effects.values() {
                let effect = reader.registry.load_merged_json(reader.vfs, &fx.source)?;
                if !effect["tracks"].is_object() || fx.bone.as_deref() == Some("") {
                    return Err(AssetError::Definition(format!("{uri} 的攻击特效轨道或挂点无效，{}", fx.source)));
                }
            }
            let result = match unit.kind.as_str() {
                "monster" => self.load_mod_monster(reader, unit, modes),
                "critter" => self.load_mod_critter(reader, unit),
                other => Err(AssetError::Definition(format!("不支持的单位类型 {other}"))),
            };
            result.map_err(|e| AssetError::Definition(format!("sh_core:creature_combat.mod_units[{index}] {uri}，{e}")))?;
        }
        Ok(())
    }

    //编译敌对单位的调校、动作和掉落。
    fn load_mod_monster(&mut self, reader: &TableReader<'_>, unit: &ModUnitDef, modes: &[super::difficulty::Difficulty; 3]) -> Result<()> {
        let (doc, look) = look_unit(reader, unit)?;
        let parts = &doc["components"];
        let tuning_doc = match &unit.tuning {
            Some(uri) => Some(reader.registry.load_merged_json(reader.vfs, uri)?),
            None => None,
        };
        let (weapon, skills) = collect_gear(reader, &doc, tuning_doc.as_ref(), unit)?;
        let tuning_key = format!("mod/{}", unit.entity.replace(':', "/"));
        let difficulty = unit.difficulty.unwrap_or_else(|| std::array::from_fn(|i| modes[i].for_template(&tuning_key)));
        if difficulty.iter().any(|n| !(0.01..=100.0).contains(&n.health)
            || !(0.0..=100.0).contains(&n.armor) || !(0.0..=100.0).contains(&n.weapon)) {
            return Err(AssetError::Definition(format!("单位 {} 的难度属性倍率无效", unit.entity)));
        }
        let mut equipment = serde_json::Map::new();
        equipment.insert("weapon".to_owned(), Value::String(weapon));
        if !skills.is_empty() {
            equipment.insert("abilities".to_owned(), Value::Array(skills.into_iter().map(Value::String).collect()));
        }
        let gear = serde_json::json!({ "equipment": equipment });
        let moves = EnemyMoves::read(reader.vfs, reader.registry, &tuning_key, &gear, Some((&unit.entity, &doc)))?;
        if moves.clips().next().is_none() && moves.shots().next().is_none() {
            return Err(AssetError::Definition(format!("模组怪物没有可用的战斗动作：{}", unit.entity)));
        }
        if unit.attack_clip.is_some() || unit.effects.keys().any(|key|
            !moves.clips().any(|(action, _)| action.effect() == key)) {
            return Err(AssetError::Definition("敌人动作由武器指定，特效必须绑定已加载的近战动作名".into()));
        }
        let loot_drops = match parts.get("stonehearth:loot_drops") {
            Some(table) => Some(reader.read(&unit.entity, table)?),
            None => match (&unit.tuning, tuning_doc.as_ref()) {
                (Some(tuning_uri), Some(doc)) => doc.get("loot_drops").map(|table| reader.read(tuning_uri, table)).transpose()?,
                _ => None,
            },
        };
        let fixed = |base: f32| ScaledNumber { base, increase_by: 0.0, interval: 0.0, max_val: base };
        let entity_attrs = &parts["stonehearth:attributes"];
        let attrs = tuning_doc.as_ref().and_then(|d| d.get("attributes")).filter(|a| a.is_object()).unwrap_or(entity_attrs);
        let max_health = number(attrs, "max_health", 100.0);
        let muscle = number(attrs, "muscle", 0.0);
        let exp_reward = number(attrs, "exp_reward", 0.0);
        let menace = number(attrs, "menace", 10.0);
        let courage = number(attrs, "courage", 50.0);
        let speed = number(attrs, "speed", 80.0);
        let armor = number(attrs, "additive_armor_modifier", 0.0);
        let armor_multiplier = number(attrs, "multiplicative_armor_modifier", 1.0).max(0.0);
        let scale = tuning_doc.as_ref().and_then(|d| d.get("scale")).and_then(Value::as_f64)
            .map(|n| n as f32).or(look.scale).unwrap_or(0.10);
        let display_name = unit.name.as_deref().map(resolve_text).unwrap_or_else(|| look.display_name.clone());
        let base_kind = unit.base.clone().unwrap_or_else(|| "entling".to_owned());
        if !matches!(base_kind.as_str(), "entling" | "mimic_chest" | "loot_chest_fake" | "boar" | "cougar" |
            "zilla" | "alligator" | "alligator_bonehide" | "wolf" | "bear" | "mire_hound" | "little_stone_golem" |
            "geode_imp" | "stone_golem" | "basalt_warden" | "dragon" | "kobold_archer" | "entling_mage") {
            return Err(AssetError::Definition(format!("未登记的战斗原型 {base_kind}")));
        }
        if self.monsters.contains_key(&tuning_key) || max_health <= 0.0 || scale <= 0.0 || speed < 0.0 {
            return Err(AssetError::Definition(format!("模板重复或生命、比例、移速无效，{tuning_key}")));
        }
        self.monsters.insert(
            tuning_key.clone(),
            MonsterTuningDef {
                key: tuning_key.clone(),
                population: String::new(),
                display_name: display_name.clone(),
                max_health: fixed(max_health),
                muscle: fixed(muscle),
                exp_reward: fixed(exp_reward),
                menace,
                courage: fixed(courage),
                target_armor: 1.0,
                difficulty,
                speed,
                armor,
                military: None,
                armor_multiplier,
                scale: Some(scale),
                moves,
                loot_drops,
            },
        );
        self.spawn_models.insert(tuning_key.clone(), look.models.clone());
        let model = look.models[0].clone();
        self.mod_monsters.push(ModMonsterDef {
            key: unit.entity.clone(),
            entity: unit.entity.clone(),
            tuning_key,
            display_name,
            model,
            models: look.models,
            rig: look.rig,
            idle: look.idle,
            run: look.run,
            scale,
            base_kind,
            max_health,
            armor,
            speed,
        });
        Ok(())
    }

    //按模板名或本单位别名复用战斗配置。
    fn load_mod_critter(&mut self, reader: &TableReader<'_>, unit: &ModUnitDef) -> Result<()> {
        let (doc, look) = look_unit(reader, unit)?;
        let attrs = &doc["components"]["stonehearth:attributes"];
        let speed = number(attrs, "speed", 20.0);
        let max_health = number(attrs, "max_health", 50.0);
        let power = number(attrs, "muscle", 6.0);
        let armor = number(attrs, "additive_armor_modifier", 0.0);
        let scale = look.scale.unwrap_or(0.15);
        let model = look.models[0].clone();
        let profiles = &reader.resources.modifiers.companions;
        let profile = match &unit.profile {
            Some(id) => profiles.get(id).ok_or_else(|| AssetError::Definition(format!("未定义战宠配置 {id}")))?.clone(),
            None => profiles.get(&unit.entity).cloned().unwrap_or_default(),
        };
        profile.validate(&unit.entity)?;
        if max_health <= 0.0 || scale <= 0.0 || speed < 0.0 || unit.aquatic && unit.attack {
            return Err(AssetError::Definition("单位生命、比例或移速无效，水生单位不支持陆地追击".into()));
        }
        let attack_clip = unit.attack_clip.as_deref().map(|path| reader.registry.resolve_uri(path, "")).transpose()?;
        if attack_clip.as_ref().is_some_and(|path| !reader.vfs.contains_file(path))
            || unit.effects.keys().any(|s| s != "attack") || !unit.attack && (!unit.effects.is_empty() || attack_clip.is_some()) {
            return Err(AssetError::Definition("战宠攻击剪辑路径无效或特效没有绑定到 attack".into()));
        }
        self.mod_critters.push(ModCritterDef {
            attack_clip,
            key: unit.entity.clone(),
            entity: unit.entity.clone(),
            display_name: unit.name.as_deref().map(resolve_text).unwrap_or(look.display_name),
            model,
            models: look.models,
            rig: look.rig,
            idle: look.idle,
            run: look.run,
            scale,
            speed,
            attack: unit.attack, profile, aquatic: unit.aquatic,
            max_health,
            power,
            armor,
        });
        Ok(())
    }

    //按模型路径反查模组单位骨架，供客户端按真实骨架播放动作。
    pub fn mod_unit_rig(&self, model: &str) -> Option<(&str, &str, &str)> {
        for m in &self.mod_monsters {
            if m.models.iter().any(|p| p == model) {
                return Some((&m.rig, &m.idle, &m.run));
            }
        }
        for c in &self.mod_critters {
            if c.models.iter().any(|p| p == model) {
                return Some((&c.rig, &c.idle, &c.run));
            }
        }
        None
    }
}
