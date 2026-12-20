use crate::i18n::{self as lang, ExpectText as _};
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
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.gameplay.attribute_effects_must_non_negative", &[format_args!("{key}")])));
        //属性组件在实体和全局默认表都未声明该属性时返回零。
        let default_reproduction_rate = match constants["attributes"]["defaults"].get("reproduction_rate_multiplier") {
            Some(value) => value.as_f64().map(|n| n as f32).filter(|n| n.is_finite() && *n >= 0.0)
                .ok_or_else(|| AssetError::Definition(lang::tr("assets.gameplay.default_fertility_ratio_must_negative").into()))?,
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
        &self.vanilla.as_ref().expect_text("assets.gameplay.rules_animal_care_have_yet").constants.animal_care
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
    improved_buffs: Option<ImprovedBuffs>,
}

//关怀和屠宰异味在牧羊人取得同一项专长时一起切换。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImprovedBuffs {
    care_buff: String,
    stench_buff: String,
}

//每次恢复固定生命值，首次接触和状态结束是否触发由动物关怀定义指定。
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct CareHealing {
    pub amount: u8,
    pub pulse_hours: f32,
    pub immediate: bool,
    pub on_end: bool,
}

//同一档技能的关怀持续时间、产出倍率和异味惩罚。
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct ShepherdEffects {
    pub care_hours: f32,
    pub reproduction_multiplier: f32,
    pub renewal_multiplier: f32,
    pub healing: Option<CareHealing>,
    pub stench_hours: f32,
    pub stench_compassion: f32,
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
    effects: [ShepherdEffects; 2],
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
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.gameplay.time_frame_must_unit", &[format_args!("{uri}")])))
}

//再生、繁育与同情心分别读取各自的时间倍率或属性倍率。
fn multiplier(uri: &str, effect: &Value, key: &str) -> Result<f32> {
    effect["modifiers"][key]["multiply"].as_f64().map(|v| v as f32)
        .filter(|v| v.is_finite() && (*v > 0.0 || key == "compassion" && *v == 0.0))
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.gameplay.modifiers_multipliply_missing_invalid", &[format_args!("{uri}"), format_args!("{key}")])))
}

impl ShepherdEffects {
    //原始关怀只有繁育和产出倍率，带周期治疗的规则还需核对脉冲时长和恢复量。
    fn load(vfs: &ModVfs, registry: &ModRegistry, care_buff: &str, stench_buff: &str) -> Result<Self> {
        let care = registry.load_merged_json(vfs, care_buff)?;
        let stench = registry.load_merged_json(vfs, stench_buff)?;
        let healing = if care["script"] == "stonehearth:buff_scripts:periodic_health_modification" {
            let pulse = &care["script_info"];
            let invalid = || AssetError::Definition(lang::trf("assets.gameplay.care_treatment_requires_fixed_life", &[format_args!("{care_buff}")]));
            if pulse["is_percentage"] == true { return Err(invalid()); }
            let amount = pulse["health_change"].as_u64().and_then(|n| u8::try_from(n).ok())
                .filter(|v| *v > 0).ok_or_else(invalid)?;
            let pulse_hours = pulse["pulse"].as_str().and_then(parse_duration_hours)
                .filter(|v| v.is_finite() && *v > 0.0).ok_or_else(invalid)?;
            Some(CareHealing { amount, pulse_hours, immediate: pulse["pulse_immediately"] == true,
                on_end: pulse["pulse_on_destroy"] == true })
        } else { None };
        Ok(Self {
            care_hours: hours(care_buff, &care)?,
            reproduction_multiplier: multiplier(care_buff, &care, "reproduction_rate_multiplier")?,
            renewal_multiplier: multiplier(care_buff, &care, "renewable_resource_rate_multiplier")?,
            healing,
            stench_hours: hours(stench_buff, &stench)?,
            stench_compassion: multiplier(stench_buff, &stench, "compassion")?,
        })
    }
}

impl HerdingRules {
    //饲料使用普通关怀，直接接触按牧羊人已学会的专长选取。
    pub fn shepherd(&self, improved: bool) -> &ShepherdEffects {
        &self.effects[usize::from(improved)]
    }

    //走失范围必须覆盖吹哨和跟随范围，避免刚认领就放弃目标。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Self> {
        let cfg: HerdingDef = registry.definition(vfs, "sh_core:herding")?;
        for (name, value) in [("whistle_distance", cfg.whistle_distance), ("follow_distance", cfg.follow_distance),
            ("lost_distance", cfg.lost_distance), ("wait_seconds", cfg.wait_seconds),
            ("lead_speed_cap", cfg.lead_speed_cap)] {
            if !value.is_finite() || value <= 0.0 {
                return Err(AssetError::Definition(lang::trf("assets.gameplay.sh_core_herding_s_must", &[format_args!("{name}")])));
            }
        }
        if cfg.lost_distance <= cfg.whistle_distance.max(cfg.follow_distance) {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_herding_distance_lost").into()));
        }
        if !(0.0..cfg.lead_speed_cap).contains(&cfg.lead_speed_gap) {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_herding_lead_s").into()));
        }
        let pasture = registry.load_merged_json(vfs, PASTURE_DEFINITION)?;
        let stray_check_hours = pasture["components"]["stonehearth:shepherd_pasture"]["check_for_strays_interval"]
            .as_str().and_then(parse_duration_hours).filter(|n| n.is_finite() && *n > 0.0)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.gameplay.ranger_s_check_strays_interval").into()))?;
        let regular = ShepherdEffects::load(vfs, registry, &cfg.care_buff, &cfg.stench_buff)?;
        let improved = match cfg.improved_buffs {
            Some(pair) => ShepherdEffects::load(vfs, registry, &pair.care_buff, &pair.stench_buff)?,
            None => regular,
        };
        let starvation = "stonehearth:buffs:starving_animal";
        let starving = registry.load_merged_json(vfs, starvation)?;
        let freezing = "stonehearth:buffs:weather:cold:animal";
        let cold = registry.load_merged_json(vfs, freezing)?;
        let pulse = &cold["script_info"];
        let invalid = || AssetError::Definition(lang::trf("assets.gameplay.periodic_ineffectiveness", &[format_args!("{freezing}")]));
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
            effects: [regular, improved],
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
