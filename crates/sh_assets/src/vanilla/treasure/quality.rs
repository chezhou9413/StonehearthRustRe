use crate::i18n as lang;
use serde::Serialize;
use serde_json::Value;

use crate::error::{AssetError, Result};

//固定品质不消耗随机序列。随机品质按高到低累计概率，余量归普通品质。
#[derive(Clone, Copy, Debug, Serialize)]
pub enum LootQuality {
    Fixed(u8),
    Chances([f32; 3]),
}

impl LootQuality {
    //掉落项接受固定等级，或由等级和概率组成的数组。
    pub(super) fn read(value: &Value, source: &str, group: &str, item: &str) -> Result<Self> {
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.quality_requires_scale_quality_probability", &[format_args!("{source}"), format_args!("{group}"), format_args!("{item}")]));
        if value.is_null() { return Ok(Self::Fixed(1)); }
        if let Some(n) = value.as_u64().filter(|v| (1..=4).contains(v)) {
            return Ok(Self::Fixed(n as u8));
        }
        let entries: Vec<(u8, f32)> = serde_json::from_value(value.clone()).map_err(|_| invalid())?;
        let mut chances = [0.0; 3];
        for (rank, p) in entries {
            if !(1..=4).contains(&rank) || !p.is_finite() || (rank != 1 && p < 0.0) { return Err(invalid()); }
            if rank > 1 { chances[(4 - rank) as usize] += p; }
        }
        Ok(Self::Chances(chances))
    }

    //每一份已经抽中的实物单独判定品质。
    pub fn choose(self, random: impl FnOnce() -> f32) -> u8 {
        match self {
            Self::Fixed(level) => level,
            Self::Chances(chances) => {
                let roll = random();
                let mut threshold = 0.0;
                for (i, p) in chances.into_iter().enumerate() {
                    threshold += p;
                    if p > 0.0 && roll <= threshold { return 4 - i as u8; }
                }
                1
            }
        }
    }
}
