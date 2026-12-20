use crate::i18n as lang;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vanilla::{constants::parse_duration_minutes, jobs::parse_modifier};
use crate::vfs::ModVfs;

//浸水状态随离水解除，中暑则独立持续到恢复。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind { Air, Water, Heatstroke, Soaked, Hail, Whiteout }

//寒冷使用负等级，炎热使用正等级，零表示没有温度影响。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Modifiers {
    pub kind: Kind,
    pub rank: i8,
    pub speed: f32,
    pub min_speed: f32,
    pub range: f32,
    pub attack: f32,
    pub diligence: f32,
    pub willpower: f32,
    pub calorie_burn: f32,
    pub max_burn: f32,
    pub drink_loss: f32,
    pub collapse_loss: f32,
}

impl Modifiers {
    //层数发生变化时一次计算合计倍率，平时直接读取。
    pub fn stacked(self, stacks: u16) -> Self {
        if stacks == 1 { return self; }
        let count = i32::from(stacks);
        Self {
            speed: self.speed.powi(count), attack: self.attack.powi(count), diligence: self.diligence.powi(count),
            willpower: self.willpower.powi(count), calorie_burn: self.calorie_burn.powi(count).min(self.max_burn),
            range: self.range * f32::from(stacks),
            drink_loss: self.drink_loss.powi(count), collapse_loss: self.collapse_loss * f32::from(stacks),
            ..self
        }
    }
}

//损伤和生命下限均按最大生命比例结算。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Damage {
    pub amount: f32,
    pub minimum: f32,
    pub minutes: f32,
    pub immediate: bool,
}

//轻度防护只能减轻损伤，足额防护才会免疫整个状态。
#[derive(Clone, Debug, Serialize)]
pub struct Exposure {
    pub modifiers: Modifiers,
    pub duration: f32,
    pub max_stacks: u16,
    pub remove_on_expire: u16,
    damage: Option<Damage>,
    reductions: Vec<(u8, f32, f32)>,
    warm_meal: Option<(f32, f32)>,
    pub evolution: Option<Box<Evolution>>,
    pub wound: Option<ColdWound>,
    pub whiteout: Option<Whiteout>,
}

//白茫风暴叠满后的惊慌与独立的冻伤检查不共用计时。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Whiteout {
    pub chance: f32,
    pub panic_minutes: f32,
    pub minutes: f32,
    pub immunity: u8,
    pub wound: ColdWound,
}

//冻伤与天气分开保存，天气转晴后仍需敷药。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct ColdWound {
    pub chance: f32,
    pub rank: u8,
    pub stacks: u8,
    pub hp_penalty: f32,
}

//连续暴露达到规定层数后，按每次天气检查的概率恶化。
#[derive(Clone, Debug, Serialize)]
pub struct Evolution {
    pub chance: f32,
    pub effect: Exposure,
}

//天气可以分别指定全城、露天和夜间露天居民受到的影响。
#[derive(Clone, Debug, Serialize)]
pub struct Rules {
    phases: Vec<Phase>,
    pub secondary: Vec<Exposure>,
    pub minutes: f32,
    pub town: Option<Exposure>,
    pub outdoors: Option<Exposure>,
    pub outdoors_night: Option<Exposure>,
    pub in_water: Option<Exposure>,
    pub livestock: Option<Livestock>,
    pub livestock_night: Option<Livestock>,
    pub npc: Option<Exposure>,
    pub npc_night: Option<Exposure>,
    pub npc_populations: std::collections::BTreeSet<String>,
}

//同一场天气可以按日夜或具体时刻切换，其他时段仍用主表。
#[derive(Clone, Debug, Serialize)]
struct Phase {
    night: bool,
    hours: Option<[f32; 2]>,
    rules: Option<Box<Rules>>,
}

//牲畜的繁育与产出倍率调整等待时间，伤害可以使用固定点数或生命比例。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Livestock {
    pub rank: i8,
    pub speed: f32,
    pub reproduction: f32,
    pub renewal: f32,
    pub hours: f32,
    pub pulse: f32,
    pub immediate: bool,
    pub damage: f32,
    pub percentage: bool,
    pub minimum: f32,
}

impl Livestock {
    //只有带周期伤害脚本的状态才需要脉冲间隔。
    fn load(vfs: &ModVfs, registry: &ModRegistry, key: &Value) -> Result<Self> {
        let uri = key.as_str().ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.livestock_weather_needs_status_markers").into()))?;
        let doc = registry.load_merged_json(vfs, uri)?;
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.animal_weather_working", &[format_args!("{uri}")]));
        let rank = doc["rank"].as_u64().filter(|v| (1..=127).contains(v)).ok_or_else(invalid)? as i8;
        let rank = match doc["category"].as_str() {
            Some("weather_hot") => rank,
            Some("weather_cold") => -rank,
            Some("weather_soaked") => 0,
            _ => return Err(invalid()),
        };
        let scale = |name| {
            let value = parse_modifier(&doc["modifiers"], uri, name, "multiply")?.unwrap_or(1.0);
            (value > 0.0).then_some(value).ok_or_else(invalid)
        };
        let mut state = Self {
            rank, speed: scale("speed")?, reproduction: scale("reproduction_rate_multiplier")?,
            renewal: scale("renewable_resource_rate_multiplier")?, hours: minutes(&doc, uri, "duration")? / 60.0,
            pulse: 0.0, immediate: false, damage: 0.0, minimum: 0.0, percentage: false,
        };
        if doc["script"] == "stonehearth:buff_scripts:periodic_health_modification" {
            let info = &doc["script_info"];
            state.pulse = minutes(info, uri, "pulse")? / 60.0;
            state.immediate = info["pulse_immediately"] == true;
            state.percentage = info["is_percentage"] == true;
            state.damage = -info["health_change"].as_f64().filter(|v| *v < 0.0).ok_or_else(invalid)? as f32;
            state.minimum = info["min_health"].as_f64().unwrap_or_default() as f32;
            if !(0.0..=1.0).contains(&state.minimum) || !state.damage.is_finite() { return Err(invalid()); }
        }
        Ok(state)
    }
}

//按游戏分钟读取时间，拒绝会造成每步重复触发的零间隔。
fn minutes(value: &Value, uri: &str, key: &str) -> Result<f32> {
    value[key].as_str().and_then(parse_duration_minutes).filter(|v| v.is_finite() && *v > 0.0)
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_real_time", &[format_args!("{uri}"), format_args!("{key}")])))
}

impl Rules {
    //同一时刻以配置中最先匹配的时段为准。
    pub fn at(&self, hour: f32, night: bool) -> Option<&Self> {
        for phase in &self.phases {
            if phase.hours.map_or(phase.night == night, |[start, end]| hour >= start && hour < end) {
                return phase.rules.as_deref();
            }
        }
        Some(self)
    }

    //只解析明确声明的温度状态，其他天气效果仍走各自的结算。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, data: &Value, uri: &str) -> Result<Self> {
        let load = |key: &str| data.get(key).map(|v| {
            let target = v.as_str().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_require_status_tags", &[format_args!("{uri}"), format_args!("{key}")])))?;
            let kind = if key == "in_water" { Kind::Water } else { Kind::Air };
            Exposure::load(vfs, registry, target, kind)
        }).transpose();
        let npc_populations = data.get("npc_populations").map(|groups| {
            serde_json::from_value::<std::collections::BTreeSet<String>>(groups.clone())
                .map_err(|e| AssetError::Definition(lang::trf("assets.vanilla.npc_faction_list_invalid", &[format_args!("{uri}"), format_args!("{e}")])))
        }).transpose()?.unwrap_or_default();
        let has_npc_rules = data.get("npc").is_some() || data.get("npc_night").is_some();
        if has_npc_rules == npc_populations.is_empty() || npc_populations.iter().any(|group| group.trim().is_empty()) {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.npc_open_air_state_applicable", &[format_args!("{uri}")])));
        }
        let mut phases = Vec::new();
        for row in data["phases"].as_array().into_iter().flatten() {
            let hours = row.get("hours").map(|v| serde_json::from_value::<[f32; 2]>(v.clone())
                .ok().filter(|[a, b]| *a >= 0.0 && *b <= 24.0 && a < b)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.weather_period_invalid", &[format_args!("{uri}")])))).transpose()?;
            let night = row["night"].as_bool();
            if hours.is_some() == night.is_some() || row["rules"].get("phases").is_some() {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.need_divide_weather_time_day", &[format_args!("{uri}")])));
            }
            let profile = row.get("rules").map(|v| Self::load(vfs, registry, v, uri).map(Box::new)).transpose()?;
            phases.push(Phase { night: night.unwrap_or(false), hours, rules: profile });
        }
        let mut secondary = Vec::new();
        for (key, kind) in [("hail", Kind::Hail), ("whiteout", Kind::Whiteout), ("soaked", Kind::Soaked)] {
            if let Some(id) = data[key].as_str() { secondary.push(Exposure::load(vfs, registry, id, kind)?); }
        }
        let rules = Self {
            phases, secondary,
            minutes: minutes(data, uri, "interval")?,
            town: load("town")?,
            outdoors: load("outdoors")?,
            outdoors_night: load("outdoors_night")?,
            in_water: load("in_water")?,
            livestock: data.get("livestock").map(|v| Livestock::load(vfs, registry, v)).transpose()?,
            livestock_night: data.get("livestock_night").map(|v| Livestock::load(vfs, registry, v)).transpose()?,
            npc: load("npc")?,
            npc_night: load("npc_night")?,
            npc_populations,
        };
        if rules.npc.iter().chain(&rules.npc_night).any(|e| e.damage.is_some() || e.evolution.is_some() || e.wound.is_some()) {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.npc_open_state_only_supports", &[format_args!("{uri}")])));
        }
        if rules.town.is_none() && rules.outdoors.is_none() && rules.outdoors_night.is_none() && rules.in_water.is_none()
            && rules.livestock.is_none() && rules.livestock_night.is_none() && rules.npc_populations.is_empty()
            && rules.phases.is_empty() && rules.secondary.is_empty() {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.temperature_state_declared", &[format_args!("{uri}")])));
        }
        Ok(rules)
    }
}

impl Exposure {
    //加载时关联装备抗性，模拟时不需要再查状态标识。
    fn load(vfs: &ModVfs, registry: &ModRegistry, uri: &str, kind: Kind) -> Result<Self> {
        let buff = registry.load_merged_json(vfs, uri)?;
        let error = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.temperature_status_field_invalid", &[format_args!("{uri}"), format_args!("{key}")]));
        let rank = if matches!(kind, Kind::Hail | Kind::Whiteout) { 0 } else {
            buff["rank"].as_u64().filter(|n| (1..=127).contains(n)).ok_or_else(|| error("rank"))? as i8
        };
        let (rank, category) = match buff["category"].as_str() {
            None if matches!(kind, Kind::Hail | Kind::Whiteout) => (0, "weather_heatstroke_resistance"),
            Some("weather_soaked") if matches!(kind, Kind::Air | Kind::Soaked) => (0, "weather_soaked_resistance"),
            Some("weather_cold") if kind != Kind::Heatstroke => (-rank, "weather_cold_resistance"),
            Some("weather_hot") if kind != Kind::Heatstroke => (rank, "weather_hot_resistance"),
            Some("weather_heatstroke") if kind == Kind::Heatstroke => (rank, "weather_heatstroke_resistance"),
            _ => return Err(error("category")),
        };
        let kind = if rank == 0 && kind == Kind::Air { Kind::Soaked } else { kind };
        let factor = |key| parse_modifier(&buff["modifiers"], uri, key, "multiply").map(|f| f.unwrap_or(1.0));
        let modifiers = Modifiers {
            kind, rank, speed: factor("speed")?, diligence: factor("diligence")?, willpower: factor("willpower")?,
            min_speed: parse_modifier(&buff["modifiers"], uri, "speed", "min")?.unwrap_or(0.0),
            range: parse_modifier(&buff["modifiers"], uri, "additive_weapon_range_modifier", "add")?.unwrap_or(0.0),
            max_burn: parse_modifier(&buff["modifiers"], uri, "calorie_burn_multiplier", "max")?.unwrap_or(f32::MAX),
            attack: factor("multiplicative_dmg_modifier")?,
            calorie_burn: factor("calorie_burn_multiplier")?, drink_loss: factor("drink_satiety_loss_multiplier")?,
            collapse_loss: parse_modifier(&buff["modifiers"], uri, "additive_guts_subtraction_modifier", "add")?.unwrap_or(0.0),
        };
        let duration = if kind == Kind::Water { 0.0 } else { minutes(&buff, uri, "duration")? };
        let stacks = |key: &str| buff.get(key).map(|n| {
            n.as_u64().and_then(|n| u16::try_from(n).ok()).filter(|n| *n > 0).ok_or_else(|| error(key))
        }).transpose();
        let max_stacks = stacks("max_stacks")?.unwrap_or(1);
        let remove_on_expire = stacks("remove_stacks_on_expire")?.unwrap_or(max_stacks);
        let max = modifiers.stacked(max_stacks);
        if ![max.speed, max.attack, max.diligence, max.willpower, max.calorie_burn, max.drink_loss, max.collapse_loss]
            .iter().all(|n| n.is_finite()) { return Err(error("max_stacks")); }
        let mut result = Self { modifiers, duration, max_stacks, remove_on_expire,
            damage: None, reductions: Vec::new(), warm_meal: None, evolution: None, wound: None, whiteout: None };
        let frostbite = |next: &str, chance: f32| -> Result<ColdWound> {
            let wound = registry.load_merged_json(vfs, next)?;
            if wound["category"] != "wound_cold" { return Err(error("buff_evolve.category")); }
            let level = |key: &str| wound[key].as_u64().and_then(|v| u8::try_from(v).ok())
                .filter(|v| *v > 0).ok_or_else(|| error(key));
            let stacks = level("max_stacks")?;
            let hp = parse_modifier(&wound["modifiers"], next, "effective_max_health_percent", "add")?
                .filter(|v| *v < 0.0 && *v * f32::from(stacks) > -100.0).ok_or_else(|| error("effective_max_health_percent"))?;
            Ok(ColdWound { chance, rank: level("rank")?, stacks, hp_penalty: -hp / 100.0 })
        };
        if kind == Kind::Whiteout && let Some(next) = buff["buff_evolve"].as_str() {
            let panic = registry.load_merged_json(vfs, next)?;
            let info = &buff["script_info"];
            let (wound, chance) = info["periodic_chance_buff"].as_object().filter(|o| o.len() == 1)
                .and_then(|o| o.iter().next()).ok_or_else(|| error("periodic_chance_buff"))?;
            let probability = |n: &Value| n.as_f64().filter(|v| (0.0..=1.0).contains(v))
                .map(|v| v as f32).ok_or_else(|| error("chance"));
            let shield = info["immunity_uri"][0].as_str().ok_or_else(|| error("immunity_uri"))?;
            let immunity = registry.load_merged_json(vfs, shield)?["rank"].as_u64()
                .and_then(|v| u8::try_from(v).ok()).filter(|v| *v > 0).ok_or_else(|| error("immunity_uri.rank"))?;
            result.whiteout = Some(Whiteout { immunity, wound: frostbite(wound, probability(chance)?)?,
                chance: probability(&buff["evolve_chance"])?, panic_minutes: minutes(&panic, next, "duration")?,
                minutes: minutes(info, uri, "tick")? });
        }
        if kind == Kind::Air && let Some(next) = buff["buff_evolve"].as_str() {
            let chance = buff["evolve_chance"].as_f64().filter(|v| (0.0..=1.0).contains(v)).ok_or_else(|| error("evolve_chance"))?;
            if rank < 0 {
                result.wound = Some(frostbite(next, chance as f32)?);
            } else {
                let effect = Self::load(vfs, registry, next, Kind::Heatstroke)?;
                if effect.modifiers.rank <= rank { return Err(error("buff_evolve.rank")); }
                result.evolution = Some(Box::new(Evolution { chance: chance as f32, effect }));
            }
        }
        if buff["script"] == "stonehearth:buff_scripts:periodic_health_modification" {
            let data = &buff["script_info"];
            if data["is_percentage"] != true || (data["cannot_kill"] != true && kind != Kind::Heatstroke) {
                return Err(error("script_info"));
            }
            let amount = data["health_change"].as_f64().filter(|n| (-1.0..0.0).contains(n)).ok_or_else(|| error("health_change"))?;
            let minimum = if kind == Kind::Heatstroke && data["cannot_kill"] == false { 0.0 } else {
                data["min_health"].as_f64().filter(|n| (0.0..=1.0).contains(n)).ok_or_else(|| error("min_health"))?
            };
            result.damage = Some(Damage {
                amount: -amount as f32, minimum: minimum as f32,
                minutes: minutes(data, uri, "pulse")?, immediate: data["pulse_immediately"] == true,
            });
            for (key, changes) in data["buff_modifiers"].as_object().into_iter().flatten() {
                let protection = registry.load_merged_json(vfs, key)?;
                let amount = parse_modifier(changes, key, "health_change", "multiply")?.unwrap_or(1.0);
                let mut minimum = parse_modifier(changes, key, "min_health", "multiply")?.unwrap_or(1.0);
                if let Some(add) = parse_modifier(changes, key, "min_health", "add")? && result.damage.unwrap().minimum > 0.0 {
                    minimum += add / result.damage.unwrap().minimum;
                }
                if protection["category"] == "warm_meal" {
                    result.warm_meal = Some((amount, minimum));
                    continue;
                }
                if protection["category"] != category { continue; }
                let level = if kind == Kind::Hail { 1 } else {
                    protection["rank"].as_u64().filter(|n| (1..=127).contains(n)).ok_or_else(|| error("buff_modifiers.rank"))?
                };
                result.reductions.push((level as u8, amount, minimum));
            }
        }
        Ok(result)
    }

    //部分防护按匹配的抗性等级改变损伤和生命下限。
    pub fn damage(&self, protection: u8) -> Option<Damage> {
        let mut damage = self.damage?;
        if let Some(&(_, amount, minimum)) = self.reductions.iter().find(|(level, _, _)| *level == protection) {
            damage.amount *= amount;
            damage.minimum *= minimum;
        }
        Some(damage)
    }

    //进食产生的短时保暖与穿衣防护可同时减轻冻伤。
    pub fn adjusted_damage(&self, protection: u8, warm: bool) -> Option<Damage> {
        let mut damage = self.damage(protection)?;
        if warm && let Some((amount, minimum)) = self.warm_meal {
            damage.amount *= amount;
            damage.minimum *= minimum;
        }
        Some(damage)
    }
}
