use crate::i18n as lang;
use crate::{defs::{ResourceCatalog, ResourceId}, error::{AssetError, Result}, manifest::ModRegistry, vfs::ModVfs};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

//需求等级和临时状态共用同一组居民属性。百分数按基础值的百分点填写。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Modifiers {
    pub cold_resist: u8,
    pub heat_resist: u8,
    pub heatstroke_resist: bool,
    pub mind: i16,
    pub body: i16,
    pub spirit: i16,
    pub collapse_loss: i16,
    pub healing_pct: i16,
    pub courage_pct: i16,
    pub diligence: i16,
    pub curiosity: i16,
    pub inspiration: i16,
    pub speed: i16,
    pub courage: i16,
    pub willpower: i16,
    pub compassion: i16,
    pub stamina: i16,
    pub muscle: i16,
    pub menace: i16,
    pub happiness: i16,
    pub speed_pct: i16,
    pub diligence_pct: i16,
    pub willpower_pct: i16,
    pub stamina_pct: i16,
    pub social_loss_pct: i16,
    pub work_rate_pct: i16,
    pub experience_pct: i16,
    pub calorie_burn_pct: i16,
}

//按声明顺序给可替换的饮品或其他消耗品排序。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Supply {
    item: String,
    restore: NonZeroU32,
}

//需求按游戏小时衰减，消费动作按固定模拟步计时。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    id: String,
    label: String,
    maximum: u32,
    initial: u32,
    decay_per_hour: u32,
    #[serde(default)] drink_satiety: bool,
    threshold: u32,
    critical: u32,
    #[serde(default)] threshold_effect: Modifiers,
    #[serde(default)] critical_effect: Modifiers,
    consume_ticks: NonZeroU32,
    supplies: Vec<Supply>,
}

//物品在加载时转为目录编号，保留声明顺序用于处理偏好。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Need {
    pub id: String,
    pub label: String,
    pub maximum: u32,
    pub initial: u32,
    pub decay_per_hour: u32,
    pub drink_satiety: bool,
    pub threshold: u32,
    pub critical: u32,
    pub threshold_effect: Modifiers,
    pub critical_effect: Modifiers,
    pub consume_ticks: u32,
    pub supplies: Vec<(ResourceId, u32)>,
}

//按包顺序解析需求，校验物品引用和阈值。纯数据包也可声明。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog) -> Result<Vec<Need>> {
    let mut needs = Vec::<Need>::new();
    for package in registry.summaries() {
        let Some(path) = &package.need_defs else { continue };
        let definitions: Vec<Definition> = registry.definition(vfs, path)?;
        for d in definitions {
            let error = |why: &str| AssetError::Definition(lang::trf("assets.needs.population_needs_middle_year", &[format_args!("{path}"), format_args!("{}", d.id), format_args!("{why}")]));
            if !d.id.split_once(':').is_some_and(|(ns, name)| ns == package.namespace && !name.is_empty() && name.len() <= 128
                && name.trim() == name && !name.contains([':', '/'])) {
                return Err(error(lang::tr("assets.needs.requires_package_name_space_valid")));
            }
            if needs.iter().any(|n| n.id == d.id) { return Err(error(lang::tr("assets.needs.repeat_declaration"))); }
            if d.label.trim().is_empty() { return Err(error(lang::tr("assets.needs.show_name_cannot_empty"))); }
            if d.initial > d.maximum || d.critical >= d.threshold || d.threshold >= d.maximum {
                return Err(error(lang::tr("assets.needs.initial_maximm_request_maximum")));
            }
            let mut supplies = Vec::new();
            for supply in d.supplies {
                let kind = resources.find(&supply.item).ok_or_else(|| error(&lang::trf("assets.needs.objects_found", &[format_args!("{}", supply.item)])))?;
                if supplies.iter().any(|&(id, _)| id == kind) {
                    return Err(error(&lang::trf("assets.needs.repeat_specified_consumables", &[format_args!("{}", supply.item)])));
                }
                supplies.push((kind, supply.restore.get()));
            }
            needs.push(Need {
                drink_satiety: d.drink_satiety,
                id: d.id, label: d.label, maximum: d.maximum, initial: d.initial, decay_per_hour: d.decay_per_hour,
                threshold: d.threshold, critical: d.critical, consume_ticks: d.consume_ticks.get(), supplies,
                threshold_effect: d.threshold_effect, critical_effect: d.critical_effect,
            });
        }
    }
    Ok(needs)
}
