use crate::i18n as lang;
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use crate::{error::{AssetError, Result}, palette::Season, vanilla::constants::wait_hours};

//每季使用预先换算的模拟秒数。没有结果周期表示暂停再生，落果另由季节决定。
#[derive(Clone, Copy, Debug, Serialize)]
pub struct CropRenewal {
    pub duration: [Option<f32>; 4],
    pub spread: f32,
    pub shed: [bool; 4],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    renewal_time: String,
    #[serde(default)]
    seasons: BTreeMap<String, Period>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Period {
    #[serde(default)]
    disable_renewal: bool,
    #[serde(default)]
    destroy_resource: bool,
    renewal_time_multiplier: Option<f32>,
}

impl CropRenewal {
    //季节倍率同时缩放基础时长和随机增量。
    pub(super) fn load(key: &str, row: &Value, seconds: f32) -> Result<Self> {
        let fail = |why: &str| AssetError::Definition(lang::trf("assets.defs.crops_s_sh_core_renewal", &[format_args!("{key}"), format_args!("{why}")]));
        let rule: Rule = serde_json::from_value(row.clone()).map_err(|e| fail(&e.to_string()))?;
        let [base, extra] = wait_hours(&rule.renewal_time).ok_or_else(|| fail(lang::tr("assets.defs.check_renewal_time")))?;
        let interval = base * seconds;
        let spread = extra / base;
        if interval <= 0.0 || spread < 0.0 || !(interval * (1.0 + spread)).is_finite() {
            return Err(fail(lang::tr("assets.defs.outcome_cycle_out_scope")));
        }
        let mut out = Self { duration: [Some(interval); 4], spread, shed: [false; 4] };
        for (name, p) in rule.seasons {
            let season = Season::ALL.iter().position(|s| s.key() == name)
                .ok_or_else(|| fail(&lang::trf("assets.defs.season_found", &[format_args!("{name}")])))?;
            let duration = interval * p.renewal_time_multiplier.unwrap_or(1.0);
            if !(duration * (1.0 + spread)).is_finite() || duration <= 0.0 {
                return Err(fail(&lang::trf("assets.defs.result_cycle_must_positive", &[format_args!("{name}")])));
            }
            out.duration[season] = (!p.disable_renewal).then_some(duration);
            out.shed[season] = p.destroy_resource;
        }
        if out.duration.iter().all(Option::is_none) { return Err(fail(lang::tr("assets.defs.need_least_one_outcome_season"))); }
        Ok(out)
    }
}
