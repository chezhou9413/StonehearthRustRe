use crate::i18n::{self as lang, ExpectText as _};
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::constants::parse_duration_minutes;
use crate::defs::ResourceCatalog;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

type QualityTable = Vec<Vec<(u8, f32)>>;

//由工匠、城镇加成和送货动作脚本提供的参数。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkshopSettings {
    pub geomancer_unlocks: Vec<String>,
    pub titan_ward_unlocks: Vec<String>,
    pub level_quality_bonus: f32,
    #[serde(default)]
    pub equipment_quality_value: f32,
    pub groggy_speed_multiplier: f32,
    pub guild_quality_chances: QualityTable,
    pub delivery_wait_minutes: f32,
    pub output_box_distance_factor: f32,
}

//计时器按基础时长加一次均匀随机浮动，单位为游戏分钟。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct WorkshopDelay {
    pub minutes: f32,
    pub jitter: f32,
}

//各职业共用的制作规则，工时和材质在载入配方时解析。
#[derive(Debug, Clone, Serialize)]
pub struct WorkshopRules {
    pub settings: WorkshopSettings,
    pub max_orders: usize,
    pub search: WorkshopDelay,
    pub reconsider: WorkshopDelay,
    pub quality_chances: QualityTable,
    pub inspiration_bonus: f32,
    pub quality_worth_bonus: [f64; 4],
    pub quality_appeal_bonus: [f32; 4],
    pub effort_seconds: f32,
    default_seconds: f32,
    effect_seconds: BTreeMap<String, f32>,
}

//品质从普通到大师共四档，普通品使用物品自身的标价和美观值。
fn quality_bonuses(constants: &Value, field: &str) -> Result<[f64; 4]> {
    let values = constants["item_quality"]["bonuses"][field].as_array()
        .filter(|entries| entries.len() == 4)
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.item_quality_bonuses_fourth", &[format_args!("{field}")])))?;
    let mut bonuses = [0.0; 4];
    for (index, entry) in values.iter().enumerate() {
        bonuses[index] = entry.as_f64().filter(|&n| (n as f32).is_finite() && n >= 0.0)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.item_quality_bonuses_must_non", &[format_args!("{field}"), format_args!("{index}")])))?;
    }
    if bonuses[0] != 0.0 {
        return Err(AssetError::Definition(lang::trf("assets.vanilla.item_quality_bonuses_normal_quality", &[format_args!("{field}")])));
    }
    Ok(bonuses)
}

//避免非法概率在结算时静默变成普通品质。
fn validate_quality(name: &str, table: &QualityTable) -> Result<()> {
    if table.is_empty() {
        return Err(AssetError::Definition(lang::trf("assets.vanilla.quality_level_missing", &[format_args!("{name}")])));
    }
    for (level, row) in table.iter().enumerate() {
        let total: f32 = row.iter().map(|&(_, p)| p).sum();
        if row.first().map(|pair| pair.0) != Some(1)
            || row.windows(2).any(|w| w[0].0 >= w[1].0)
            || row.iter().any(|&(tier, p)| tier > 4 || !(0.0..=1.0).contains(&p))
            || (total - 1.0).abs() > 0.00001 {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.i_don_t_think_so", &[format_args!("{name}"), format_args!("{}", level + 1)])));
        }
    }
    Ok(())
}

//读取带单位的正时长，拒绝在固定工时上使用随机表达式。
fn minutes(name: &str, text: &str) -> Result<f32> {
    parse_duration_minutes(text).filter(|v| v.is_finite() && *v > 0.0 && !text.contains('+'))
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.workshops_time_working_copy", &[format_args!("{name}"), format_args!("{text:?}")])))
}

impl WorkshopRules {
    //复用已经合并补丁的常量，避免在核心包里再维护一套相同数值。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, constants: &Value) -> Result<Self> {
        let mut settings: WorkshopSettings = registry.definition(vfs, "sh_core:workshop")?;
        if !settings.groggy_speed_multiplier.is_finite() || settings.groggy_speed_multiplier <= 0.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.sh_core_workshop_groggy_speed").into()));
        }
        if registry.summaries().iter().any(|m| m.namespace == "stonehearth_ace") {
            settings.geomancer_unlocks = super::recipes::geomancer_grants(vfs, registry)?;
        } else {
            super::recipes::check_grants("sh_core:workshop.geomancer_unlocks", &settings.geomancer_unlocks)?;
        }
        super::recipes::check_grants("sh_core:workshop.titan_ward_unlocks", &settings.titan_ward_unlocks)?;
        let crafting = &constants["crafting"];
        let delay = |key: &str| -> Result<WorkshopDelay> {
            let raw = crafting[key].as_str().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_workshop_hours", &[format_args!("{key}")])))?;
            let (base, jitter) = match raw.split_once('+') {
                Some((base, extra)) => (base, minutes(key, extra)?),
                None => (raw, 0.0),
            };
            Ok(WorkshopDelay { minutes: minutes(key, base)?, jitter })
        };
        let max_orders = crafting["DEFAULT_MAX_CRAFT_ORDERS"].as_u64()
            .and_then(|n| usize::try_from(n).ok()).filter(|&n| n > 0)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.default_max_craft_ordes_must").into()))?;
        let quality_chances = serde_json::from_value(crafting["ITEM_QUALITY_CHANCES"].clone())
            .map_err(|err| AssetError::Definition(lang::trf("assets.vanilla.workshop_item_quality_chances_invalid", &[format_args!("{err}")])))?;
        validate_quality("ITEM_QUALITY_CHANCES", &quality_chances)?;
        validate_quality("sh_core:workshop.guild_quality_chances", &settings.guild_quality_chances)?;
        let inspiration_bonus = constants["attribute_effects"]["INSPIRATION_QUALITY_CHANCE_MODIFIER"]
            .as_f64().ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.missing_inspiration_quality_chance_modifier").into()))? as f32;
        for (key, number) in [
            ("INSPIRATION_QUALITY_CHANCE_MODIFIER", inspiration_bonus),
            ("sh_core:workshop.level_quality_bonus", settings.level_quality_bonus),
            ("sh_core:workshop.equipment_quality_value", settings.equipment_quality_value),
            ("sh_core:workshop.delivery_wait_minutes", settings.delivery_wait_minutes),
            ("sh_core:workshop.output_box_distance_factor", settings.output_box_distance_factor),
        ] {
            if !number.is_finite() || number < 0.0 {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.must_non_negative", &[format_args!("{key}")])));
            }
        }
        let seconds = |key: &str, value: &Value| -> Result<f32> {
            let raw = value.as_str().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.workshops_lack_time", &[format_args!("{key}")])))?;
            Ok(minutes(key, raw)? * 60.0)
        };
        let units = &crafting["secs_per_work_unit"];
        let mut effect_seconds = BTreeMap::new();
        if let Some(effects) = units["effect"].as_object() {
            for (key, time) in effects {
                if key != "__comment" { effect_seconds.insert(key.clone(), seconds(key, time)?); }
            }
        }
        Ok(Self {
            settings, max_orders, quality_chances, inspiration_bonus, effect_seconds,
            quality_worth_bonus: quality_bonuses(constants, "net_worth")?,
            quality_appeal_bonus: quality_bonuses(constants, "appeal")?.map(|n| n as f32),
            search: delay("SEARCH_FOR_INGREDIENTS_TIMEOUT")?,
            reconsider: delay("RECONSIDER_ORDERS_COOLDOWN")?,
            effort_seconds: seconds("GAME_TIME_PER_EFFORT", &crafting["GAME_TIME_PER_EFFORT"])?,
            default_seconds: seconds("secs_per_work_unit.DEFAULT", &units["DEFAULT"])?,
        })
    }

    //旧式配方按动作次数计算，未专门设定的动作使用默认时长。
    pub fn unit_seconds(&self, effect: &str) -> f32 {
        self.effect_seconds.get(effect).copied().unwrap_or(self.default_seconds)
    }
}

impl ResourceCatalog {
    //世界运行时使用与配方目录同批编译的规则。
    pub fn workshop_rules(&self) -> &WorkshopRules {
        &self.vanilla.as_ref().expect_text("assets.vanilla.workshop_rules_have_yet_compiled").constants.workshop
    }
}
