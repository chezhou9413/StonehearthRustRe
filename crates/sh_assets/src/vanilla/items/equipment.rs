use crate::i18n as lang;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vanilla::{constants::parse_duration_minutes, jobs::parse_modifier};
use crate::vfs::ModVfs;
use serde_json::Value;

//物品说明和实际命中共用强度与持续时间。流血强度指整个周期扣除的生命上限比例。
#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HitEffect { Hamstring, Bleed, Demoralize }

#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize)]
pub struct WeaponHit {
    pub effect: HitEffect,
    pub chance: f32,
    pub minutes: f32,
    pub fraction: f32,
}

impl WeaponHit {
    //优先采纳武器显式引用的断筋等级，本体武器从核心定义读取。
    pub(super) fn read(vfs: &ModVfs, registry: &ModRegistry, doc: &Value, path: &str) -> Result<Option<Self>> {
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.weapons_hit_deficit_field_invalid",
            &[format_args!("{path}"), format_args!("{key}")]));
        let hit = if let Some(entry) = doc.pointer("/entity_data/stonehearth:buffs/inflictable_debuffs/hamstrung") {
            let name = entry["uri"].as_str().ok_or_else(|| invalid("hamstrung.uri"))?;
            let buff = registry.load_merged_json(vfs, name)?;
            let speed = parse_modifier(&buff["modifiers"], name, "speed", "multiply")?.ok_or_else(|| invalid("speed"))?;
            Self {
                effect: HitEffect::Hamstring,
                chance: entry["chance"].as_f64().ok_or_else(|| invalid("chance"))? as f32,
                minutes: buff["duration"].as_str().and_then(parse_duration_minutes).ok_or_else(|| invalid("duration"))?,
                fraction: 1.0 - speed,
            }
        } else if let Some(rule) = doc.pointer("/entity_data/sh_core:on_hit") {
            serde_json::from_value(rule.clone()).map_err(|e| invalid(&e.to_string()))?
        } else { return Ok(None) };
        if !(0.0..=1.0).contains(&hit.chance) || !(0.0..=1.0).contains(&hit.fraction)
            || !hit.minutes.is_finite() || hit.minutes <= 0.0 { return Err(invalid("on_hit")); }
        Ok(Some(hit))
    }
}

//主手命中时施加的勇气和受治疗倍率，按实际物品保留各等级的图标和适用对象。
#[derive(Debug, Clone, serde::Serialize)]
pub struct Rebuke {
    pub chance: f32,
    pub rank: u8,
    pub minutes: f32,
    pub courage: f32,
    pub healing: f32,
    pub icon: String,
    pub exclude_siege: bool,
    pub excluded: Vec<String>,
}

impl Rebuke {
    //只解析装备声明的命中效果，武器概率和目标状态分别来自各自定义。
    pub(super) fn read(vfs: &ModVfs, registry: &ModRegistry, doc: &Value, path: &str) -> Result<Option<Self>> {
        let Some(entry) = doc.pointer("/entity_data/stonehearth:buffs/inflictable_debuffs/rebuked") else { return Ok(None) };
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.weapons_hit_deficit_field_invalid", &[format_args!("{path}"), format_args!("{key}")]));
        let name = entry["uri"].as_str().ok_or_else(|| invalid("uri"))?;
        let effect = registry.load_merged_json(vfs, name)?;
        let icon = registry.resolve_uri(effect["icon"].as_str().ok_or_else(|| invalid("icon"))?, "")?;
        if !vfs.contains_file(&icon) { return Err(AssetError::NotFound(icon)); }
        let factor = |key: &str| parse_modifier(&effect["modifiers"], name, key, "multiply")?
            .filter(|n| *n <= 1.0).ok_or_else(|| invalid(key));
        let excluded = effect["cant_affect"].as_array().into_iter().flatten()
            .map(|v| v.as_str().map(str::to_owned).ok_or_else(|| invalid("cant_affect"))).collect::<Result<_>>()?;
        Ok(Some(Self {
            chance: entry["chance"].as_f64().filter(|v| (0.0..=1.0).contains(v)).ok_or_else(|| invalid("chance"))? as f32,
            rank: effect["rank"].as_u64().and_then(|v| u8::try_from(v).ok()).ok_or_else(|| invalid("rank"))?,
            minutes: effect["duration"].as_str().and_then(parse_duration_minutes).filter(|v| *v > 0.0)
                .ok_or_else(|| invalid("duration"))?,
            courage: factor("courage")?, healing: factor("multiplicative_heal_received_modifier")?,
            icon, exclude_siege: effect["cant_affect_siege"] == true, excluded,
        }))
    }
}

//职业配装和仓库装备共用实体声明的外观。没有专属变体时沿用标准模型。
#[derive(Debug, Clone, Default)]
pub struct EquipmentModels {
    pub standard: Box<[String]>,
    pub female: Box<[String]>,
    pub rabbit_male: Box<[String]>,
    pub rabbit_female: Box<[String]>,
    pub orc_male: Box<[String]>,
    pub orc_female: Box<[String]>,
    pub covers_hair: bool,
    pub transparent: bool,
}

impl EquipmentModels {
    //原包有些头饰用字符串标注透明层。头盔遮发，头环和工程师护目镜保留发型。
    pub(in crate::vanilla) fn read(vfs: &ModVfs, registry: &ModRegistry, doc: &Value, path: &str) -> Self {
        let model = |variant| super::variant_models(doc, variant).iter()
            .filter_map(|part| super::model_path(vfs, registry, path, part)).collect();
        let layer = &doc["components"]["model_variants"]["default"];
        Self {
            standard: model("default"), female: model("female"),
            rabbit_male: model("rabbit_male"), rabbit_female: model("rabbit_female"),
            orc_male: model("orc_male"), orc_female: model("orc_female"),
            covers_hair: layer["layer"] == "hat" && (layer["transparent"] == false || layer["transparent"] == "false"),
            transparent: layer["transparent"] == true || layer["transparent"] == "true",
        }
    }
}

//同职业专长共用属性修正的定义。装备发生变动时才重新合计。
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct GearBonuses {
    pub speed: f32,
    pub movement: f32,
    pub handling: f32,
    pub work: f32,
    pub courage_add: f32,
    pub courage: f32,
    pub willpower: f32,
    pub compassion: f32,
    pub cold_resist: u8,
    pub heat_resist: u8,
    pub heatstroke_resist: bool,
}

impl Default for GearBonuses {
    //未穿戴时加值为零，倍率为一。
    fn default() -> Self {
        Self { speed: 0.0, movement: 1.0, handling: 1.0, work: 1.0, courage_add: 0.0, courage: 1.0, willpower: 1.0, compassion: 1.0,
            cold_resist: 0, heat_resist: 0, heatstroke_resist: false }
    }
}

impl GearBonuses {
    //先累计加值，倍率在角色属性结算时统一应用。
    pub fn combine(&mut self, other: Self) {
        self.speed += other.speed;
        self.movement *= other.movement;
        self.handling *= other.handling;
        self.work *= other.work;
        self.courage_add += other.courage_add;
        self.courage *= other.courage;
        self.willpower *= other.willpower;
        self.compassion *= other.compassion;
        self.cold_resist = self.cold_resist.max(other.cold_resist);
        self.heat_resist = self.heat_resist.max(other.heat_resist);
        self.heatstroke_resist |= other.heatstroke_resist;
    }
}

//装备的周期恢复以游戏分钟为单位，首次穿戴是否立即生效由状态定义决定。
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct GearRecovery {
    pub amount: f32,
    pub minutes: f32,
    pub immediate: bool,
    pub percentage: bool,
    pub duration_minutes: Option<f32>,
    pub on_expiry: bool,
}

//只读取装备实际注入的状态，原包的被动属性无需运行脚本。
pub(in crate::vanilla) fn bonuses(vfs: &ModVfs, registry: &ModRegistry, piece: &Value) -> Result<(GearBonuses, Option<GearRecovery>)> {
    let mut result = GearBonuses::default();
    let mut recovery = None;
    for uri in piece["injected_buffs"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let buff = registry.load_merged_json(vfs, uri)?;
        let mods = &buff["modifiers"];
        result.heatstroke_resist |= buff["category"] == "weather_heatstroke_resistance";
        //同类气候抗性只取最高等级，普通冬装没有分级时提供基础防寒。
        let resistance = match buff["category"].as_str() {
            Some("weather_cold_resistance") => Some(&mut result.cold_resist),
            Some("weather_hot_resistance") => Some(&mut result.heat_resist),
            _ if uri == "stonehearth:buffs:weather:cold_resist" => Some(&mut result.cold_resist),
            _ => None,
        };
        if let Some(value) = resistance {
            let rank = buff.get("rank").map_or(Some(1), Value::as_u64).filter(|n| (1..=127).contains(n))
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.climate_resistance_level_must_between", &[format_args!("{uri}")])))?;
            *value = (*value).max(rank as u8);
        }
        result.speed += parse_modifier(mods, uri, "speed", "add")?.unwrap_or_default();
        result.movement *= parse_modifier(mods, uri, "speed", "multiply")?.unwrap_or(1.0);
        result.work *= parse_modifier(mods, uri, "multiplicative_work_rate_modifier", "multiply")?.unwrap_or(1.0);
        result.courage_add += parse_modifier(mods, uri, "courage", "add")?.unwrap_or_default();
        result.courage *= parse_modifier(mods, uri, "courage", "multiply")?.unwrap_or(1.0);
        result.willpower *= parse_modifier(mods, uri, "willpower", "multiply")?.unwrap_or(1.0);
        result.compassion *= parse_modifier(mods, uri, "compassion", "multiply")?.unwrap_or(1.0);
        if buff["script"] == "stonehearth:buff_scripts:periodic_health_modification" {
            let data = &buff["script_info"];
            let minutes = data["pulse"].as_str().and_then(parse_duration_minutes).filter(|t| *t > 0.0)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.status_equipment_invalid_pulse", &[format_args!("{uri}")])))?;
            let amount = data["health_change"].as_f64().filter(|v| v.is_finite() && *v > 0.0)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.status_equipment_lack_effective_life", &[format_args!("{uri}")])))?;
            if recovery.is_some() {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.recovery_same_item_equipment_repeating", &[format_args!("{uri}")])));
            }
            let duration_minutes = buff.get("duration").map(|duration| {
                duration.as_str().and_then(parse_duration_minutes).filter(|t| *t > 0.0)
                    .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.status_equipment_invalid_url", &[format_args!("{uri}")])))
            }).transpose()?;
            recovery = Some(GearRecovery {
                amount: amount as f32, minutes, immediate: data["pulse_immediately"] == true,
                percentage: data["is_percentage"] == true, duration_minutes,
                on_expiry: data["pulse_on_destroy"] == true,
            });
        }
    }
    Ok((result, recovery))
}

//按季节编号编译装备的加减分。未声明的季节保持基础装等。
pub(super) fn seasonal_values(piece: &Value, path: &str) -> Result<[f32; 4]> {
    let mut values = [0.0; 4];
    let Some(table) = piece["conditional_values"].get("season") else { return Ok(values) };
    let invalid = || AssetError::Definition(lang::trf("assets.vanilla.weights_invalid_season", &[format_args!("{path}")]));
    for (name, score) in table.as_object().ok_or_else(invalid)? {
        let season = crate::palette::Season::ALL.into_iter().find(|s| s.key() == name).ok_or_else(invalid)?;
        values[season as usize] = score.as_f64().map(|v| v as f32).filter(|v| v.is_finite()).ok_or_else(invalid)?;
    }
    Ok(values)
}
