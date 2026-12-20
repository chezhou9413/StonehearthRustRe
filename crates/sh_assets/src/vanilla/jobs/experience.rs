use crate::i18n::{self as lang, ExpectText as _};
use crate::{defs::ResourceCatalog, error::{AssetError, Result}, manifest::ModRegistry, vfs::ModVfs};
use serde_json::Value;

//基础职业经验表之外的全局修正与教授授课规则。
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct ExperienceRules {
    pub town_protection_seconds: u32,
    pub combat_radius_sq: f32,
    pub curiosity_factor: f32,
    pub teaching_fraction: f32,
    pub student_max_level: u8,
    pub teaching_steps: [u8; 2],
}

impl ExperienceRules {
    //职业经验和教授授课使用同一份属性与特质定义。
    pub(crate) fn read(vfs: &ModVfs, registry: &ModRegistry, constants: &Value) -> Result<Self> {
        let professor = registry.load_merged_json(vfs, "stonehearth:traits:professor")?;
        let talk = &professor["data"]["conversation"];
        let steps = &talk["steps"]["bridge"];
        let number = |key: &str, v: &Value| v.as_u64().and_then(|n| u8::try_from(n).ok())
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.professor_s_character_must_integers", &[format_args!("{key}")])));
        let min = number("bridge.min", &steps["min"])?;
        let max = number("bridge.max", &steps["max"])?;
        if min == 0 || min > max {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.lower_limit_delivery_lectures_shall").into()));
        }
        let student_max_level = number("target_level_threshold", &talk["target_level_threshold"])?;
        let teaching_fraction = talk["target_exp_gain_percentage"].as_f64().filter(|v| (0.0..=1.0).contains(v))
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.quality_professor_s_target_exp").into()))? as f32;
        let curiosity_factor = constants["attribute_effects"]["CURIOSITY_EXPERIENCE_MULTIPLER"]
            .as_f64().map(|v| v as f32).filter(|n| n.is_finite() && *n >= 0.0)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.curiosity_experience_multipleer_must_non").into()))?;
        let town_protection_seconds = constants["town_protection"]["SECS_FOR_XP_GAIN"].as_u64()
            .and_then(|n| u32::try_from(n).ok()).filter(|&n| n > 0)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.down_protection_secs_xp_gain").into()))?;
        let combat_radius_sq = constants["exp"]["EXP_REWARD_RADIUS"].as_f64().filter(|n| *n > 0.0)
            .map(|n| (n as f32).powi(2)).filter(|n| n.is_finite())
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.exp_reward_radicus_must_valid").into()))?;
        Ok(Self { town_protection_seconds, combat_radius_sq, curiosity_factor, teaching_fraction,
            student_max_level, teaching_steps: [min, max] })
    }
}

impl ResourceCatalog {
    //角色资料、交谈和工作奖励都使用当前内容包的经验参数。
    pub fn experience_rules(&self) -> &ExperienceRules {
        &self.vanilla.as_ref().expect_text("assets.vanilla.rules_professional_experience_have_yet").constants.experience
    }
}
