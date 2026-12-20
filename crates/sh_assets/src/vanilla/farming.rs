use crate::i18n as lang;
use crate::error::{AssetError, Result};
use serde_json::Value;

//农夫挑选田块的评分参数与非适宜季节的生长倍率。
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct FieldScoring {
    max_relevant_farmers: u32,
    max_relevant_distance: f32,
    competition_weight: f32,
    distance_weight: f32,
    pub off_season_rate: f32,
}

impl FieldScoring {
    //在常量合并后校验派工权重和各项分母。
    pub(super) fn read(farming: &Value) -> Result<Self> {
        let max_relevant_farmers = farming["MAX_RELEVANT_FARMERS"].as_u64()
            .and_then(|v| u32::try_from(v).ok()).filter(|&v| v > 0)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.farming_max_relevant_farmers_must").into()))?;
        let number = |key: &str, positive: bool| {
            farming[key].as_f64().map(|v| v as f32)
                .filter(|&v| v.is_finite() && if positive { v > 0.0 } else { v >= 0.0 })
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.farming_must_limited", &[format_args!("{key}"),
                    format_args!("{}", if positive { lang::tr("assets.vanilla.positive") } else { lang::tr("assets.vanilla.non_negative") })])))
        };
        let max_relevant_distance = number("MAX_RELEVANT_DISTANCE", true)?;
        let competition_weight = number("COMPETITION_WEIGHT", false)?;
        let distance_weight = number("DISTANCE_WEIGHT", false)?;
        let weight_sum = competition_weight + distance_weight;
        if !weight_sum.is_finite() || weight_sum <= 0.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.sum_weights_given_agricultural_fields").into()));
        }
        let off_season_rate = number("NONPREFERRED_SEASON_GROWTH_TIME_MULTIPLIER", true)?.recip();
        if !off_season_rate.is_finite() {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.inverse_long_term_multiple_unsuited").into()));
        }
        Ok(Self { max_relevant_farmers, max_relevant_distance, competition_weight, distance_weight, off_season_rate })
    }

    //田里已有的农夫越多、距离越远，接手这一块田的代价就越高。
    pub fn cost(&self, workers: u32, distance: f32) -> f32 {
        let competition = workers.min(self.max_relevant_farmers) as f32 / self.max_relevant_farmers as f32;
        let dist = (distance / self.max_relevant_distance).min(1.0);
        competition * self.competition_weight + dist * self.distance_weight
    }
}
