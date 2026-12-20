use crate::i18n as lang;
use std::collections::{HashMap, HashSet};

use serde::Deserialize;

use crate::defs::{CropCatalog, CropId, ResourceCatalog, ResourceId};
use crate::manifest::ModRegistry;
use crate::mod_manager::{ModIssue, ModIssueSeverity};
use crate::vfs::ModVfs;

//只接受模拟层已经结算的事件，掉落本身不会再次触发规则。
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    HarvestComplete,
    CropHarvested,
    CropGrown,
    BuildingCompleted,
    FurnitureBuilt,
    ItemCrafted,
    EnemyDefeated,
    TownTierUp,
}

//同一事件内按模组加载顺序和文件顺序执行。
pub type RuleBook = HashMap<Trigger, Vec<DropRule>>;

//规则键包含命名空间，用于跨存档保留累计进度。
#[derive(Clone, Debug)]
pub struct DropRule {
    pub key: String,
    pub crop: Option<CropId>,
    pub every: u32,
    pub resource: ResourceId,
    pub count: u8,
}

//加载时把作物和掉落资源的文本键转换为模拟层句柄。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    id: String,
    event: Trigger,
    crop: Option<String>,
    every: u32,
    resource: String,
    count: u8,
}

//整份规则校验通过后才挂载，避免只执行有依赖关系的部分条目。
fn compile(
    ns: &str,
    json: &str,
    resources: &ResourceCatalog,
    crops: &CropCatalog,
) -> Result<Vec<(Trigger, DropRule)>, String> {
    let defs: Vec<Definition> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut ids = HashSet::new();
    let mut rules = Vec::with_capacity(defs.len());
    for def in defs {
        if def.id.trim().is_empty() || def.id.contains(':') || !ids.insert(def.id.clone()) {
            return Err(lang::trf("assets.event_rules.rule_number_invalid_repeated", &[format_args!("{}", def.id)]));
        }
        if def.every == 0 || !(1..=24).contains(&def.count) {
            return Err(lang::trf("assets.event_rules.request_every_greater_than_zero", &[format_args!("{}", def.id)]));
        }
        let crop = if let Some(key) = def.crop {
            if !matches!(def.event, Trigger::CropHarvested | Trigger::CropGrown) {
                return Err(lang::trf("assets.event_rules.crop_incidence_only_supports_crop", &[format_args!("{}", def.id)]));
            }
            Some(crops.find(&key).ok_or_else(|| lang::trf("assets.event_rules.crops_found", &[format_args!("{}", def.id), format_args!("{key}")]))?)
        } else {
            None
        };
        let resource = resources.find(&def.resource)
            .ok_or_else(|| lang::trf("assets.event_rules.resources_found", &[format_args!("{}", def.id), format_args!("{}", def.resource)]))?;
        rules.push((def.event, DropRule {
            key: format!("{ns}:{}", def.id),
            crop,
            every: def.every,
            resource,
            count: def.count,
        }));
    }
    Ok(rules)
}

//仅处理已启用的模组，错误同时进入日志和模组诊断。
pub fn load(
    vfs: &ModVfs,
    registry: &ModRegistry,
    resources: &ResourceCatalog,
    crops: &CropCatalog,
    issues: &mut Vec<ModIssue>,
) -> RuleBook {
    let mut book = RuleBook::new();
    for summary in registry.summaries() {
        let Some(path) = &summary.event_rules else { continue };
        let ns = &summary.namespace;
        let result = vfs.read_string(path).map_err(|err| err.to_string())
            .and_then(|json| compile(ns, &json, resources, crops));
        match result {
            Ok(rules) => {
                for (event, rule) in rules {
                    book.entry(event).or_default().push(rule);
                }
            }
            Err(err) => {
                let message = lang::trf("assets.event_rules.could_initialise_bonobo", &[format_args!("{ns}"), format_args!("{path}"), format_args!("{err}")]);
                log::error!("{message}");
                issues.push(ModIssue { severity: ModIssueSeverity::Error, mod_ns: ns.clone(), message });
            }
        }
    }
    book
}
