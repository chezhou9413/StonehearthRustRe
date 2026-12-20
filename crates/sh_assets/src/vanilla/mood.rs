use crate::i18n::{self as lang, ExpectText as _};
use serde::Serialize;
use serde_json::Value;

use crate::defs::ResourceCatalog;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//心情由低到高排列，工速取自分档定义，移动倍率取自该档状态。
#[derive(Debug, Clone, Serialize)]
pub struct MoodRules {
    pub appeal: super::appeal::AppealRules,
    pub thresholds: [f32; 4],
    pub stoic_thresholds: [f32; 4],
    pub work_rates: [f32; 5],
    pub move_rates: [f32; 5],
    pub baseline: f32,
    pub pressure_scale: f32,
    pub min_pressure: f32,
}

//所有临界值与倍率在加载时一次性检查，避免无效数值进入计时和寻路。
fn number(value: &Value, source: &str) -> Result<f32> {
    value.as_f64().map(|v| v as f32).filter(|v| v.is_finite())
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.metric_parameters_limited_number_required", &[format_args!("{source}"), format_args!("{value}")])))
}

impl MoodRules {
    //沉稳只改变分档界限，居民所在档位的其余效果与普通居民一致。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, constants: &Value) -> Result<Self> {
        let settings = registry.load_merged_json(vfs, "stonehearth/data/happiness/happiness_constants.json")?;
        let data = &settings["happiness"];
        let stoic = registry.load_merged_json(vfs, "stonehearth:traits:stoic")?;
        let mut rules = Self {
            appeal: super::appeal::AppealRules::load(&constants["appeal"], vfs, registry)?,
            thresholds: [0.0; 4],
            stoic_thresholds: [0.0; 4],
            work_rates: [0.0; 5],
            move_rates: [1.0; 5],
            baseline: number(&data["default_baseline_happiness"], "default_baseline_happiness")?,
            pressure_scale: number(&data["pressure_scale"], "pressure_scale")?,
            min_pressure: number(&data["min_pressure"], "min_pressure")?,
        };
        if !(0.0..=100.0).contains(&rules.baseline) || rules.pressure_scale < 0.0 || rules.min_pressure < 0.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.basic_mood_must_between_mood").into()));
        }
        for (i, key) in ["forlorn", "glum", "content", "merry", "jubilant"].into_iter().enumerate() {
            let row = &data["mood_data"][key];
            if i < 4 {
                rules.thresholds[i] = number(&row["max_threshold"], &format!("{key}.max_threshold"))?;
                rules.stoic_thresholds[i] = number(&stoic["data"][key], &format!("stoic.{key}"))?;
            }
            rules.work_rates[i] = number(&row["work_rate_multiplier"], &format!("{key}.work_rate_multiplier"))?;
            let uri = row["buff_uri"].as_str()
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.mood_missing_buff_uri", &[format_args!("{key}")])))?;
            let buff = registry.load_merged_json(vfs, uri)?;
            if let Some(speed) = buff.pointer("/modifiers/speed/multiply") {
                rules.move_rates[i] = number(speed, uri)?;
            }
            if rules.work_rates[i] <= 0.0 || rules.move_rates[i] <= 0.0 {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.mood_speed_work_rate_shift", &[format_args!("{key}")])));
            }
        }
        for (name, limits) in [(lang::tr("assets.vanilla.normal"), rules.thresholds), (lang::tr("assets.vanilla.steady"), rules.stoic_thresholds)] {
            if limits[0] <= 0.0 || limits[3] >= 100.0 || limits.windows(2).any(|p| p[0] >= p[1]) {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.mood_population_increase_strictly_between", &[format_args!("{name}")])));
            }
        }
        Ok(rules)
    }
}

impl ResourceCatalog {
    //居民、派工和人物面板共用当前世界加载的心情表。
    pub fn mood_rules(&self) -> &MoodRules {
        &self.vanilla.as_ref().expect_text("assets.vanilla.rules_mood_hearthlings_have_yet").constants.mood
    }
}
