use crate::i18n as lang;
use std::collections::HashMap;

use serde_json::Value;

use crate::defs::{ResourceDef, ResourceId};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//生食、烹饪原料与腐坏物都可能有腐败规则，能否分餐由食物定义独立决定。
#[derive(Clone, Debug, serde::Serialize)]
pub struct DecaySpec {
    pub initial: [u32; 2],
    pub rotten: Option<ResourceId>,
    pub flies: bool,
    pub trigger: Option<u32>,
    pub model: Option<String>,
    #[serde(skip)]
    pub description: Option<String>,
    //有专用容器标签时优先使用对应倍率。
    pub any_storage_modifier: f32,
    pub storage_modifiers: Vec<(String, f32)>,
    #[serde(skip)]
    alias: Option<String>,
}

impl DecaySpec {
    //查询单个储存标签对应的腐坏倍率。
    pub fn storage_factor(&self, tag: &str) -> Option<f32> {
        self.storage_modifiers.iter().find(|(name, _)| name == tag).map(|(_, factor)| *factor)
    }

    //临近变质只有一档，部分物品只替换描述。
    pub(super) fn read(vfs: &ModVfs, registry: &ModRegistry, doc: &Value, path: &str) -> Option<Box<Self>> {
        let data = doc.pointer("/entity_data/stonehearth:food_decay")?;
        let initial = &data["initial_decay"];
        let interval = if initial.is_null() {
            [10, 10]
        } else if let Some(duration) = initial.as_str() {
            [super::constants::parse_duration_hours(duration).unwrap_or_default() as u32; 2]
        } else {
            ["min", "max"].map(|key| initial[key].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0))
        };
        let stage = &data["decay_stages"]["decay_1"];
        let model = stage["model_variant"].as_str()
            .and_then(|name| super::items::variant_qb_path(vfs, registry, doc, path, name));
        Some(Box::new(Self {
            initial: interval,
            alias: data["rotten_entity_alias"].as_str().map(str::to_owned),
            rotten: None,
            flies: doc["components"]["effect_list"]["default"] == "stonehearth:effects:rotten_food",
            trigger: stage["trigger_decay_value"].as_u64().and_then(|n| u32::try_from(n).ok()),
            model,
            description: stage["description"].as_str().map(crate::i18n::resolve_text),
            any_storage_modifier: data.get("any_storage_modifier").map_or(1.0, |v| v.as_f64().unwrap_or(f64::NAN)) as f32,
            storage_modifiers: data["storage_modifiers"].as_object().map(|map| map.iter()
                .filter_map(|(k, v)| v.as_f64().map(|x| (k.clone(), x as f32))).collect()).unwrap_or_default(),
        }))
    }

    //物品目录完整后再绑定腐坏形态，模拟时直接使用编号。
    pub(super) fn bind(items: &mut [ResourceDef], ids: &HashMap<String, ResourceId>) -> Result<()> {
        for item in items {
            let Some(spec) = &mut item.meta.decay else { continue };
            let [lo, hi] = spec.initial;
            if !spec.any_storage_modifier.is_finite() || spec.any_storage_modifier < 0.0
                || spec.storage_modifiers.iter().any(|(_, n)| !n.is_finite() || *n < 0.0) {
                return Err(AssetError::Definition(format!("{} 的储存腐败倍率必须是非负数", item.uri)));
            }
            if lo == 0 || lo > hi {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.s_working_beginning_corruption", &[format_args!("{}", item.uri)])));
            }
            if let Some(alias) = spec.alias.take() {
                spec.rotten = Some(*ids.get(&alias).ok_or_else(|| AssetError::Definition(
                    lang::trf("assets.vanilla.s_corrupt_form_registered_item", &[format_args!("{}", item.uri), format_args!("{alias}")])))?);
            }
        }
        Ok(())
    }
}
