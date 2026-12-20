use crate::i18n as lang;
use super::{JobClip, parse_modifier};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vanilla::constants::parse_duration_hours;
use crate::vfs::ModVfs;
use serde::Serialize;
use serde_json::Value;

//职业能力决定是否观察威胁、受击后能否逃跑和蜷缩。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct JobPanic {
    pub avoid: bool,
    pub flee: bool,
    pub cower: bool,
    pub threshold: Option<f32>,
}

impl JobPanic {
    //胆怯行为包同时包含受击观察和视野避险。
    pub(in crate::vanilla) fn read(item: &Value) -> Result<Option<Self>> {
        let Some(packs) = item.pointer("/components/stonehearth:equipment_piece/injected_ai/ai_packs")
            .and_then(Value::as_array) else { return Ok(None) };
        let has = |pack: &str| packs.iter().any(|p| p == pack);
        let avoid = has("stonehearth:ai_pack:wimpy");
        if !avoid && !has("stonehearth:ai_pack:panic") { return Ok(None); }
        let threshold = item["entity_data"].get("stonehearth:panic_threshold").map(health_fraction).transpose()?;
        Ok(Some(Self { avoid, threshold, flee: has("stonehearth:ai_pack:panic:flee"),
            cower: has("stonehearth:ai_pack:panic:cower") }))
    }
}

//职业覆盖值与默认值都按剩余生命比例判断。
fn health_fraction(value: &Value) -> Result<f32> {
    value.as_f64().map(|v| v as f32).filter(|v| (0.0..=1.0).contains(v))
        .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.panic_life_threshold_must_between").into()))
}

//人类模板覆盖观察距离，其他职业沿用观察器的默认范围。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct PanicRules {
    pub threshold: f32,
    pub default_threshold: f32,
    pub player_aggro_multiplier: f32,
    pub default_min_distance: f32,
    pub default_max_distance: f32,
    pub min_distance: f32,
    pub max_distance: f32,
    pub flee_distance: f32,
    pub min_path_sq: f32,
    pub flee_chance: f32,
    pub cower_seconds: f32,
    pub cower_loop_seconds: f32,
}

impl PanicRules {
    //动作次数按实际循环剪辑长度换算，服务端不读取骨骼姿态。
    pub(super) fn read(vfs: &ModVfs, registry: &ModRegistry, combat: &Value, human: &Value) -> Result<Self> {
        let data = &human["entity_data"];
        let observation = &data["stonehearth:observers:avoid_threatening_entities"];
        let positive = |doc: &Value, key: &str| doc[key].as_f64().map(|v| v as f32)
            .filter(|n| n.is_finite() && *n > 0.0)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.avoidance_parameter_positive", &[format_args!("{key}")])));
        let flee = positive(combat, "PANIC_FLEE_WEIGHT")?;
        let cower = positive(combat, "PANIC_COWER_WEIGHT")?;
        let default_min_distance = positive(combat, "PANIC_MIN_AVOIDANCE_DISTANCE")?;
        let default_max_distance = positive(combat, "PANIC_MAX_AVOIDANCE_DISTANCE")?;
        if default_min_distance > default_max_distance {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.minimum_distance_avoid_risk_greater").into()));
        }
        let effect = registry.load_merged_json(vfs, "stonehearth/data/rigs/entities/humans/effects/cower.json")?;
        let clip = JobClip::from_effect(vfs, registry, "humans/animations/male", &effect)?;
        let default_threshold = health_fraction(&combat["DEFAULT_PANIC_THRESHOLD"])?;
        Ok(Self {
            threshold: data.get("stonehearth:panic_threshold").map(health_fraction).transpose()?.unwrap_or(default_threshold),
            default_threshold,
            player_aggro_multiplier: combat["PLAYER_PANIC_AGGRO_REDUCTION_MULTIPLIER"].as_f64()
                .filter(|v| (0.0..=1.0).contains(v))
                .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.hate_rate_escape_must_between").into()))? as f32,
            default_min_distance,
            default_max_distance,
            min_distance: positive(observation, "min_avoidance_distance")?,
            max_distance: positive(observation, "max_avoidance_distance")?,
            flee_distance: positive(combat, "PANIC_FLEE_DISTANCE")?,
            min_path_sq: positive(combat, "PANIC_MIN_PATH")?.powi(2),
            flee_chance: flee / (flee + cower),
            cower_seconds: clip.end * positive(combat, "PANIC_COWER_LOOPS")?,
            cower_loop_seconds: clip.end,
        })
    }
}

//警戒旗的鼓舞周期和实际勇气效果分别来自旗帜和受术者的增益。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct AlertRules {
    pub civilian_bonus: f32,
    pub stop_min: u32,
    pub stop_max: u32,
    pub period_hours: f32,
    pub duration_hours: f32,
    pub enemies_required: bool,
    pub immediate: bool,
    pub multiplier: f32,
    pub max_stacks: u32,
}

impl AlertRules {
    //防区大小沿用安全点的警戒范围。
    pub(super) fn read(vfs: &ModVfs, registry: &ModRegistry, combat: &Value) -> Result<Self> {
        let banner = registry.load_merged_json(vfs, "stonehearth:buffs:town_alert_banner")?;
        let minor = "stonehearth:buffs:minor_courage_buff";
        let ready = registry.load_merged_json(vfs, minor)?;
        let stop = |key: &str| combat[key].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.vigilance_assembly_parameters_must_positive", &[format_args!("{key}")])));
        let (stop_min, stop_max) = (stop("ALERT_STOP_MIN")?, stop("ALERT_STOP_MAX")?);
        if stop_min > stop_max { return Err(AssetError::Definition(lang::tr("assets.vanilla.minimum_distance_alert_assembly_greater").into())); }
        let info = &banner["script_info"];
        let invalid = || AssetError::Definition(lang::tr("assets.vanilla.alarm_flag_s_incentive_cycle").into());
        let uri = info["aura_buff"].as_str().ok_or_else(invalid)?;
        let buff = registry.load_merged_json(vfs, uri)?;
        let hours = |v: &Value| v.as_str().and_then(parse_duration_hours)
            .filter(|n| n.is_finite() && *n > 0.0).ok_or_else(invalid);
        Ok(Self {
            stop_min, stop_max,
            civilian_bonus: parse_modifier(&ready["modifiers"], minor, "courage", "add")?.ok_or_else(invalid)?,
            period_hours: hours(&info["pulse"])?,
            duration_hours: hours(&buff["duration"])?,
            enemies_required: info["emit_if_enemies_nearby"] == true,
            immediate: info["pulse_immediately"] == true,
            multiplier: parse_modifier(&buff["modifiers"], uri, "courage", "multiply")?
                .filter(|n| *n > 0.0).ok_or_else(invalid)?,
            max_stacks: buff["max_stacks"].as_u64().and_then(|v| v.try_into().ok()).filter(|n| *n > 0)
                .ok_or_else(invalid)?,
        })
    }
}
