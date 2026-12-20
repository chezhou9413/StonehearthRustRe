use crate::i18n::{self as lang, ExpectText as _};
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::defs::{ResourceCatalog, ResourceId};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//核心包只指定各类补剂对应的物品，时长和倍率随物品的增益定义加载。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bindings {
    stamina: String,
    courage: String,
    energy: String,
    strength: String,
    purify: Option<String>,
    #[serde(default)] potions: BTreeMap<String, Potion>,
}

//编号对应客户端的补剂粒子。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[repr(u8)]
pub enum TonicKind {
    Stamina,
    Courage,
    Energy,
    Strength,
    Purify,
    Potion,
}

//即时效果从模组声明读取，属性和加速药水按物品引用的原始增益结算。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Potion {
    Enhance { #[serde(skip_deserializing)] add: [i8; 3], #[serde(skip_deserializing)] limit: u8 },
    Haste { #[serde(skip_deserializing)] speed: f32, #[serde(skip_deserializing)] hp_cap: u16 },
    Joy { thought: String, calories: u8 },
    Forget,
    Recall { radius: u8, sleepiness: u8 },
    Appearance,
}

//按资源编号查找需要消耗的整瓶药剂。
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Tonic {
    pub kind: TonicKind,
    pub item: ResourceId,
    pub hours: f32,
}

//居民属性计算只读取编译好的倍率，无需在派工或移动时查询物品。
#[derive(Clone, Debug, Serialize)]
pub struct Tonics {
    pub items: Vec<Tonic>,
    pub potions: BTreeMap<ResourceId, Potion>,
    pub blocked: Vec<String>,
    pub purify_effect: Option<String>,
    pub stamina: f32,
    pub courage: f32,
    pub muscle: f32,
    pub sleepiness: f32,
    pub diligence: f32,
    pub speed: f32,
}

impl Tonics {
    //验证物品可用于全城，且重复使用只续期。同一实物不能同时配给两种效果。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog,
        thoughts: &super::TraitsAndThoughtsCatalog) -> Result<Self> {
        let bindings: Bindings = registry.definition(vfs, "sh_core:tonics")?;
        let read = |kind, uri: &str| -> Result<(Tonic, Value)> {
            let item = resources.find(uri).ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.we_t_find_city_wide", &[format_args!("{uri}")])))?;
            let doc = registry.load_merged_json(vfs, uri)?;
            let use_data = &doc["entity_data"]["stonehearth:consumable"];
            if use_data["script"] != "stonehearth:consumables:scripts:buff_town" {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.city_wide_supplement_specified", &[format_args!("{uri}")])));
            }
            let buff = &use_data["buff"];
            let buff = buff.as_str().or_else(|| buff.as_array().filter(|rows| rows.len() == 1)?.first()?.as_str())
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.single_gains_should_assigned", &[format_args!("{uri}")])))?;
            let data = registry.load_merged_json(vfs, buff)?;
            let repeat = if kind == TonicKind::Potion { "stack_and_refresh" } else { "renew_duration" };
            if data["repeat_add_action"] != repeat {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.s_city_wide_patch_superimposed", &[format_args!("{buff}"), format_args!("{repeat}")])));
            }
            let hours = data["duration"].as_str().and_then(super::constants::parse_duration_hours)
                .filter(|n| n.is_finite() && *n > 0.0)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.duration_invalid", &[format_args!("{buff}")])))?;
            Ok((Tonic { kind, item, hours }, data))
        };
        let (stamina, s) = read(TonicKind::Stamina, &bindings.stamina)?;
        let (courage, c) = read(TonicKind::Courage, &bindings.courage)?;
        let (energy, e) = read(TonicKind::Energy, &bindings.energy)?;
        let (strength, m) = read(TonicKind::Strength, &bindings.strength)?;
        let mut items = vec![stamina, courage, energy, strength];
        let mut blocked = Vec::new();
        let mut purify_effect = None;
        if let Some(uri) = &bindings.purify {
            let (tonic, value) = read(TonicKind::Purify, uri)?;
            let list = value["disallowed_buffs"].as_array().filter(|rows| !rows.is_empty())
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_clean_up_list", &[format_args!("{uri}")])))?;
            for node in list {
                let id = node.as_str().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.purge_status_invalid", &[format_args!("{uri}")])))?;
                registry.load_merged_json(vfs, id)?;
                blocked.push(id.to_owned());
            }
            purify_effect = value["effect"].as_str().map(str::to_owned);
            items.push(tonic);
        }
        let mut potions = BTreeMap::new();
        for (uri, mut potion) in bindings.potions {
            let invalid = || AssetError::Definition(lang::trf("assets.vanilla.medication_invalid_effects_layers", &[format_args!("{uri}")]));
            let tonic = match &mut potion {
                Potion::Enhance { add, limit } => {
                    let (tonic, data) = read(TonicKind::Potion, &uri)?;
                    *limit = data["max_stacks"].as_u64().and_then(|n| u8::try_from(n).ok()).filter(|&n| n > 0).ok_or_else(invalid)?;
                    for (delta, key) in add.iter_mut().zip(["mind", "body", "spirit"]) {
                        let m = &data["modifiers"][key];
                        *delta = m["add"].as_i64().and_then(|n| i8::try_from(n).ok()).ok_or_else(invalid)?;
                        if *delta < 0 && m["min"] != 1 { return Err(invalid()); }
                    }
                    tonic
                }
                Potion::Haste { speed, hp_cap } => {
                    let (tonic, data) = read(TonicKind::Potion, &uri)?;
                    *speed = multiplier(&data, "speed", &uri)?;
                    *hp_cap = data["modifiers"]["max_health"]["max"].as_u64()
                        .and_then(|n| u16::try_from(n).ok()).filter(|&n| n > 0).ok_or_else(invalid)?;
                    tonic
                }
                Potion::Recall { radius: 0, .. } => return Err(invalid()),
                Potion::Joy { thought, .. } if thoughts.find_thought(thought)
                    .and_then(|id| thoughts.get_thought(id).duration_hours).is_none() => return Err(invalid()),
                _ => {
                    let item = resources.find(&uri).ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.i_t_find_medicine", &[format_args!("{uri}")])))?;
                    Tonic { kind: TonicKind::Potion, item, hours: 0.0 }
                }
            };
            potions.insert(tonic.item, potion);
            items.push(tonic);
        }
        for (i, tonic) in items.iter().enumerate() {
            if items[..i].iter().any(|other| other.item == tonic.item) {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.s_city_wide_patch_organisation", &[format_args!("{}", resources.get(tonic.item).uri)])));
            }
        }
        Ok(Self {
            items, potions, blocked, purify_effect,
            stamina: multiplier(&s, "stamina", &bindings.stamina)?,
            courage: multiplier(&c, "courage", &bindings.courage)?,
            muscle: multiplier(&m, "muscle", &bindings.strength)?,
            sleepiness: multiplier(&e, "sleepiness", &bindings.energy)?,
            diligence: multiplier(&e, "diligence", &bindings.energy)?,
            speed: multiplier(&e, "speed", &bindings.energy)?,
        })
    }

    //库存、地面和服务端执行命令时按同一份清单识别物品。
    pub fn find(&self, item: ResourceId) -> Option<&Tonic> {
        self.items.iter().find(|t| t.item == item)
    }
}

//补剂必须提供对应属性的有效倍率，缺项时直接指出物品和属性名。
fn multiplier(doc: &Value, key: &str, uri: &str) -> Result<f32> {
    doc["modifiers"][key]["multiply"].as_f64().map(|n| n as f32)
        .filter(|n| n.is_finite() && *n > 0.0)
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.remedial_modifiers_multiply_must_positive", &[format_args!("{uri}"), format_args!("{key}")])))
}

impl ResourceCatalog {
    //全城补剂与医护药品使用不同规则。
    pub fn tonics(&self) -> &Tonics {
        &self.vanilla.as_ref().expect_text("assets.vanilla.city_wide_supplement_yet_loaded").tonics
    }
}
