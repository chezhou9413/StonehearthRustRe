use crate::i18n as lang;
use serde::Serialize;
use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vanilla::jobs::{BattleItem, JobClip, cast_timing};
use crate::vfs::ModVfs;

//敌方牧师按职业的生效帧和自己的装备施法。
#[derive(Debug, Clone, Serialize)]
pub struct EnemyHealing {
    pub active: f32,
    pub cooldown: f32,
    pub range: f32,
    pub amount: f32,
    pub clip: JobClip,
}

impl EnemyHealing {
    //治疗加成只取自施法者的模板，近战肌力和难度伤害倍率不参与恢复量计算。
    pub(super) fn read(vfs: &ModVfs, registry: &ModRegistry, spells: &Value, item: &Value, template: &Value) -> Result<Self> {
        let (action, active, cooldown) = cast_timing(spells)?;
        let effect = registry.load_merged_json(vfs, &format!("stonehearth/data/rigs/entities/humans/effects/{action}.json"))?;
        let clip = JobClip::from_effect(vfs, registry, "humans/animations/male", &effect)?;
        if active > clip.end {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.enemy_s_treatment_framework_beyond", &[format_args!("{}", clip.path)])));
        }
        let book = BattleItem::read(item)?.healing.ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.lack_data_treatment_head_therapeutic").into()))?;
        let modifier = |key: &str| -> Result<f32> {
            let Some(value) = template["attributes"].get(key) else { return Ok(0.0) };
            value.as_f64().map(|v| v as f32).filter(|v| v.is_finite())
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.monster_s_limited", &[format_args!("{key}")])))
        };
        let amount = (book.amount * (1.0 + modifier("multiplicative_heal_modifier")?) + modifier("additive_heal_modifier")?).round();
        if !amount.is_finite() || amount <= 0.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.monster_must_have_positive_single").into()));
        }
        Ok(Self { active, cooldown, range: book.range, amount, clip })
    }
}
