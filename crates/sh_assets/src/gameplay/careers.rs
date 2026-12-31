use crate::i18n as lang;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vanilla::jobs::JobClip;
use crate::vfs::ModVfs;
use serde::Deserialize;

//职业经验曲线和生产、照护等职业专长的数值。
#[derive(Clone, Copy, Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct CareerRules {
    pub first_level_xp: u32,
    pub additional_level_xp: u32,
    pub promotion_retry_minutes: u16,
    pub hearthling_move_speed: f32,
    pub golem_move_speed: f32,
    pub golem_work_speed: f32,
    pub blacksmith_speed_per_level: f32,
    pub barracks_guards: u8,
    pub return_distance: std::num::NonZeroU16,
    #[serde(skip_deserializing)]
    pub golem_fiddle_seconds: f32,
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
        let mut cfg: Self = registry.definition(vfs, "sh_core:careers")?;
        cfg.golem_fiddle_seconds = JobClip::fiddle(vfs, registry, "golems/golem_ogre", "monster/ogre/animations")?.end;
        if cfg.promotion_retry_minutes == 0 {
            return Err(AssetError::Definition(
                lang::tr("assets.gameplay.sh_core_careers_program_retry").into(),
            ));
        }
        if cfg.first_level_xp == 0 {
            return Err(AssetError::Definition(
                lang::tr("assets.gameplay.sh_core_careers_first_level").into(),
            ));
        }
        for (key, value) in [
            ("survivalist_loss_multiplier", cfg.survivalist_loss_multiplier),
            ("blacksmith_speed_per_level", cfg.blacksmith_speed_per_level),
            ("enhanced_capture_bonus", cfg.enhanced_capture_bonus),
        ] {
            if !(0.0..=1.0).contains(&value) {
                return Err(AssetError::Definition(lang::trf("assets.gameplay.sh_core_careers_s_must", &[format_args!("{key}")])));
            }
        }
        for (key, value) in [
            ("hearthling_move_speed", cfg.hearthling_move_speed),
            ("golem_move_speed", cfg.golem_move_speed),
            ("golem_work_speed", cfg.golem_work_speed),
            ("herbalist_heal_multiplier", cfg.herbalist_heal_multiplier),
            ("cleric_heal_range", cfg.cleric_heal_range),
            ("improved_search_multiplier", cfg.improved_search_multiplier),
        ] {
            if !value.is_finite() || value <= 0.0 {
                return Err(AssetError::Definition(lang::trf("assets.gameplay.sh_core_careers_s_positive", &[format_args!("{key}")])));
            }
        }
        if cfg.abundant_shearing == 0 || cfg.trapper_loot_rolls == 0 {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_careers_abundant_sheling").into()));
        }
        Ok(cfg)
    }

}
