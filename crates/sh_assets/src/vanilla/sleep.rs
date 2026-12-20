use crate::i18n::{self as lang, ExpectText as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::defs::ResourceCatalog;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//核心包提供个人需求优先级和上床时的换模延迟。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SleepBehavior {
    pub sleep_priority: super::NeedPriority,
    pub injury_priority: super::NeedPriority,
    pub model_variant_delay: u32,
}

//接诊时分别为接近苏醒的伤员和其余患者计算职业优先级。
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TriageRules {
    pub revival_guts_ratio: f32,
    pub near_revival_base: f32,
    pub near_revival_level_weight: f32,
    pub standard_base: f32,
    pub standard_level_weight: f32,
}

//营地接应范围、救援动作时长与各类休养地点的恢复速度。
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RescueRules {
    pub camp_radius: i32,
    #[serde(skip_deserializing)]
    pub fall_seconds: f32,
    pub guts_loss_on_collapse: f32,
    pub guts_loss_per_hour: f32,
    //倒地和安置时的一次性变化取自核心包的生命常量。
    #[serde(skip_deserializing)]
    pub survivalist_guts_loss: f32,
    #[serde(skip_deserializing)]
    pub guts_on_rescue: f32,
    #[serde(skip_deserializing)]
    pub pickup_seconds: f32,
    #[serde(skip_deserializing)]
    pub putdown_seconds: f32,
    #[serde(skip_deserializing)]
    pub bed_seconds: f32,
    pub triage: TriageRules,
    pub own_bed_guts_per_hour: f32,
    pub other_bed_guts_per_hour: f32,
    pub ground_guts_per_hour: f32,
    pub stabilized_health: f32,
    pub bed_wake_health: f32,
    pub ground_wake_health: f32,
}

impl RescueRules {
    //床上与地面的轻放动作独立取时，进度条与实际交接共用。
    pub fn lowering_seconds(&self, on_bed: bool) -> f32 {
        if on_bed { self.bed_seconds } else { self.putdown_seconds }
    }

    //安置和苏醒的生命值以最大生命的比例表示，苏醒不能降低安置时的生命。
    fn validate(&self) -> Result<()> {
        if self.camp_radius < 1 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.rescue_camp_must_have_least").into()));
        }
        let t = self.triage;
        if !(0.0..=1.0).contains(&t.revival_guts_ratio)
            || [t.near_revival_base, t.near_revival_level_weight, t.standard_base, t.standard_level_weight]
                .iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.proportion_will_admitted_must_between").into()));
        }
        let rates = [self.fall_seconds, self.pickup_seconds, self.putdown_seconds, self.bed_seconds,
            self.own_bed_guts_per_hour, self.other_bed_guts_per_hour, self.ground_guts_per_hour];
        if [self.guts_loss_on_collapse, self.guts_loss_per_hour, self.survivalist_guts_loss, self.guts_on_rescue]
            .iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.amount_will_change_when_falling").into()));
        }
        if rates.iter().any(|n| !n.is_finite() || *n <= 0.0) {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.rescue_operation_must_positive_length").into()));
        }
        if self.stabilized_health <= 0.0 || ![self.bed_wake_health, self.ground_wake_health].iter()
            .all(|n| (self.stabilized_health..=1.0).contains(n)) {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.rescue_life_ratio_must_meet").into()));
        }
        Ok(())
    }
}

//保留游戏常量的字段名，允许内容包逐项覆盖。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct SleepThresholds {
    pub tired_thought_threshold: f32,
    pub fatigued_thought_threshold: f32,
    pub hourly_sleepiness: f32,
    pub sleep_on_ground_duration_multiplier: f32,
    pub rested_sleepiness: f32,
    pub sleep_on_ground_rested_sleepiness: f32,
    pub nearby_bed_radius: i32,
    pub pet_sleep_duration: f32,
    pub bedtime_start_hour: f32,
    pub bedtime_end_hour: f32,
    pub bedtime_sleepiness_boost: f32,
    pub min_sleepiness_to_sleep: f32,
    pub min_sleepiness_to_sleep_on_ground: f32,
}

//睡眠结算、角色界面与联机校验共用这份数据。
#[derive(Clone, Debug, Serialize)]
pub struct SleepRules {
    pub behavior: SleepBehavior,
    pub rescue: RescueRules,
    pub health: super::health::HealthRules,
    pub thresholds: SleepThresholds,
    pub rest_when_injured: f32,
    pub stop_resting: f32,
    pub max_guts: f32,
    pub maximum: f32,
    initial: [u32; 2],
    minutes: [f32; 3],
    pub night_owl_shift: f32,
    pub ground_diligence: f32,
    pub groggy_hours: f32,
    pub comfy_threshold: f32,
    pub dream_threshold: u8,
    pub ground_score: i8,
    pub yawn: [f32; 2],
    pub bed: [f32; 2],
    pub injury: [f32; 2],
    pub ground: [f32; 2],
}

//仅支持线性勤勉公式，避免在派工时解释表达式。
fn duration_coefficients(doc: &Value) -> Result<[f32; 3]> {
    let error = || AssetError::Definition(lang::tr("assets.vanilla.sleep_duration_requires_basic_minutes").into());
    let equation = doc["equation"].as_str().ok_or_else(error)?;
    let parts: Vec<_> = equation.split_whitespace().collect();
    let [base, "-", cost, "*", "diligence"] = parts.as_slice() else { return Err(error()); };
    let base = base.parse::<f32>().map_err(|_| error())?;
    let cost = cost.parse::<f32>().map_err(|_| error())?;
    let min = doc["min"].as_f64().ok_or_else(error)? as f32;
    if !base.is_finite() || !cost.is_finite() || !min.is_finite() || min <= 0.0 { return Err(error()); }
    Ok([base, cost, min])
}

impl SleepRules {
    //合并居民、特质、状态和动作数据，检查阈值顺序。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, c: &Value, human: &Value) -> Result<Self> {
        let behavior: SleepBehavior = registry.definition(vfs, "sh_core:sleep")?;
        let t: SleepThresholds = serde_json::from_value(c["sleep"].clone())
            .map_err(|err| AssetError::Definition(lang::trf("assets.vanilla.sleep_constant_invalid", &[format_args!("{err}")])))?;
        let attrs = &human["components"]["stonehearth:attributes"];
        let initial = &human["components"]["stonehearth:expendable_resources"]["resources"]["sleepiness"]["initial_value"];
        let owl = registry.load_merged_json(vfs, "stonehearth:traits:night_owl")?;
        let groggy = registry.load_merged_json(vfs, "stonehearth:buffs:groggy")?;
        let number = |doc: &Value, key: &str| doc.pointer(key).and_then(Value::as_f64)
            .map(|v| v as f32).filter(|v| v.is_finite())
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.sleep_rule_lacks_valid_value", &[format_args!("{key}")])));
        let mut rescue: RescueRules = registry.definition(vfs, "sh_core:rescue")?;
        //配对剪辑使用相同的帧数，模拟按实际放下动作结束时刻交接伤员。
        let duration = |name: &str| super::jobs::animation_seconds(vfs, registry,
            &format!("stonehearth/data/rigs/entities/humans/animations/male/{name}.json"));
        rescue.fall_seconds = duration("goto_knockout")?;
        rescue.pickup_seconds = duration("carry_pickup")?;
        rescue.putdown_seconds = duration("carry_putdown_gentle")?;
        rescue.bed_seconds = duration("carry_putdown_gentle_on_bed")?;
        rescue.survivalist_guts_loss = number(c, "/health/SURVIVALIST_GUTS_SUBTRACTION")?;
        rescue.guts_on_rescue = number(c, "/health/GUTS_ON_RESCUE")?;
        rescue.validate()?;
        let minimum = if initial["min"] == "min_value" {
            number(attrs, "/min_sleepiness/value")?
        } else { number(initial, "/min")? };
        let upper = number(initial, "/max")?;
        let maximum = number(attrs, "/max_sleepiness/value")?;
        let max_guts = number(attrs, "/max_guts/value")?;
        if max_guts < 1.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.resident_max_guts_cannot_less").into()));
        }
        let rest_when_injured = number(c, "/health/REST_WHEN_INJURED_PERCENTAGE")?;
        let stop_resting = number(c, "/health/STOP_RESTING_PERCENTAGE")?;
        if rest_when_injured <= 0.0 || rest_when_injured >= stop_resting || stop_resting > 1.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.rest_recuperation_rate_must_start").into()));
        }
        let groggy_hours = groggy["duration"].as_str().and_then(super::constants::parse_duration_hours)
            .filter(|h| h.is_finite() && *h > 0.0)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.groggy_duration_invalid").into()))?;
        if minimum < 0.0 || minimum.fract() != 0.0 || upper.fract() != 0.0 || upper < minimum || upper > maximum
            || t.min_sleepiness_to_sleep >= maximum || t.min_sleepiness_to_sleep_on_ground > maximum
            || t.min_sleepiness_to_sleep_on_ground < t.min_sleepiness_to_sleep
            || t.rested_sleepiness >= t.min_sleepiness_to_sleep || t.sleep_on_ground_rested_sleepiness >= t.min_sleepiness_to_sleep_on_ground
            || t.tired_thought_threshold > t.fatigued_thought_threshold || t.nearby_bed_radius < 0
            || t.hourly_sleepiness < 0.0 || t.sleep_on_ground_duration_multiplier <= 0.0 || t.pet_sleep_duration <= 0.0
            || !(0.0..24.0).contains(&t.bedtime_start_hour) || !(0.0..24.0).contains(&t.bedtime_end_hour) {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.sleep_threshold_break_length_invalid").into()));
        }
        Ok(Self {
            rescue,
            health: super::health::HealthRules::load(vfs, registry, c, rest_when_injured)?,
            behavior, thresholds: t, maximum, initial: [minimum as u32, upper as u32],
            rest_when_injured, stop_resting, max_guts,
            minutes: duration_coefficients(&attrs["sleep_duration"])?,
            night_owl_shift: number(&owl, "/attribute_modifiers/wake_up_time_modifier/min")?,
            ground_diligence: number(c, "/attribute_effects/DILIGENCE_SLEEP_ON_GROUND_OKAY_THRESHOLD")?,
            groggy_hours,
            comfy_threshold: number(c, "/score/shelter/COMFY_BED_THRESHOLD")?,
            dream_threshold: number(c, "/score/shelter/DREAM_THRESHOLD")? as u8,
            ground_score: number(c, "/score/shelter/SLEEP_ON_GROUND")? as i8,
            yawn: super::human_effect_seconds(vfs, registry, "yawn")?,
            bed: super::human_effect_seconds(vfs, registry, "goto_sleep")?,
            injury: super::human_effect_seconds(vfs, registry, "rest_when_injured")?,
            ground: super::human_effect_seconds(vfs, registry, "goto_sleep_from_standing")?,
        })
    }

    //将居民编号稳定映射到初始困意范围，避免所有人同时就寝。
    pub fn initial_sleepiness(&self, id: u32) -> f32 {
        let [lo, hi] = self.initial;
        let range = u64::from(hi - lo) + 1;
        let seed = u64::from(id.wrapping_mul(2246822519));
        lo as f32 + ((seed * range) >> 32) as f32
    }

    //时长先按勤勉值取整分钟，再结算地铺倍率。
    pub fn duration_hours(&self, diligence: f32, in_bed: bool) -> f32 {
        let [base, cost, min] = self.minutes;
        let hours = (base - cost * diligence).max(min).round() / 60.0;
        if in_bed { hours } else { hours * self.thresholds.sleep_on_ground_duration_multiplier }
    }

    //从就寝阈值到最大困意线性提高派工优先级。
    pub fn urgency(&self, effective: f32) -> f32 {
        let min = self.thresholds.min_sleepiness_to_sleep;
        ((effective - min) / (self.maximum - min)).clamp(0.0, 1.0)
    }

    //就寝首小时逐渐增加困意，支持夜猫子和跨午夜的时段。
    pub fn bedtime_boost(&self, hour: f32, night_owl: bool) -> f32 {
        let t = &self.thresholds;
        let start = t.bedtime_start_hour;
        let shift = if night_owl { self.night_owl_shift } else { 0.0 };
        let elapsed = (hour - shift - start).rem_euclid(24.0);
        if elapsed <= (t.bedtime_end_hour - start).rem_euclid(24.0) {
            elapsed.min(1.0) * t.bedtime_sleepiness_boost
        } else { 0.0 }
    }
}

impl ResourceCatalog {
    //居民生成、倒地、药品选择与联机快照共用同一上限。
    pub fn max_guts(&self) -> f32 {
        self.sleep_rules().max_guts
    }

    //从已编译的本体内容读取睡眠规则。
    pub fn sleep_rules(&self) -> &SleepRules {
        &self.vanilla.as_ref().expect_text("assets.vanilla.sleep_rules_compiled_yet").constants.sleep
    }
}
