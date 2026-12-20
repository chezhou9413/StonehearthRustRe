use crate::i18n::{self as lang, ExpectText as _};
use crate::defs::ResourceCatalog;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;
use serde_json::Value;
use super::constants::parse_duration_hours;

//居民和小动物分别从各自的实体定义读取初始范围与社交上限。
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct SocialRange {
    minimum: u16,
    pub maximum: u16,
}

impl SocialRange {
    //初始值的上界链接到实体属性，读包时一次展开。
    pub(super) fn read(doc: &Value, name: &str) -> Result<Self> {
        let components = &doc["components"];
        let initial = &components["stonehearth:expendable_resources"]["resources"]["social_satisfaction"]["initial_value"];
        let error = || AssetError::Definition(lang::trf("assets.vanilla.initial_social_sphere_invalid", &[format_args!("{name}")]));
        let maximum = components["stonehearth:attributes"]["max_social_satisfaction"]["value"]
            .as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(error)?;
        let minimum = initial["min"].as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(error)?;
        if initial["type"] != "random_between" || initial["max"] != "max_value" || minimum > maximum || maximum == 0 {
            return Err(error());
        }
        Ok(Self { minimum, maximum })
    }

    //同一实体编号的初始值稳定，载入已有居民时保留存档中的余量。
    pub fn initial(self, id: u32) -> f32 {
        let roll = id.wrapping_mul(2654435761) >> 16;
        f32::from(self.minimum) + (roll % (u32::from(self.maximum - self.minimum) + 1)) as f32
    }
}

//社交衰减、谈话距离与态度变化由客户端和服务端共用。
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct SocialRules {
    pub human: SocialRange,
    pub animal: SocialRange,
    pub loss: [f32; 2],
    pub outgoing_loss: f32,
    pub animal_loss: f32,
    pub loss_seconds: [u16; 2],
    pub retry_hours: f32,
    pub refill: u16,
    pub talk: f32,
    pub pet_talk: f32,
    pub animal_talk: f32,
    pub follow: f32,
    pub friend_distance: f32,
    pub move_together: f32,
    pub initiator_chance: f32,
    pub human_radius: f32,
    distance_multiplier: f32,
    pub owner_weight: u32,
    pub citizen_weight: u32,
    pub conclusion_ms: [u32; 2],
    pub memory_hours: f32,
    pub stay_chance: f32,
}

//时长在载入时统一转换成游戏小时。
fn hours(data: &Value, key: &str) -> Result<f32> {
    data[key].as_str().and_then(parse_duration_hours).filter(|n| n.is_finite() && *n > 0.0)
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_long_social_life_invalid", &[format_args!("{key}")])))
}

//仅编译基础消耗加精神系数，居民属性变化后直接按两项求值。
fn social_loss(data: &Value) -> Result<[f32; 2]> {
    let invalid = || AssetError::Definition(lang::tr("assets.vanilla.social_los_amount_requires_basic").into());
    let equation = data["equation"].as_str().ok_or_else(invalid)?;
    let (base, term) = equation.split_once('+').ok_or_else(invalid)?;
    let (coefficient, variable) = term.split_once('*').ok_or_else(invalid)?;
    if data["type"] != "derived" || variable.trim() != "spirit" { return Err(invalid()); }
    let parse = |s: &str| s.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v >= 0.0).ok_or_else(invalid);
    Ok([parse(base)?, parse(coefficient)?])
}

//计时器的附加时长在一秒到上限之间取整数，固定间隔不带后半段。
fn loss_interval(text: &str) -> Result<[u16; 2]> {
    let (base, extra) = match text.split_once('+') {
        Some((a, b)) if !b.contains('+') => (parse_duration_hours(a.trim()), parse_duration_hours(b.trim())),
        Some(_) => (None, None),
        None => (parse_duration_hours(text.trim()), Some(0.0)),
    };
    let invalid = || AssetError::Definition(lang::trf("assets.vanilla.social_loss_interval_invalid_received", &[format_args!("{text}")]));
    let seconds = |hours: Option<f32>| hours.map(|h| (h * 3600.0).round())
        .filter(|s| (0.0..=f32::from(u16::MAX)).contains(s)).map(|s| s as u16).ok_or_else(invalid);
    let base = seconds(base)?;
    let extra = seconds(extra)?;
    if base == 0 { return Err(invalid()); }
    let max = base.checked_add(extra).ok_or_else(invalid)?;
    Ok([base + u16::from(extra > 0), max])
}

impl SocialRules {
    //解析基础实体、特质覆盖和社交常量，派工时只查数值。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, constants: &Value, human: &Value) -> Result<Self> {
        let critter = registry.load_merged_json(vfs, "stonehearth/mixins/critter/critter.json")?;
        let outgoing = registry.load_merged_json(vfs, "stonehearth:traits:gregarious")?;
        let social = &constants["social"];
        let chat = &constants["conversation"];
        let sentiment = &constants["sentiment"];
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.social_parameters_invalid", &[format_args!("{key}")]));
        let number = |data: &Value, key: &str| data[key].as_f64().map(|n| n as f32)
            .filter(|n| n.is_finite() && *n >= 0.0).ok_or_else(|| invalid(key));
        let integer = |key: &str| chat[key].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| invalid(key));
        let radius = number(&human["entity_data"], "stonehearth:entity_radius")?;
        let settings = Self {
            human: SocialRange::read(human, lang::tr("assets.vanilla.citizens"))?,
            animal: SocialRange::read(&critter, lang::tr("assets.vanilla.animals"))?,
            loss: social_loss(&human["components"]["stonehearth:attributes"]["social_loss_amount"])?,
            outgoing_loss: number(&outgoing["attribute_modifiers"]["social_loss_override"], "min")?,
            animal_loss: number(social, "DEFAULT_SOCIAL_LOSS")?,
            loss_seconds: loss_interval(social["SOCIAL_LOSS_INTERVAL"].as_str().ok_or_else(|| invalid("SOCIAL_LOSS_INTERVAL"))?)?,
            retry_hours: hours(chat, "MAX_LONELINESS_TALK_RETRY_INTERVAL")?,
            refill: social["MIN_SOCIAL_REFILL"].as_u64().and_then(|n| u16::try_from(n).ok())
                .ok_or_else(|| invalid("MIN_SOCIAL_REFILL"))?,
            talk: number(social, "TALK_THRESHOLD")?,
            pet_talk: number(social, "PET_TALK_THRESHOLD")?,
            animal_talk: number(social, "ANIMAL_TALK_THRESHOLD")?,
            follow: number(social, "PET_FOLLOW_THRESHOLD")?,
            friend_distance: number(chat, "MAX_FRIEND_DISTANCE")?,
            move_together: number(chat, "ALWAYS_MOVE_THRESHOLD")?,
            initiator_chance: number(chat, "INITIATOR_MOVE_CHANCE")?,
            human_radius: radius,
            distance_multiplier: number(chat, "DISTANCE_MULTIPLIER")?,
            owner_weight: integer("TALK_TO_PET_OWNER_CHANCE")?,
            citizen_weight: integer("TALK_TO_CITIZEN_WEIGHT")?,
            conclusion_ms: [integer("MIN_CONCLUSION_OFFSET_MS")?, integer("MAX_CONCLUSION_OFFSET_MS")?],
            memory_hours: hours(sentiment, "ACTIVE_LIFETIME")?,
            stay_chance: number(sentiment, "STAY_SAME_CHANCE")?,
        };
        if settings.refill > settings.human.maximum.min(settings.animal.maximum) { return Err(invalid("MIN_SOCIAL_REFILL")); }
        if settings.talk <= 0.0 || settings.talk > f32::from(settings.human.maximum) { return Err(invalid("TALK_THRESHOLD")); }
        if settings.animal_talk <= 0.0 { return Err(invalid("ANIMAL_TALK_THRESHOLD")); }
        if settings.initiator_chance > 1.0 { return Err(invalid("INITIATOR_MOVE_CHANCE")); }
        if settings.stay_chance > 1.0 { return Err(invalid("STAY_SAME_CHANCE")); }
        if settings.conclusion_ms[0] > settings.conclusion_ms[1] { return Err(invalid("MIN_CONCLUSION_OFFSET_MS")); }
        if settings.citizen_weight == 0 || settings.owner_weight == 0 { return Err(invalid(lang::tr("assets.vanilla.talker_weights"))); }
        if radius <= 0.0 || settings.distance_multiplier <= 0.0 || !settings.standing_distance(radius).is_finite() {
            return Err(invalid("DISTANCE_MULTIPLIER"));
        }
        Ok(settings)
    }

    //交谈至少有一方是居民，另一方按实际物种半径留出空间。
    pub fn standing_distance(&self, other_radius: f32) -> f32 {
        (self.human_radius + other_radius) * self.distance_multiplier
    }
}

//未声明半径的实体不增加交谈间距。
pub(super) fn entity_radius(doc: &Value) -> f32 {
    doc.pointer("/entity_data/stonehearth:entity_radius").and_then(Value::as_f64).unwrap_or(0.0) as f32
}

impl ResourceCatalog {
    //居民、宠物与人物面板共用同一套社交规则。
    pub fn social_rules(&self) -> &SocialRules {
        &self.vanilla.as_ref().expect_text("assets.vanilla.social_rules_have_compiled_yet").constants.social
    }
}
