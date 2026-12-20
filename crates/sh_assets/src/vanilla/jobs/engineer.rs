use crate::i18n as lang;
use super::JobClip;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;
use serde_json::Value;

//工匠每做一次动作的剪辑、有效时长和声音来源。
#[derive(Debug, Clone, serde::Serialize)]
pub struct WrenchAction {
    pub effect: &'static str,
    pub clip: JobClip,
    pub speed: f32,
}

impl WrenchAction {
    //动作速度只缩放动画时长，音效起点使用轨道里的实际时间。
    pub fn duration(&self) -> f32 {
        self.clip.end / self.speed
    }
}

//模拟和客户端共用职业工具、工作量和各骨架的扳手动作。
#[derive(Debug, Clone, serde::Serialize)]
pub struct EngineerRules {
    pub stop_distance: f32,
    pub threshold: u32,
    pub refill: u32,
    pub base: f32,
    pub diligence: f32,
    pub actions: [WrenchAction; 4],
}

impl EngineerRules {
    //按职业主手定义读取每轮效果。哥布林有独立动画，沿用人形效果轨道。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, constants: &Value) -> Result<Self> {
        let job = registry.load_merged_json(vfs, "stonehearth:jobs:engineer")?;
        let tool = job["equipment"]["mainhand"].as_str().ok_or_else(||
            AssetError::Definition(lang::tr("assets.vanilla.lack_master_tools_engineering_profession").into()))?;
        let doc = registry.load_merged_json(vfs, tool)?;
        let data = &doc["entity_data"]["stonehearth:repair_data"];
        let positive = |v: &Value, field: &str| {
            v[field].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.engineer_s_must_positive_integer", &[format_args!("{field}")])))
        };
        let diligence = constants["attribute_effects"]["DILIGENCE_REPAIR_AMOUNT_MULTIPLIER"]
            .as_f64().filter(|n| *n >= 0.0)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.engineers_must_hardworking_non_negative").into()))? as f32;
        let human = "stonehearth/data/rigs/entities/humans/effects/wrench.json";
        let rabbit = "stonehearth/data/rigs/entities/rabbit_biped/effects/wrench.json";
        let action = |effect: &'static str, dir: &str| -> Result<WrenchAction> {
            let track = registry.load_merged_json(vfs, effect)?;
            let clip = JobClip::from_effect(vfs, registry, dir, &track)?;
            let speed = track["tracks"]["animation"]["speed"].as_f64().unwrap_or(1.0) as f32;
            if !speed.is_finite() || speed <= 0.0 {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.speed_movement_must_positive", &[format_args!("{effect}")])));
            }
            Ok(WrenchAction { effect, clip, speed })
        };
        Ok(Self {
            stop_distance: constants["combat"]["REPAIR_STOP_DISTANCE"].as_f64().map(|v| v as f32)
                .filter(|v| v.is_finite() && *v >= 0.0)
                .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.engineers_must_have_non_negative").into()))?,
            threshold: positive(&constants["consumables"], "WEAPON_REFILL_THRESHOLD")?,
            refill: positive(data, "siege_weapon_repair_amount")?,
            base: positive(data, "base_repair_amount")? as f32,
            diligence,
            actions: [
                action(human, "humans/animations/male")?,
                action(human, "humans/animations/female")?,
                action(rabbit, "rabbit_biped/animations")?,
                action(human, "monster/goblins/goblin/animations")?,
            ],
        })
    }
}
