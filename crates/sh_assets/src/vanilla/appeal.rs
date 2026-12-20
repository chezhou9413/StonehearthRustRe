use crate::i18n as lang;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::constants::parse_duration_hours;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//未声明美观值的物件不参与环境评分。
pub(crate) fn entity_value(doc: &Value) -> f32 {
    doc.pointer("/entity_data/stonehearth:appeal/appeal").and_then(Value::as_f64).unwrap_or(0.0) as f32
}

//居民与美观度视图使用同一组分界。图标、颜色和译文不参与联机模拟校验。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AppealLevel {
    pub max: f32,
    pub thought: String,
    pub thought_bedroom: String,
    pub thought_dining: String,
    pub thought_crafting: String,
    #[serde(skip_serializing)]
    pub ui_label: String,
    #[serde(skip_serializing)]
    pub icon: String,
    #[serde(skip_serializing)]
    pub heatmap_color: [u8; 4],
}

//美观采样、个人喜好和心情变化在读包时编译，居民更新期间只查数值。
#[derive(Debug, Clone, Serialize)]
pub struct AppealRules {
    pub radius: i32,
    pub denominator: f32,
    pub disliked: f32,
    pub loved_bonus: f32,
    pub liked_bonuses: Vec<f32>,
    pub sample_distance: f32,
    pub adjustment: f32,
    pub update_hours: [f32; 2],
    pub bubble_hours: f32,
    pub cooldown_hours: f32,
    pub camp_standard: f32,
    pub firepit: f32,
    pub evil_root: f32,
    pub bramble: [f32; 3],
    levels: Vec<AppealLevel>,
}

impl AppealRules {
    //解析采样间隔的基础时间和浮动时间，允许扩展包使用固定间隔。
    pub(super) fn load(data: &Value, vfs: &ModVfs, registry: &ModRegistry) -> Result<Self> {
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.spectacular_parameters_invalid", &[format_args!("{key}")]));
        let number = |key: &str| data[key].as_f64().map(|n| n as f32).filter(|n| n.is_finite())
            .ok_or_else(|| invalid(key));
        let duration = |key: &str, raw: &str| parse_duration_hours(raw).filter(|n| n.is_finite() && *n >= 0.0)
            .ok_or_else(|| invalid(key));
        let interval = "EFFECTIVE_APPEAL_UPDATE_INTERVAL";
        let raw = data[interval].as_str().ok_or_else(|| invalid(interval))?;
        let (base, extra) = match raw.split_once('+') {
            Some((base, extra)) => (base, duration(interval, extra)?),
            None => (raw, 0.0),
        };
        let mut levels: Vec<AppealLevel> = serde_json::from_value(data["LEVELS"].clone())
            .map_err(|err| AssetError::Definition(lang::trf("assets.vanilla.valid_beauty_slotting", &[format_args!("{err}")])))?;
        if levels.is_empty() || levels.iter().any(|l| !l.max.is_finite())
            || levels.windows(2).any(|l| l[0].max >= l[1].max) {
            return Err(invalid("LEVELS"));
        }
        for level in &mut levels {
            level.ui_label = crate::i18n::resolve_text(&level.ui_label);
            level.icon = format!("stonehearth/data/horde/{}", level.icon);
        }
        let radius = data["APPEAL_SAMPLE_RADIUS"].as_i64().and_then(|n| i32::try_from(n).ok())
            .filter(|&r| r > 0 && r.checked_mul(r).and_then(|n| n.checked_mul(2)).is_some())
            .ok_or_else(|| invalid("APPEAL_SAMPLE_RADIUS"))?;
        let likes = "APPEAL_BONUS_FOR_N_LIKED_ITEMS";
        let prop = |uri: &str| registry.load_merged_json(vfs, uri).map(|doc| entity_value(&doc));
        let rules = Self {
            radius,
            denominator: number("APPEAL_SAMPLE_DENOMINATOR")?,
            disliked: number("APPEAL_OF_DISLIKED_ITEMS")?,
            loved_bonus: number("APPEAL_BONUS_FOR_LOVED_ITEM")?,
            liked_bonuses: serde_json::from_value(data[likes].clone()).map_err(|_| invalid(likes))?,
            sample_distance: number("MIN_DISTANCE_BETWEEN_APPEAL_SAMPLES")?,
            adjustment: number("APPEAL_ADJUSTMENT_PER_GAME_HOUR")?,
            update_hours: [duration(interval, base)?, extra],
            bubble_hours: duration("THOUGHT_BUBBLE_DURATION", data["THOUGHT_BUBBLE_DURATION"].as_str().unwrap_or(""))?,
            cooldown_hours: duration("THOUGHT_BUBBLE_COOLDOWN", data["THOUGHT_BUBBLE_COOLDOWN"].as_str().unwrap_or(""))?,
            camp_standard: prop("stonehearth:camp_standard")?,
            firepit: prop("stonehearth:decoration:firepit")?,
            evil_root: prop("stonehearth:corrupt:titanstorm:root_of_evil")?,
            bramble: [
                prop("stonehearth:corrupt:titanstorm:bramble:sprout")?,
                prop("stonehearth:corrupt:titanstorm:bramble:stem")?,
                prop("stonehearth:corrupt:titanstorm:bramble")?,
            ],
            levels,
        };
        if rules.denominator <= 0.0 { return Err(invalid("APPEAL_SAMPLE_DENOMINATOR")); }
        if rules.sample_distance < 0.0 { return Err(invalid("MIN_DISTANCE_BETWEEN_APPEAL_SAMPLES")); }
        if rules.adjustment < 0.0 { return Err(invalid("APPEAL_ADJUSTMENT_PER_GAME_HOUR")); }
        if rules.update_hours[0] <= 0.0 { return Err(invalid(interval)); }
        if rules.liked_bonuses.iter().any(|n| !n.is_finite()) { return Err(invalid(likes)); }
        Ok(rules)
    }

    //加载时确认各场景都引用了实际想法，避免制作结束时使用缺失的心情条目。
    pub(super) fn validate(&self, catalog: &super::TraitsAndThoughtsCatalog) -> Result<()> {
        for level in &self.levels {
            for key in [&level.thought, &level.thought_crafting, &level.thought_dining, &level.thought_bedroom] {
                if catalog.find_thought(key).is_none() {
                    return Err(AssetError::Definition(lang::trf("assets.vanilla.beauty_profile_quotes_unknown_ideas", &[format_args!("{key}")])));
                }
            }
        }
        Ok(())
    }

    //上限开区间，达到分界值即进入下一档。
    pub fn level(&self, value: f32) -> &AppealLevel {
        let index = self.levels.partition_point(|level| value >= level.max);
        &self.levels[index.min(self.levels.len() - 1)]
    }
}
