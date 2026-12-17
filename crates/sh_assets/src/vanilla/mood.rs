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
        .ok_or_else(|| AssetError::Definition(format!("心情参数 {source} 需要有限数值，实际为 {value}")))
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
            return Err(AssetError::Definition("基础心情须在 0 到 100 之间，心情压力不得为负".into()));
        }
        for (i, key) in ["forlorn", "glum", "content", "merry", "jubilant"].into_iter().enumerate() {
            let row = &data["mood_data"][key];
            if i < 4 {
                rules.thresholds[i] = number(&row["max_threshold"], &format!("{key}.max_threshold"))?;
                rules.stoic_thresholds[i] = number(&stoic["data"][key], &format!("stoic.{key}"))?;
            }
            rules.work_rates[i] = number(&row["work_rate_multiplier"], &format!("{key}.work_rate_multiplier"))?;
            let uri = row["buff_uri"].as_str()
                .ok_or_else(|| AssetError::Definition(format!("心情 {key} 缺少 buff_uri")))?;
            let buff = registry.load_merged_json(vfs, uri)?;
            if let Some(speed) = buff.pointer("/modifiers/speed/multiply") {
                rules.move_rates[i] = number(speed, uri)?;
            }
            if rules.work_rates[i] <= 0.0 || rules.move_rates[i] <= 0.0 {
                return Err(AssetError::Definition(format!("心情 {key} 的工速和移速倍率须为正数")));
            }
        }
        for (name, limits) in [("普通", rules.thresholds), ("沉稳", rules.stoic_thresholds)] {
            if limits[0] <= 0.0 || limits[3] >= 100.0 || limits.windows(2).any(|p| p[0] >= p[1]) {
                return Err(AssetError::Definition(format!("{name}居民的心情分界值须在 0 和 100 之间严格递增")));
            }
        }
        Ok(rules)
    }
}

impl ResourceCatalog {
    //居民、派工和人物面板共用当前世界加载的心情表。
    pub fn mood_rules(&self) -> &MoodRules {
        &self.vanilla.as_ref().expect("居民心情规则尚未编译").constants.mood
    }
}
