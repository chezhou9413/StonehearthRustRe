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
            .ok_or_else(|| AssetError::Definition(format!("教授特质的 {key} 必须是 0 至 255 的整数")));
        let min = number("bridge.min", &steps["min"])?;
        let max = number("bridge.max", &steps["max"])?;
        if min == 0 || min > max {
            return Err(AssetError::Definition("教授授课的接话次数下限必须大于零且不超过上限".into()));
        }
        let student_max_level = number("target_level_threshold", &talk["target_level_threshold"])?;
        let teaching_fraction = talk["target_exp_gain_percentage"].as_f64().filter(|v| (0.0..=1.0).contains(v))
            .ok_or_else(|| AssetError::Definition("教授特质的 target_exp_gain_percentage 必须在 0 到 1 之间".into()))? as f32;
        let curiosity_factor = constants["attribute_effects"]["CURIOSITY_EXPERIENCE_MULTIPLER"]
            .as_f64().map(|v| v as f32).filter(|n| n.is_finite() && *n >= 0.0)
            .ok_or_else(|| AssetError::Definition("CURIOSITY_EXPERIENCE_MULTIPLER 必须是非负数".into()))?;
        let town_protection_seconds = constants["town_protection"]["SECS_FOR_XP_GAIN"].as_u64()
            .and_then(|n| u32::try_from(n).ok()).filter(|&n| n > 0)
            .ok_or_else(|| AssetError::Definition("town_protection.SECS_FOR_XP_GAIN 必须是正整数".into()))?;
        let combat_radius_sq = constants["exp"]["EXP_REWARD_RADIUS"].as_f64().filter(|n| *n > 0.0)
            .map(|n| (n as f32).powi(2)).filter(|n| n.is_finite())
            .ok_or_else(|| AssetError::Definition("EXP_REWARD_RADIUS 必须是有效的正数".into()))?;
        Ok(Self { town_protection_seconds, combat_radius_sq, curiosity_factor, teaching_fraction,
            student_max_level, teaching_steps: [min, max] })
    }
}

impl ResourceCatalog {
    //角色资料、交谈和工作奖励都使用当前内容包的经验参数。
    pub fn experience_rules(&self) -> &ExperienceRules {
        &self.vanilla.as_ref().expect("职业经验规则尚未加载").constants.experience
    }
}
