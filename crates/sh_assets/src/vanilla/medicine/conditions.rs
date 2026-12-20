use crate::i18n as lang;
use serde::Serialize;
use serde_json::Value;
use super::{DIAGNOSES, Sources};
use crate::error::{AssetError, Result};
use crate::vanilla::constants::{parse_duration_hours, wait_hours};

//中毒按生命比例扣减，外伤按周期尝试感染。两类都以游戏小时计时。
#[derive(Clone, Copy, Debug, Serialize)]
pub enum Pulse {
    Damage { fraction: f32, amount: f32, floor: f32, collapses: u8, final_pulse: bool },
    Infection { target: usize, chance: f32 },
    Hunger(f32),
    Sleep(f32),
}

//单个病症对属性的加减、倍率和上限。
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Modifier {
    pub add: f32,
    pub multiply: f32,
    pub min: Option<f32>,
    pub max: Option<f32>,
}

impl Modifier {
    //叠层分别累加固定值与倍率。
    pub fn apply(self, base: f32, stacks: u8) -> f32 {
        let value = (base + self.add * f32::from(stacks)) * self.multiply.powi(i32::from(stacks));
        let value = self.min.map_or(value, |limit| value.max(limit));
        self.max.map_or(value, |limit| value.min(limit))
    }
}

//临时外观只覆盖材质，不改动角色原有发型和肤色。
#[derive(Clone, Debug, serde::Deserialize, Serialize)]
pub struct Appearance {
    pub human: [String; 3],
    pub rabbit: String,
    pub orc: String,
}

//受惊时按权重在蜷缩和无目的走动间选择，蜷缩时间按动作循环次数结算。
#[derive(Clone, Copy, Debug, serde::Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompelledPanic {
    pub cower: u8,
    pub wander: u8,
    pub loops: u8,
    pub radius: [u8; 2],
}

//战斗、恶劣天气和药物副作用授予的伤病。
#[derive(Clone, Debug, Serialize)]
pub struct Ailment {
    pub uri: String,
    pub label: String,
    pub icon: String,
    pub category: usize,
    pub rank: u8,
    pub unique: bool,
    pub extend: bool,
    pub stacks: u8,
    pub duration: Option<[f32; 2]>,
    pub evolve: Option<(usize, f32)>,
    pub lose_stacks: u8,
    pub on_expire: Option<usize>,
    pub only_cleanse: bool,
    pub cannot_panic: bool,
    pub compelled_panic: Option<CompelledPanic>,
    pub thought: Option<String>,
    pub erase_thought: bool,
    pub cured_thought: Option<String>,
    pub gained_stat: Option<String>,
    pub bulletin: Option<String>,
    pub supply: Option<String>,
    pub appearance: Option<Appearance>,
    pub visual: Option<String>,
    pub repeat_effect: bool,
    pub pulse: Option<(Pulse, f32, bool)>,
    pub hp_loss: f32,
    pub guts_loss: f32,
    pub healing: f32,
    pub damage: f32,
    pub willpower: Modifier,
    pub muscle: Modifier,
    pub speed: Modifier,
    pub courage: Modifier,
    pub compassion: Modifier,
    pub diligence: Modifier,
    pub stamina: Modifier,
    pub body: Modifier,
    pub mind: Modifier,
    pub spirit: Modifier,
    pub curiosity: Modifier,
    pub menace: Modifier,
}

impl Ailment {
    //宿主只在装载时解析状态引用和动作参数，运行时按下标处理。
    pub(super) fn read(uri: &str, label: &str, data: &Value, config: &Sources) -> Result<Self> {
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.pathological_valid_classification_grade_time", &[format_args!("{uri}")]));
        let category = DIAGNOSES.iter().position(|&key| data["category"] == key).ok_or_else(invalid)?;
        let rank = data["rank"].as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| *n > 0).ok_or_else(invalid)?;
        let duration = data.get("duration").map(|v| v.as_str().and_then(wait_hours).ok_or_else(invalid)).transpose()?;
        let lookup = |key: &str| config.conditions.keys().position(|s| s == key).ok_or_else(invalid);
        let probability = |p: &Value| p.as_f64().filter(|v| (0.0..=1.0).contains(v)).map(|n| n as f32).ok_or_else(invalid);
        let evolve = if let Some(next) = data["buff_evolve"].as_str() {
            Some((lookup(next)?, probability(&data["evolve_chance"])?))
        } else { None };
        let compelled_panic = data.get("compelled_panic").map(|v| serde_json::from_value::<CompelledPanic>(v.clone()))
            .transpose().map_err(|_| invalid())?;
        if let Some(p) = compelled_panic && (p.cower == 0 && p.wander == 0 || p.loops == 0
            || p.radius[0] == 0 || p.radius[0] > p.radius[1] || duration.is_none()) {
            return Err(invalid());
        }
        let on_expire = data["cooldown_buff"].as_str().map(lookup).transpose()?;
        let lose_stacks = u8::try_from(data["remove_stacks_on_expire"].as_u64().unwrap_or(0)).map_err(|_| invalid())?;
        if (lose_stacks > 0 || on_expire.is_some()) && duration.is_none() { return Err(invalid()); }
        let thought = |field: &str| data[field].as_str().and_then(|uri| uri.split_once(":thoughts:"))
            .map(|(_, id)| format!("stonehearth:thoughts:{id}"));
        let info = &data["script_info"];
        let period = |key: &str| info[key].as_str().and_then(parse_duration_hours)
            .filter(|v| v.is_finite() && *v > 0.0).ok_or_else(invalid);
        let pulse = if let Some(table) = info["periodic_chance_buff"].as_object() {
            let (next, p) = table.iter().next().filter(|_| table.len() == 1).ok_or_else(invalid)?;
            Some((Pulse::Infection { target: lookup(next)?, chance: probability(p)? }, period("tick")?, false))
        } else if let Some(change) = info["health_change"].as_f64() {
            if change >= 0.0 { return Err(invalid()); }
            let (fraction, amount) = if info["is_percentage"] == true { (-change as f32, 0.0) } else { (0.0, -change as f32) };
            let floor = info["min_health"].as_f64().unwrap_or(0.0) as f32;
            let collapses = info["max_incapacitations"].as_u64().unwrap_or(0) as u8;
            Some((Pulse::Damage { fraction, amount, floor, collapses, final_pulse: info["pulse_on_destroy"] == true },
                period("pulse")?, info["pulse_immediately"] == true))
        } else if let Some(change) = info["value_change"].as_f64() {
            let kind = match info["attribute"].as_str() {
                Some("calories") => Pulse::Hunger(change as f32),
                Some("sleepiness") => Pulse::Sleep(change as f32),
                _ => return Err(invalid()),
            };
            Some((kind, period("pulse")?, info["pulse_immediately"] == true))
        } else { None };
        let modifier = |attribute: &str| {
            let row = &data["modifiers"][attribute];
            Modifier {
                add: row["add"].as_f64().unwrap_or(0.0) as f32,
                multiply: row["multiply"].as_f64().unwrap_or(1.0) as f32,
                min: row["min"].as_f64().map(|n| n as f32),
                max: row["max"].as_f64().map(|n| n as f32),
            }
        };
        Ok(Self {
            uri: uri.into(), label: label.into(), category, rank, duration, pulse, evolve,
            lose_stacks, on_expire,
            only_cleanse: data["only_cleanse"] == true,
            cannot_panic: data["properties"].as_array().is_some_and(|rows| rows.iter().any(|k| k == "cannot_panic")),
            compelled_panic,
            thought: thought("thought"), erase_thought: data["thought_remove_on_destroy"] == true,
            cured_thought: thought("thought_added_on_destroy"),
            gained_stat: data["gained_statistics_key"].as_str().map(|k| format!("buffs_gained/{k}")),
            bulletin: data["bulletin"]["title"].as_str().map(str::to_owned),
            supply: data["queue_crafting_order"].as_str().map(str::to_owned),
            appearance: data.get("appearance").map(|v| serde_json::from_value(v.clone())).transpose().map_err(|_| invalid())?,
            visual: data["effect"].as_str().map(str::to_owned),
            repeat_effect: data["repeat_effect_on_stacking"] == true,
            icon: data["icon"].as_str().ok_or_else(invalid)?.trim_start_matches('/').to_owned(),
            unique: data["unique_in_category"] == true,
            extend: data["repeat_add_action"] == "extend_duration",
            stacks: u8::try_from(data["max_stacks"].as_u64().unwrap_or(1)).ok().filter(|n| *n > 0).ok_or_else(invalid)?,
            hp_loss: -modifier("effective_max_health_percent").add / 100.0,
            guts_loss: modifier("additive_guts_subtraction_modifier").add,
            healing: modifier("multiplicative_heal_received_modifier").multiply,
            damage: modifier("multiplicative_dmg_modifier").multiply,
            willpower: modifier("willpower"), muscle: modifier("muscle"),
            speed: modifier("speed"), courage: modifier("courage"), compassion: modifier("compassion"),
            diligence: modifier("diligence"), stamina: modifier("stamina"), body: modifier("body"),
            mind: modifier("mind"), spirit: modifier("spirit"), curiosity: modifier("curiosity"), menace: modifier("menace"),
        })
    }
}
