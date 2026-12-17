use serde::Deserialize;
use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vanilla::constants::{parse_duration_hours, parse_duration_minutes};
use crate::vanilla::crops_ecology::PASTURE_DEFINITION;
use crate::vfs::ModVfs;

//动物照料使用同情心系数和物种未指定属性时的默认值。
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct AnimalCareRules {
    pub search_bonus: f32,
    pub care_chance: f32,
    pub extra_pet_compassion: f32,
    pub default_reproduction_rate: f32,
}

impl AnimalCareRules {
    //属性系数可以为零，阈值与概率均以属性点计。
    pub(crate) fn read(constants: &Value) -> Result<Self> {
        let effects = &constants["attribute_effects"];
        let number = |key: &str| effects[key].as_f64().map(|n| n as f32)
            .filter(|n| n.is_finite() && *n >= 0.0)
            .ok_or_else(|| AssetError::Definition(format!("attribute_effects.{key} 必须为非负有限数")));
        //原版属性组件在实体和全局默认表都未声明该属性时返回零。
        let default_reproduction_rate = match constants["attributes"]["defaults"].get("reproduction_rate_multiplier") {
            Some(value) => value.as_f64().map(|n| n as f32).filter(|n| n.is_finite() && *n >= 0.0)
                .ok_or_else(|| AssetError::Definition("默认繁育倍率必须为非负有限数".into()))?,
            None => 0.0,
        };
        Ok(Self {
            search_bonus: number("COMPASSION_SHEPHERD_SHEEP_MULTIPLIER")?,
            care_chance: number("COMPASSION_SHEPHERD_BUFF_CHANCE_MULTIPLIER")?,
            extra_pet_compassion: number("COMPASSION_TRAPPER_TWO_PETS_THRESHOLD")?,
            default_reproduction_rate,
        })
    }
}

impl crate::defs::ResourceCatalog {
    //职业行为共用加载阶段编译的动物照料参数。
    pub fn animal_care(&self) -> &AnimalCareRules {
        &self.vanilla.as_ref().expect("动物照料规则尚未编译").constants.animal_care
    }
}

//核心包指定跟随范围与效果来源，数值修正取自合并后的增益定义。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HerdingDef {
    whistle_distance: f32,
    follow_distance: f32,
    lost_distance: f32,
    wait_seconds: f32,
    lead_speed_cap: f32,
    lead_speed_gap: f32,
    care_buff: String,
    stench_buff: String,
}

//牧场派工和牲畜周期共用的参数。距离按格计，状态时长按游戏小时计。
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct HerdingRules {
    pub whistle_distance: f32,
    pub follow_distance: f32,
    pub lost_distance: f32,
    pub wait_seconds: f32,
    pub lead_speed_cap: f32,
    pub lead_speed_gap: f32,
    pub stray_check_hours: f32,
    pub care_hours: f32,
    pub reproduction_multiplier: f32,
    pub renewal_multiplier: f32,
    pub stench_hours: f32,
    pub stench_compassion: f32,
    pub starving_speed: f32,
    pub starving_reproduction: f32,
    pub cold_speed: f32,
    pub cold_reproduction: f32,
    pub cold_hours: f32,
    pub cold_pulse_hours: f32,
    pub cold_damage: u8,
    pub cold_immediate: bool,
}

//照料和异味均为固定时长，不能忽略随机时长表达式中的附加部分。
fn hours(uri: &str, effect: &Value) -> Result<f32> {
    effect["duration"].as_str().filter(|s| !s.contains('+')).and_then(parse_duration_minutes)
        .filter(|t| t.is_finite() && *t > 0.0).map(|t| t / 60.0)
        .ok_or_else(|| AssetError::Definition(format!("{uri} 的 duration 必须是带单位的正时长")))
}

//再生、繁育与同情心分别读取各自的时间倍率或属性倍率。
fn multiplier(uri: &str, effect: &Value, key: &str) -> Result<f32> {
    effect["modifiers"][key]["multiply"].as_f64().map(|v| v as f32)
        .filter(|v| v.is_finite() && (*v > 0.0 || key == "compassion" && *v == 0.0))
        .ok_or_else(|| AssetError::Definition(format!("{uri} 的 modifiers.{key}.multiply 缺失或无效")))
}

impl HerdingRules {
    //走失范围必须覆盖吹哨和跟随范围，避免刚认领就放弃目标。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Self> {
        let cfg: HerdingDef = registry.definition(vfs, "sh_core:herding")?;
        for (name, value) in [("whistle_distance", cfg.whistle_distance), ("follow_distance", cfg.follow_distance),
            ("lost_distance", cfg.lost_distance), ("wait_seconds", cfg.wait_seconds),
            ("lead_speed_cap", cfg.lead_speed_cap)] {
            if !value.is_finite() || value <= 0.0 {
                return Err(AssetError::Definition(format!("sh_core:herding 的 {name} 必须为有限正数")));
            }
        }
        if cfg.lost_distance <= cfg.whistle_distance.max(cfg.follow_distance) {
            return Err(AssetError::Definition("sh_core:herding 的走失距离必须大于吹哨及跟随距离".into()));
        }
        if !(0.0..cfg.lead_speed_cap).contains(&cfg.lead_speed_gap) {
            return Err(AssetError::Definition("sh_core:herding 的领队速度差必须非负且小于速度上限".into()));
        }
        let pasture = registry.load_merged_json(vfs, PASTURE_DEFINITION)?;
        let stray_check_hours = pasture["components"]["stonehearth:shepherd_pasture"]["check_for_strays_interval"]
            .as_str().and_then(parse_duration_hours).filter(|n| n.is_finite() && *n > 0.0)
            .ok_or_else(|| AssetError::Definition("牧场的 check_for_strays_interval 必须为正时长".into()))?;
        let care = registry.load_merged_json(vfs, &cfg.care_buff)?;
        let stench = registry.load_merged_json(vfs, &cfg.stench_buff)?;
        let starvation = "stonehearth:buffs:starving_animal";
        let starving = registry.load_merged_json(vfs, starvation)?;
        let freezing = "stonehearth:buffs:weather:cold:animal";
        let cold = registry.load_merged_json(vfs, freezing)?;
        let pulse = &cold["script_info"];
        let invalid = || AssetError::Definition(format!("{freezing} 的受冻伤害或周期无效"));
        let cold_pulse_hours = pulse["pulse"].as_str().and_then(parse_duration_hours)
            .filter(|v| v.is_finite() && *v > 0.0).ok_or_else(invalid)?;
        let cold_damage = pulse["health_change"].as_i64().and_then(i64::checked_neg)
            .and_then(|v| u8::try_from(v).ok()).ok_or_else(invalid)?;
        Ok(Self {
            whistle_distance: cfg.whistle_distance,
            follow_distance: cfg.follow_distance,
            lost_distance: cfg.lost_distance,
            wait_seconds: cfg.wait_seconds,
            lead_speed_cap: cfg.lead_speed_cap,
            lead_speed_gap: cfg.lead_speed_gap,
            stray_check_hours,
            care_hours: hours(&cfg.care_buff, &care)?,
            reproduction_multiplier: multiplier(&cfg.care_buff, &care, "reproduction_rate_multiplier")?,
            renewal_multiplier: multiplier(&cfg.care_buff, &care, "renewable_resource_rate_multiplier")?,
            stench_hours: hours(&cfg.stench_buff, &stench)?,
            stench_compassion: multiplier(&cfg.stench_buff, &stench, "compassion")?,
            starving_speed: multiplier(starvation, &starving, "speed")?,
            starving_reproduction: multiplier(starvation, &starving, "reproduction_rate_multiplier")?,
            cold_speed: multiplier(freezing, &cold, "speed")?,
            cold_reproduction: multiplier(freezing, &cold, "reproduction_rate_multiplier")?,
            cold_hours: hours(freezing, &cold)?,
            cold_pulse_hours,
            cold_damage,
            cold_immediate: pulse["pulse_immediately"].as_bool().ok_or_else(invalid)?,
        })
    }
}
