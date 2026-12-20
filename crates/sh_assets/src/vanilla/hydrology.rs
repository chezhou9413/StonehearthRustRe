use crate::i18n::{self as lang, ExpectText as _};
use crate::defs::ResourceCatalog;
use crate::error::{AssetError, Result};
use serde_json::Value;

//模拟和联机用整数量表示水量。水文服务每十个游戏秒结算一次。
pub const MAX_WATER_MASS: u8 = 16;
pub const TICK_SECONDS: u64 = 10;

//水量和时间在加载时换算，流动时直接使用格内水量和水文步数。
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct HydrologyRules {
    pub wetting: u8,
    pub waterfall: u8,
    pub evaporation_period: u64,
    pub evaporation_delay: u64,
    pressure_rate: f32,
    min_rate: f32,
    stop_rate: f32,
}

impl HydrologyRules {
    //水体使用本体和模组共同合并的常量。
    pub(super) fn read(data: &Value) -> Result<Self> {
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.hydrology_invalid_value", &[format_args!("{key}")]));
        let value = |key: &str| data[key].as_f64().filter(|v| *v >= 0.0 && *v <= f64::from(f32::MAX))
            .map(|v| v as f32).ok_or_else(|| invalid(key));
        let volume = |key: &str| {
            let units = (value(key)? * f32::from(MAX_WATER_MASS)).round();
            if !(1.0..=f32::from(MAX_WATER_MASS)).contains(&units) { return Err(invalid(key)); }
            Ok(units as u8)
        };
        let ticks = |key: &str| data[key].as_u64().map(|n| n.div_ceil(TICK_SECONDS)).ok_or_else(|| invalid(key));
        let period = ticks("EVAPORATION_PERIOD")?;
        if period == 0 { return Err(invalid("EVAPORATION_PERIOD")); }
        Ok(Self {
            wetting: volume("WETTING_VOLUME")?,
            waterfall: volume("WETTING_WATERFALL_VOLUME")?,
            evaporation_period: period,
            evaporation_delay: ticks("EVAPORATION_DELAY")?,
            pressure_rate: value("PRESSURE_TO_FLOW_RATE")?,
            min_rate: value("MIN_FLOW_RATE")? * f32::from(MAX_WATER_MASS),
            stop_rate: value("STOP_FLOW_THRESHOLD")? * f32::from(MAX_WATER_MASS),
        })
    }

    //流速按水头差计算，单步以两端齐平为限，防止整数水位来回振荡。
    pub fn pressure_flow(self, difference: i32) -> u8 {
        let flow = difference as f32 * self.pressure_rate;
        if flow < self.stop_rate { return 0; }
        (flow.max(self.min_rate).round() as u8).min((difference / 2).clamp(0, i32::from(MAX_WATER_MASS)) as u8)
    }
}

impl ResourceCatalog {
    //客户端和权威模拟共用同一套水文参数。
    pub fn hydrology(&self) -> HydrologyRules {
        self.vanilla.as_ref().expect_text("assets.vanilla.hydrological_rules_have_yet_compiled").constants.hydrology
    }
}
