use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;
use serde::{Deserialize, Serialize};

//动作标识在加载时解析，居民庆祝时只查枚举与时长。
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CelebrationAction {
    EmoteConfetti,
    EmoteDanceHandsup,
    EmoteDanceShuffle,
    EmoteDanceThemonkey,
    EmoteLaugh,
    EmoteApplaud,
    EmoteApplaudUpward,
}

//集合、揭幕与拆架按现实秒计时，只有庆祝的工期门槛使用游戏小时。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompletionRules {
    pub min_plan_nodes: u32,
    pub min_game_hours: f32,
    pub nearby_margin: i32,
    pub gather_radius: [i32; 2],
    pub gather_timeout_seconds: f32,
    pub celebration_seconds: f32,
    pub walk_radius: [i32; 2],
    pub rounds: u8,
    pub support_interval_ms: u32,
    pub supports_per_batch: usize,
    pub refund_percent: u8,
    pub debris_section_width: u8,
    pub debris_seconds: f32,
    pub emotes: Vec<CelebrationAction>,
    //嘉宾沿用同一抽取表，按各自的骨架解析效果文件。
    #[serde(skip)]
    pub(crate) emote_names: Vec<String>,
    #[serde(skip_deserializing)]
    pub walk_speed: f32,
    #[serde(skip_deserializing)]
    pub durations: [f32; 7],
}

impl CompletionRules {
    //沿用效果定义中的动画文件和播放速度，同名动作即使在抽取表中重复也只读一次。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Self> {
        let uri = "sh_core:building_completion";
        let data = registry.load_merged_json(vfs, uri)?;
        let mut rules: Self = serde_json::from_value(data.clone())
            .map_err(|source| AssetError::Json { uri: uri.into(), source })?;
        let valid_radius = |[min, max]: [i32; 2]| min >= 0 && min <= max;
        if rules.nearby_margin < 0 || !valid_radius(rules.gather_radius) || !valid_radius(rules.walk_radius) {
            return Err(AssetError::Definition(format!("{uri} 集合和走动范围应为非负数，内圈不能超过外圈")));
        }
        if !rules.min_game_hours.is_finite() || rules.min_game_hours < 0.0
            || !rules.gather_timeout_seconds.is_finite() || rules.gather_timeout_seconds <= 0.0
            || !rules.celebration_seconds.is_finite() || rules.celebration_seconds <= 0.0
            || rules.support_interval_ms == 0 || rules.supports_per_batch == 0 || rules.rounds == 0 || rules.emotes.is_empty()
        {
            return Err(AssetError::Definition(format!("{uri} 需要非负工期、正数计时与批量，且至少有一种庆祝动作")));
        }
        if rules.refund_percent > 100 || rules.debris_section_width == 0
            || !rules.debris_seconds.is_finite() || rules.debris_seconds <= 0.0 {
            return Err(AssetError::Definition(format!("{uri} 回收比例须在 0 至 100 之间，碎块分区宽度和消散时间须为正数")));
        }
        let buff = registry.load_merged_json(vfs, "stonehearth:buffs:celebrating")?;
        rules.walk_speed = buff["modifiers"]["speed"]["multiply"].as_f64().map(|n| n as f32)
            .filter(|n| n.is_finite() && *n > 0.0)
            .ok_or_else(|| AssetError::Definition("庆祝状态缺少有效的移动速度倍率".into()))?;
        for (i, &action) in rules.emotes.iter().enumerate() {
            let name = data["emotes"][i].as_str().expect("庆祝动作已按枚举校验");
            rules.emote_names.push(name.to_owned());
            let duration = &mut rules.durations[action as usize];
            if *duration > 0.0 { continue; }
            let path = format!("stonehearth/data/rigs/entities/humans/effects/{name}.json");
            let effect = registry.load_merged_json(vfs, &path)?;
            let animation = &effect["tracks"]["animation"];
            let file = animation["animation"].as_str()
                .ok_or_else(|| AssetError::Definition(format!("{path} 缺少庆祝动画")))?;
            let clip = format!("stonehearth/data/rigs/entities/humans/animations/male/{file}");
            let speed = animation["speed"].as_f64().unwrap_or(1.0) as f32;
            *duration = crate::rig::load_animation(vfs, registry, file, &clip)?.duration_sec() / speed;
            if !duration.is_finite() || *duration <= 0.0 {
                return Err(AssetError::Definition(format!("{path} 的庆祝时长或动作速度无效")));
            }
        }
        Ok(rules)
    }

    //施工与拆除使用相同的撤架节拍。
    pub fn support_interval(&self) -> f32 { self.support_interval_ms as f32 / 1000.0 }
}
