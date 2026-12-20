use crate::i18n as lang;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{TraitsAndThoughtsCatalog, constants::parse_duration_hours, jobs::JobClip};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//观察器脚本中的计时间隔和疼痛分段，数值与对应想法由核心包指定。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HealthBehavior {
    pub special_care: Option<super::medicine::Sources>,
    pub regeneration_interval_seconds: [u16; 2],
    pub pain_limits: [f32; 4],
    pub pain_thoughts: [String; 4],
    pub despair_repetitions: u8,
}

//同一骨架的操作、勘察和重伤待机动作，服务端只读取帧数。
#[derive(Debug, Clone, Serialize)]
pub struct CareClips {
    pub treatment: JobClip,
    pub survey: JobClip,
    pub despair: JobClip,
}

impl CareClips {
    //包扎按响应帧进入下一轮，未指定响应帧的骨架用完整时长。
    fn load(vfs: &ModVfs, registry: &ModRegistry, rig: &str, dir: &str) -> Result<Self> {
        let effect = |name: &str| registry.load_merged_json(vfs,
            &format!("stonehearth/data/rigs/entities/{rig}/effects/{name}.json"));
        let fiddle = effect("fiddle")?;
        let mut treatment = JobClip::from_effect(vfs, registry, dir, &fiddle)?;
        if let Some(frame) = fiddle.pointer("/tracks/animation/response_frame") {
            treatment.end = frame.as_u64().map(|n| n as f32 / crate::rig::FRAMES_PER_SECOND)
                .filter(|s| *s > 0.0 && *s <= treatment.end)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.package_response_frame_beyond_action", &[format_args!("{rig}")])))?;
        }
        let survey = JobClip::from_effect(vfs, registry, dir, &effect("idle_look_around")?)?;
        Ok(Self { treatment, survey, despair: JobClip::from_effect(vfs, registry, dir, &effect("idle_despair")?)? })
    }
}

//受伤和治疗状态共用图标，联机只比较影响结算的内容。
#[derive(Debug, Clone)]
pub struct CareIcons {
    pub injured: String,
    pub severe: String,
    pub resting: String,
    pub treated: String,
    pub recovering: String,
}

//伤势、休养和自然恢复由同一套合并后的职业与居民数据驱动。
#[derive(Debug, Clone, Serialize)]
pub struct HealthRules {
    pub special: Option<super::medicine::Rules>,
    pub behavior: HealthBehavior,
    pub severe_ratio: f32,
    pub alert_ratio: f32,
    pub alert_hp: f32,
    pub severe_speed: f32,
    pub injured_speed: f32,
    pub resting_willpower: f32,
    pub multiplier: f32,
    pub exponent: f32,
    pub treatment_hours: f32,
    pub despair_chance: f32,
    pub male: CareClips,
    pub female: CareClips,
    pub rabbit: CareClips,
    pub goblin: CareClips,
    #[serde(skip)]
    pub icons: CareIcons,
}

impl HealthRules {
    //按状态定义解析速度、意志力、治疗冷却和动作权重。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, constants: &Value, injury: f32) -> Result<Self> {
        let behavior: HealthBehavior = registry.definition(vfs, "sh_core:health")?;
        let [min, max] = behavior.regeneration_interval_seconds;
        let limits = behavior.pain_limits;
        if min == 0 || min > max || behavior.despair_repetitions == 0
            || limits[0] <= 0.0 || limits[3] > 1.0 || !limits.windows(2).all(|s| s[0] < s[1]) {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.sh_core_health_invalid_recovery").into()));
        }
        let buff = |name: &str| -> Result<_> {
            let uri = format!("stonehearth:buffs:{name}");
            let doc = registry.load_merged_json(vfs, &uri)?;
            let base = registry.resolve_uri(&uri, "")?;
            let icon = doc["icon"].as_str().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_icon_2", &[format_args!("{uri}")])))?;
            let path = registry.resolve_uri(icon, &registry.entity_json_path(&base))?;
            Ok((doc, path))
        };
        let number = |doc: &Value, path: &str| doc.pointer(path).and_then(Value::as_f64)
            .map(|n| n as f32).filter(|n| n.is_finite() && *n >= 0.0)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.health_rules_non_negative_limit", &[format_args!("{path}")])));
        let (injured, injured_icon) = buff("injured")?;
        let (severe, severe_icon) = buff("severely_injured")?;
        let (bed, resting) = buff("bed_ridden")?;
        let (_, treated) = buff("recently_treated")?;
        let (_, recovering) = buff("recuperating")?;
        let special = behavior.special_care.as_ref().map(|data| super::medicine::Rules::load(vfs, registry, data)).transpose()?;
        let treatment_hours = constants["health"]["RECENTLY_TREATED_DURATION"].as_str()
            .and_then(parse_duration_hours).filter(|t| t.is_finite() && *t >= 0.0)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.receently_trated_duration_valid_drug").into()))?;
        let severe_ratio = number(constants, "/health/SEVERELY_INJURED_PERCENTAGE")?;
        let alert_ratio = number(constants, "/health/INJURED_PERCENTAGE")?;
        if alert_ratio > 1.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.health_early_warning_rate_cannot").into()));
        }
        let despair = number(constants, "/weights/idle/DESPAIR")?;
        let total = despair + number(constants, "/weights/idle/WANDER_WHEN_BORED")?
            + number(constants, "/weights/idle/WEIGHTED")?;
        if severe_ratio >= injury || total <= 0.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.serious_injury_line_must_lower").into()));
        }
        Ok(Self {
            treatment_hours: special.as_ref().map_or(treatment_hours, |r| r.treated_hours),
            behavior, special, severe_ratio, alert_ratio, despair_chance: despair / total,
            alert_hp: number(constants, "/health/IMMINENT_DEATH")?,
            severe_speed: number(&severe, "/modifiers/speed/multiply")?,
            injured_speed: number(&injured, "/modifiers/speed/multiply")?,
            resting_willpower: number(&bed, "/modifiers/willpower/add")?,
            multiplier: number(constants, "/attribute_effects/WILLPOWER_HEALTH_REGEN_MULTIPLIER")?,
            exponent: number(constants, "/attribute_effects/WILLPOWER_HEALTH_REGEN_EXPONENT")?,
            male: CareClips::load(vfs, registry, "humans", "humans/animations/male")?,
            female: CareClips::load(vfs, registry, "humans", "humans/animations/female")?,
            rabbit: CareClips::load(vfs, registry, "rabbit_biped", "rabbit_biped/animations")?,
            goblin: CareClips::load(vfs, registry, "monster/goblins/goblin", "monster/goblins/goblin/animations")?,
            icons: CareIcons { injured: injured_icon, severe: severe_icon, resting, treated, recovering },
        })
    }

    //康复时只移除互斥的健康想法，防止误删其他心情来源。
    pub(super) fn validate_thoughts(&self, catalog: &TraitsAndThoughtsCatalog) -> Result<()> {
        for key in &self.behavior.pain_thoughts {
            let thought = catalog.find_thought(key).map(|id| catalog.get_thought(id));
            if !thought.is_some_and(|t| t.category == "stonehearth:thoughts:health" && t.mutually_exclusive) {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.sh_core_health_s_must", &[format_args!("{key}")])));
            }
        }
        Ok(())
    }
}
