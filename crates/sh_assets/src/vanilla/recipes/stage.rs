use crate::{defs::ResourceCatalog, palette::{BiomeKind, Season}, vanilla::weather::WeatherKind};
use serde_json::Value;

//每段独立计时。群系在加载时解析为槽号，换季和降温只改变剩余时长。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct UnattendedStage {
    pub hours: [f32; 2],
    seasons: [f32; 4],
    biomes: Vec<(u8, f32)>,
    cold: f32,
}

impl UnattendedStage {
    //短格式只写时长，完整格式沿用实体的生长时间和群系、季节倍率。
    pub(super) fn read(row: &Value, resources: &ResourceCatalog) -> Option<Self> {
        let hours = super::super::constants::wait_hours(row.as_str().or_else(|| row["evolve_time"].as_str())?)?;
        let multiplier = |v: &Value| v["evolve_time_multiplier"].as_f64().map(|n| n as f32)
            .filter(|n| n.is_finite() && *n > 0.0);
        let mut seasons = [1.0; 4];
        if let Some(values) = row.get("seasons") {
            for (key, value) in values.as_object()? {
                seasons[Season::ALL.iter().position(|s| s.key() == key)?] =
                    if value["disable_renewal"] == true { 0.0 } else { multiplier(value)? };
            }
        }
        let mut biomes = Vec::new();
        if let Some(values) = row.get("biomes") {
            for (key, value) in values.as_object()? {
                let slot = resources.biomes.iter().position(|b| b.id == *key)?;
                biomes.push((u8::try_from(slot).ok()?, multiplier(value)?));
            }
            biomes.sort_by_key(|pair| pair.0);
        }
        let cold = match row.get("cold") { Some(value) => multiplier(value)?, None => 1.0 };
        Some(Self { hours, seasons, biomes, cold })
    }

    //未声明环境修正时，工位只按游戏时钟运行。
    pub fn multiplier(&self, biome: BiomeKind, season: Season, weather: WeatherKind) -> f32 {
        let local = self.biomes.iter().find(|pair| pair.0 == biome.slot).map_or(1.0, |pair| pair.1);
        self.seasons[season as usize] * local * if weather.is_cold() { self.cold } else { 1.0 }
    }
}
