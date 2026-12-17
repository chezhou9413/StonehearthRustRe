use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;
use serde::Deserialize;

//职业经验曲线和生产、照护等职业专长的数值。
#[derive(Clone, Copy, Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct CareerRules {
    pub first_level_xp: u32,
    pub additional_level_xp: u32,
    pub promotion_retry_minutes: u16,
    pub golem_move_speed: f32,
    pub golem_work_speed: f32,
    pub herbalist_heal_multiplier: f32,
    pub cleric_heal_range: f32,
    pub abundant_shearing: u16,
    pub improved_search_multiplier: f32,
    pub survivalist_loss_multiplier: f32,
    pub trapper_loot_rolls: u8,
    pub enhanced_capture_bonus: f32,
}

impl CareerRules {
    //读取并校验职业成长配置。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Self> {
        let cfg: Self = registry.definition(vfs, "sh_core:careers")?;
        if cfg.promotion_retry_minutes == 0 {
            return Err(AssetError::Definition(
                "sh_core:careers 的 promotion_retry_minutes 必须大于零".into(),
            ));
        }
        if cfg.first_level_xp == 0 {
            return Err(AssetError::Definition(
                "sh_core:careers 的 first_level_xp 必须大于零".into(),
            ));
        }
        for (key, value) in [
            ("survivalist_loss_multiplier", cfg.survivalist_loss_multiplier),
            ("enhanced_capture_bonus", cfg.enhanced_capture_bonus),
        ] {
            if !(0.0..=1.0).contains(&value) {
                return Err(AssetError::Definition(format!("sh_core:careers 的 {key} 必须在 0 至 1 之间")));
            }
        }
        for (key, value) in [
            ("golem_move_speed", cfg.golem_move_speed),
            ("golem_work_speed", cfg.golem_work_speed),
            ("herbalist_heal_multiplier", cfg.herbalist_heal_multiplier),
            ("cleric_heal_range", cfg.cleric_heal_range),
            ("improved_search_multiplier", cfg.improved_search_multiplier),
        ] {
            if !value.is_finite() || value <= 0.0 {
                return Err(AssetError::Definition(format!("sh_core:careers 的 {key} 必须是正有限数")));
            }
        }
        if cfg.abundant_shearing == 0 || cfg.trapper_loot_rolls == 0 {
            return Err(AssetError::Definition("sh_core:careers 的 abundant_shearing 和 trapper_loot_rolls 必须大于零".into()));
        }
        Ok(cfg)
    }

}
