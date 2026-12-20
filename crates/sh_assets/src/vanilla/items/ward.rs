use crate::i18n as lang;
use crate::error::{AssetError, Result};
use crate::vanilla::constants::parse_duration_hours;
use crate::vanilla::fixtures::FixtureDurability;
use serde_json::Value;

//守卫装置只伤害泰坦阵营，周期、范围和两类特效由各物品单独配置。
#[derive(Debug, Clone, serde::Serialize)]
pub struct TitanWardSpec {
    pub durability: FixtureDurability,
    pub radius: f32,
    pub damage: f32,
    pub interval_hours: f32,
    pub jitter_hours: f32,
    pub area_effect: Option<String>,
    pub target_effect: Option<String>,
}

impl TitanWardSpec {
    //只接收有攻城目标标记的泰坦伤害光环，其他阵营的光环不参与本事件。
    pub(super) fn read(doc: &Value, alias: &str) -> Result<Option<Self>> {
        let aura = &doc["components"]["stonehearth:damage_aura"];
        let target = &doc["entity_data"]["stonehearth:killable"];
        if aura["target_faction"] != "titans" || target["target_type"] != "siege" { return Ok(None); }
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.definition_guard_devices_missing_unidentifiable", &[format_args!("{alias}"), format_args!("{key}")]));
        let positive = |key: &str| aura[key].as_f64().map(|v| v as f32)
            .filter(|v| v.is_finite() && *v > 0.0).ok_or_else(|| invalid(key));
        let effect = |key: &str| aura.get(key).map(|value| {
            value.as_str().filter(|s| !s.is_empty()).map(str::to_owned).ok_or_else(|| invalid(key))
        }).transpose();
        let raw = aura["interval"].as_str().ok_or_else(|| invalid("interval"))?;
        let mut parts = raw.split('+');
        let interval_hours = parts.next().and_then(parse_duration_hours)
            .filter(|n| n.is_finite() && *n > 0.0).ok_or_else(|| invalid("interval"))?;
        let jitter_hours = match parts.next() {
            Some(t) => parse_duration_hours(t).filter(|n| n.is_finite() && *n >= 0.0)
                .ok_or_else(|| invalid("interval"))?,
            None => 0.0,
        };
        if parts.next().is_some() { return Err(invalid("interval")); }
        Ok(Some(Self {
            durability: FixtureDurability::read(doc).ok_or_else(|| invalid(lang::tr("assets.vanilla.time_durability_maintenance")))?,
            radius: positive("radius")?,
            damage: positive("damage")?,
            interval_hours, jitter_hours,
            area_effect: effect("aoe_effect")?,
            target_effect: effect("target_effect")?,
        }))
    }
}
