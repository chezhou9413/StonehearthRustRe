use crate::i18n as lang;
use crate::vfs::ModVfs;
use serde::{Deserialize, Serialize};

//访客对居民的短效影响按人抽取时长，空中来客按城镇抽取一次。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GuestEffect {
    pub label: String,
    pub icon: String,
    pub visual: Option<String>,
    pub minutes: [u16; 2],
    pub effect: GuestEffectKind,
}

//形象和属性效果都由委托定义选择，不改变居民的初始装扮和基础属性。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GuestEffectKind {
    Fright { courage_percent: u8, menace_percent: u8 },
    Fatigue { willpower_percent: u8 },
    Fog { speed_cap: u8 },
    Dance { radius: u8 },
    HairDye { colors: Vec<String> },
    Shower { models: Vec<String>, interval: [u16; 2], height: u8, radius: u8, scale_percent: u8 },
}

impl GuestEffect {
    //所有候选模型、材质和图标在开局前检查，限制单场可生成的访客数。
    pub(super) fn validate(&self, vfs: &ModVfs) -> Result<(), String> {
        let range = |[lo, hi]: [u16; 2]| lo > 0 && hi >= lo;
        let files = |paths: &[String], ext: &str| !paths.is_empty() && paths.len() <= 256
            && paths.iter().all(|p| p.ends_with(ext) && vfs.contains_file(p));
        if let Some(path) = &self.visual && (!path.ends_with(".json") || !vfs.contains_file(path)) {
            return Err(lang::trf("assets.encounters.status_effects_invalid", &[format_args!("{}", self.label), format_args!("{}", path)]));
        }
        if self.label.is_empty() || !vfs.contains_file(&self.icon) || !range(self.minutes) {
            return Err(lang::trf("assets.encounters.status_name_icon_valid_minutes", &[format_args!("{}", self.icon)]));
        }
        let valid = match &self.effect {
            GuestEffectKind::Fright { courage_percent, menace_percent } => *courage_percent <= 100 && *menace_percent <= 100,
            GuestEffectKind::Fatigue { willpower_percent } => *willpower_percent <= 100,
            GuestEffectKind::Fog { speed_cap } => *speed_cap > 0,
            GuestEffectKind::Dance { radius } => *radius > 0 && *radius <= 16,
            GuestEffectKind::HairDye { colors } => files(colors, ".json"),
            GuestEffectKind::Shower { models, interval, height, radius, scale_percent } =>
                range(*interval) && self.minutes[1].div_ceil(interval[0]) <= 128 && files(models, ".qb")
                    && *height > 0 && *scale_percent > 0 && *radius > 0,
        };
        if valid { Ok(()) } else { Err(lang::trf("assets.encounters.status_resources_parameters_valid", &[format_args!("{}", self.label)])) }
    }
}
