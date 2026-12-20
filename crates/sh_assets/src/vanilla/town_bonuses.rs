use crate::i18n::{self as lang, ExpectText as _};
use super::{constants::parse_duration_minutes, jobs::parse_modifier};
use crate::{defs::ResourceCatalog, error::{AssetError, Result}, manifest::ModRegistry, vfs::ModVfs};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

//清晨抽取时按顺序累加权重，运行中直接按枚举下标读取定义。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(usize)]
pub enum CheerDay {
    Peasant, Racing, Health, Hero, Wisdom, Muse, Jungle, Fast, Vigil, Poultry,
}

//核心包指定脚本中的权重和增益引用，增益本身由挂载的内容包定义。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    buff: String,
    weight: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bindings {
    deity: String,
    wolf: String,
    mining_double_chance: f32,
    growth_multiplier: f32,
    fast_minutes: u16,
    vigil_minutes: u16,
    poultry_minutes: [u16; 2],
    poultry_height: u16,
    poultry_gravity: f32,
    poultry_depart_hours: u16,
    days: BTreeMap<CheerDay, Choice>,
}

//三个属性依次为心智、体魄、精神。
#[derive(Debug, Clone, Serialize)]
pub struct Shrine {
    pub attributes: [u8; 3],
    #[serde(skip)]
    pub icon: String,
}

//个人日祝福和城镇日祝福的图标来自各自生效的增益。
#[derive(Debug, Clone, Serialize)]
pub struct DayRule {
    pub kind: CheerDay,
    pub minutes: f32,
    weight: f32,
    #[serde(skip)]
    pub icon: String,
}

//康复日使用个人增益的周期和生效时点。
#[derive(Debug, Clone, Serialize)]
pub struct Recovery {
    pub amount: f32,
    pub minutes: f32,
    pub immediate: bool,
    pub on_expiry: bool,
}

//服务端、单机模拟和界面共用同一套城镇奖励参数。
#[derive(Debug, Clone, Serialize)]
pub struct TownBonuses {
    pub deity: Shrine,
    pub wolf: Option<Shrine>,
    pub mining_double_chance: f32,
    days: Vec<DayRule>,
    total_weight: f32,
    pub peasant_speed: f32,
    pub racing_speed: f32,
    pub hero_speed: f32,
    pub hero_muscle: f32,
    pub hero_courage: f32,
    pub wisdom_multiplier: f32,
    pub muse_inspiration: f32,
    pub growth_multiplier: f32,
    pub recovery: Recovery,
    pub fast_minutes: u16,
    pub vigil_minutes: u16,
    pub poultry_minutes: [u16; 2],
    pub poultry_height: u16,
    pub poultry_gravity: f32,
    pub poultry_depart_hours: u16,
}

//同时核对图标路径和重复施加方式，防止载入无法续期的状态。
fn read_buff(vfs: &ModVfs, registry: &ModRegistry, uri: &str) -> Result<(Value, String)> {
    let doc = registry.load_merged_json(vfs, uri)?;
    if doc["type"] != "buff" || doc["repeat_add_action"] != "renew_duration" {
        return Err(AssetError::Definition(lang::trf("assets.vanilla.renewable_urban_gain", &[format_args!("{uri}")])));
    }
    let icon = doc["icon"].as_str().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_gain_icon", &[format_args!("{uri}")])))?;
    let path = registry.resolve_uri(icon, "")?;
    if !vfs.contains_file(&path) { return Err(AssetError::NotFound(path)); }
    Ok((doc, path))
}

//神龛只叠加定义中列出的基础属性，不能将小数直接截成整数。
fn shrine(vfs: &ModVfs, registry: &ModRegistry, uri: &str) -> Result<Shrine> {
    let (doc, icon) = read_buff(vfs, registry, uri)?;
    let stat = |name| -> Result<u8> {
        let Some(v) = parse_modifier(&doc["modifiers"], uri, name, "add")? else { return Ok(0) };
        if v.fract() != 0.0 || !(0.0..=255.0).contains(&v) {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.s_must_non_negative_exceed", &[format_args!("{uri}"), format_args!("{name}")])));
        }
        Ok(v as u8)
    };
    Ok(Shrine { attributes: [stat("mind")?, stat("body")?, stat("spirit")?], icon })
}

//周期和持续时间均用游戏分钟表示。
fn minutes(data: &Value, uri: &str) -> Result<f32> {
    data.as_str().and_then(parse_duration_minutes).filter(|m| m.is_finite() && *m > 0.0)
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.time_city_s_gain_valid", &[format_args!("{uri}"), format_args!("{data}")])))
}

impl TownBonuses {
    //加载时按枚举顺序编译查询表，零权重允许内容包停用某一天。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Self> {
        use CheerDay::*;
        let config: Bindings = registry.definition(vfs, "sh_core:town_bonuses")?;
        if !(0.0..=1.0).contains(&config.mining_double_chance) {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.probability_double_mining_flag_power").into()));
        }
        let [min, max] = config.poultry_minutes;
        if min == 0 || min > max || config.fast_minutes == 0 || config.vigil_minutes == 0
            || config.poultry_height == 0 || config.poultry_depart_hours == 0
            || !config.poultry_gravity.is_finite() || config.poultry_gravity <= 0.0
            || !config.growth_multiplier.is_finite() || config.growth_multiplier <= 0.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.festivities_festivated_fire_effective_terms").into()));
        }
        let deity = shrine(vfs, registry, &config.deity)?;
        let wolf = registry.summaries().iter().any(|m| m.namespace == "northern_alliance")
            .then(|| shrine(vfs, registry, &config.wolf)).transpose()?;
        let mut days = Vec::new();
        let mut definitions = Vec::new();
        let mut total_weight = 0.0;
        for kind in [Peasant, Racing, Health, Hero, Wisdom, Muse, Jungle, Fast, Vigil, Poultry] {
            let choice = config.days.get(&kind).ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_morning_blessings", &[format_args!("{kind:?}")])))?;
            let (doc, icon) = read_buff(vfs, registry, &choice.buff)?;
            if !choice.weight.is_finite() || choice.weight < 0.0 {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.invalid_extraction_weight", &[format_args!("{}", choice.buff)])));
            }
            total_weight += choice.weight;
            days.push(DayRule { kind, icon, weight: choice.weight, minutes: minutes(&doc["duration"], &choice.buff)? });
            definitions.push((&choice.buff, doc));
        }
        if !total_weight.is_finite() || total_weight <= 0.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.total_weight_morning_blessing_must").into()));
        }
        let modifier = |day: CheerDay, stat: &str, op: &str| -> Result<f32> {
            let (uri, doc) = &definitions[day as usize];
            parse_modifier(&doc["modifiers"], uri, stat, op)?
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing", &[format_args!("{uri}"), format_args!("{stat}"), format_args!("{op}")])))
        };
        let wisdom_multiplier = 1.0 + modifier(Wisdom, "xp_multiplier", "add")?;
        if wisdom_multiplier <= 0.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.experience_wisdom_day_must_greater").into()));
        }
        let (uri, health) = &definitions[Health as usize];
        let info = &health["script_info"];
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.invalid_periodic_recovery_parameter", &[format_args!("{uri}")]));
        let recovery = Recovery {
            amount: info["health_change"].as_f64().map(|v| v as f32).filter(|v| v.is_finite() && *v > 0.0).ok_or_else(invalid)?,
            minutes: minutes(&info["pulse"], uri)?,
            immediate: info["pulse_immediately"].as_bool().ok_or_else(invalid)?,
            on_expiry: info["pulse_on_destroy"].as_bool().ok_or_else(invalid)?,
        };
        Ok(Self {
            deity, wolf, days, total_weight, recovery,
            peasant_speed: modifier(Peasant, "speed", "multiply")?,
            racing_speed: modifier(Racing, "speed", "multiply")?,
            hero_speed: modifier(Hero, "speed", "multiply")?,
            hero_courage: modifier(Hero, "courage", "multiply")?,
            hero_muscle: modifier(Hero, "muscle", "multiply")?,
            wisdom_multiplier, muse_inspiration: modifier(Muse, "inspiration", "add")?,
            mining_double_chance: config.mining_double_chance,
            growth_multiplier: config.growth_multiplier, fast_minutes: config.fast_minutes,
            vigil_minutes: config.vigil_minutes, poultry_minutes: config.poultry_minutes,
            poultry_height: config.poultry_height, poultry_gravity: config.poultry_gravity,
            poultry_depart_hours: config.poultry_depart_hours,
        })
    }

    //输入为世界随机数生成器提供的单位区间采样。
    pub fn choose(&self, roll: f32) -> CheerDay {
        let mut mark = self.total_weight * roll;
        for day in &self.days {
            if mark < day.weight { return day.kind; }
            mark -= day.weight;
        }
        self.days.iter().rev().find(|day| day.weight > 0.0).expect_text("assets.vanilla.verifyed_total_blessing_weight").kind
    }

    //索引顺序与清晨抽取顺序相同。
    pub fn day(&self, kind: CheerDay) -> &DayRule {
        &self.days[kind as usize]
    }
}

impl ResourceCatalog {
    //模拟和界面始终使用当前挂载包的城镇增益。
    pub fn town_bonuses(&self) -> &TownBonuses {
        &self.vanilla.as_ref().expect_text("assets.vanilla.urban_gains_loaded").town_bonuses
    }
}
