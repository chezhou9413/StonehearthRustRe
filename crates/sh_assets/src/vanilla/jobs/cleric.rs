use crate::i18n as lang;
use serde::Serialize;
use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vanilla::constants::parse_duration_hours;
use crate::vfs::ModVfs;

use super::benefits::parse_modifier;

//单体治疗的选人阈值和同情心系数来自合并后的全局常量。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct HealingRules {
    pub sight_sq: f32,
    pub minimum_score: f32,
    pub change_ratio: f32,
    pub near_distance: f32,
    pub outside_penalty: f32,
    pub safety_radius: f32,
    pub compassion_factor: f32,
}

impl HealingRules {
    //伤势以损失的生命百分数计分，切换目标需超过当前伤势的一定比例。
    pub(crate) fn read(constants: &Value, sight_sq: f32) -> Result<Self> {
        let read = |group: &str, key: &str, min: f32, max: f32| {
            constants[group][key].as_f64().map(|v| v as f32).filter(|n| (min..=max).contains(n))
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.treatment_parameters_beyond_range", &[format_args!("{group}"), format_args!("{key}")])))
        };
        Ok(Self {
            sight_sq,
            minimum_score: read("combat", "HEALING_IGNORE_TARGET_SCORE_THRESHOLD", 0.0, 100.0)?,
            change_ratio: read("combat", "HEALING_CHANGE_TARGET_THRESHOLD", 1.0, f32::MAX)?,
            near_distance: read("combat", "HEALING_NEAR_DISTANCE", 1.0, f32::MAX)?,
            outside_penalty: read("combat", "NOT_WITHIN_LEASH_PENALTY_MULTIPLIER", 0.0, f32::MAX)?,
            safety_radius: read("combat", "SAFETY_POINT_LEASH_RANGE", 0.0, f32::MAX)?,
            compassion_factor: read("attribute_effects", "COMPASSION_HEAL_MULTIPLIER", 0.0, f32::MAX)?,
        })
    }
}

//职业光环的计时采用游戏小时，范围在加载时转成距离平方。
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct JobAura {
    pub effect_id: u64,
    pub radius_sq: f32,
    pub period: f32,
    pub immediate: bool,
    pub affect_self: bool,
    pub target_enemies: bool,
    pub unique: bool,
    pub amount: f32,
    pub duration: f32,
    pub upgraded: bool,
}

//同一系升级替换原先的效果，其他系的等级和计时独立保留。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ClericBenefits {
    pub healing: Option<JobAura>,
    pub strength: Option<JobAura>,
    pub compassion: f32,
}

impl ClericBenefits {
    pub const NONE: Self = Self { healing: None, strength: None, compassion: 1.0 };

    //沿天赋引用读取光环和实际生效的增益，运行时不用再查物品标识。
    pub(super) fn apply(&mut self, registry: &ModRegistry, vfs: &ModVfs, perk: &Value, training: &mut super::BattleBenefits) -> Result<()> {
        let name = perk["buff_name"].as_str().ok_or_else(||
            AssetError::Definition(lang::trf("assets.vanilla.pastoral_talent_missing_buff_name", &[format_args!("{}", perk["id"])])))?;
        let doc = registry.load_merged_json(vfs, name)?;
        if let Some(factor) = parse_modifier(&doc["modifiers"], name, "compassion", "multiply")? {
            self.compassion = factor;
            return Ok(());
        }
        if doc["script"] != "stonehearth:buff_scripts:aura" { return training.apply(registry, vfs, perk); }
        let info = &doc["script_info"];
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.pastor_halo_s_invalid", &[format_args!("{name}"), format_args!("{key}")]));
        let effect = info["aura_buff"].as_str().ok_or_else(|| invalid("aura_buff"))?;
        let buff = registry.load_merged_json(vfs, effect)?;
        let number = |value: &Value| value.as_f64().map(|n| n as f32).filter(|n| n.is_finite() && *n > 0.0);
        let (slot, amount) = if buff["script"] == "stonehearth:buff_scripts:add_health" {
            (&mut self.healing, number(&buff["health_change"]).ok_or_else(|| invalid("health_change"))?)
        } else {
            let add = parse_modifier(&buff["modifiers"], effect, "muscle", "add")?
                .ok_or_else(|| invalid("modifiers.muscle.add"))?;
            (&mut self.strength, add)
        };
        *slot = Some(JobAura::read(name, info, effect, &buff, amount, perk["type"] == "apply_chained_buff")?);
        Ok(())
    }
}

impl JobAura {
    //牧师与骑士都使用光环脚本的半径和脉冲周期，持续时间从受益者的效果读取。
    pub(super) fn read(name: &str, info: &Value, effect: &str, buff: &Value, amount: f32, upgraded: bool) -> Result<Self> {
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.professional_halo_s_invalid", &[format_args!("{name}"), format_args!("{key}")]));
        let hours = |v: &Value| v.as_str().and_then(parse_duration_hours).filter(|n| n.is_finite() && *n > 0.0);
        let radius_sq = info["radius"].as_f64().map(|v| v as f32).filter(|v| *v > 0.0)
            .map(|v| v * v).filter(|v| v.is_finite()).ok_or_else(|| invalid("radius"))?;
        Ok(Self {
            effect_id: super::action_id(effect), radius_sq, amount, upgraded,
            period: hours(&info["pulse"]).ok_or_else(|| invalid("pulse"))?,
            duration: hours(&buff["duration"]).ok_or_else(|| invalid("duration"))?,
            immediate: info["pulse_immediately"] == true,
            affect_self: info["affect_self"] == true,
            target_enemies: info["target_enemies"] == true,
            unique: buff["unique_in_category"] == true,
        })
    }
}
