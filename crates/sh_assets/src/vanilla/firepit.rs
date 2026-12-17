use serde::{Deserialize, Serialize};

use super::MaterialRegistry;
use crate::defs::ResourceCatalog;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//炉火原料、围坐位置和动作权重按合并后的核心包定义读取。
#[derive(Debug, Deserialize)]
struct Definition {
    fuel: String,
    alarm_jitter_minutes: u8,
    seats: Vec<[i32; 2]>,
    breathing_weight: u16,
    warm_hands_weight: u16,
    sit_weight: u16,
}

//燃料按资源编号索引，时长分别对应男性和女性动作。
#[derive(Debug, Clone, Serialize)]
pub struct FirepitRules {
    pub fuels: Vec<bool>,
    pub alarm_jitter_minutes: u8,
    pub seats: Vec<[i32; 2]>,
    pub weights: [u32; 3],
    pub lighting: [f32; 2],
    pub breathing: f32,
    pub warming: f32,
    pub sitting_down: [f32; 2],
    pub sitting: [f32; 2],
}

impl FirepitRules {
    //原版烤手与呼吸在响应帧切换动作，点火和坐下则播放完整动画。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog,
                       materials: &MaterialRegistry) -> Result<Self> {
        let d: Definition = registry.definition(vfs, "sh_core:firepit")?;
        if d.alarm_jitter_minutes >= 60 {
            return Err(AssetError::Definition("sh_core:firepit 的闹钟偏移必须在一小时内".into()));
        }
        let Some((mask, extra)) = materials.query_mask(&d.fuel).filter(|_| !d.fuel.trim().is_empty()) else {
            return Err(AssetError::Definition(format!("sh_core:firepit 的燃料标签无效 {}", d.fuel)));
        };
        let fuels: Vec<_> = resources.ids().map(|id| {
            let m = &resources.get(id).meta;
            m.material_mask.contains_all(mask) && extra.iter().all(|key| m.extra_tags.contains(key))
        }).collect();
        if !fuels.contains(&true) {
            return Err(AssetError::Definition(format!("sh_core:firepit 没有符合 {} 的燃料", d.fuel)));
        }
        let weights = [d.breathing_weight, d.warm_hands_weight, d.sit_weight].map(u32::from);
        if weights == [0; 3] || d.seats.is_empty() || d.seats.iter().enumerate().any(|(n, p)|
            *p == [0, 0] || d.seats[..n].contains(p)) {
            return Err(AssetError::Definition("sh_core:firepit 需要有效的围炉位置和非零的动作总权重".into()));
        }
        let response = |name: &str| -> Result<f32> {
            let path = format!("stonehearth/data/rigs/entities/humans/effects/{name}.json");
            let doc = registry.load_merged_json(vfs, &path)?;
            doc["tracks"]["animation"]["response_frame"].as_u64().filter(|n| *n > 0)
                .map(|n| n as f32 / 30.0).ok_or_else(|| AssetError::Definition(format!("{path} 缺少有效的动作响应帧")))
        };
        Ok(Self {
            fuels, seats: d.seats, weights, alarm_jitter_minutes: d.alarm_jitter_minutes,
            lighting: super::human_effect_seconds(vfs, registry, "light_fire")?,
            breathing: response("idle_breathe")?,
            warming: response("idle_warm_hands")?,
            sitting_down: super::human_effect_seconds(vfs, registry, "sit_on_ground")?,
            sitting: super::human_effect_seconds(vfs, registry, "sitting_idle")?,
        })
    }
}
