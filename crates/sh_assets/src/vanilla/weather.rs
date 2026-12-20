use crate::i18n::{self as lang, ExpectText as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

pub mod exposure;

//天气状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WeatherKind {
    #[default]
    Sunny = 0,
    Cloudy = 1,
    Rain = 2,
    Thunderstorm = 3,
    Windy = 4,
    Snow = 5,
    Blizzard = 6,
    Sandstorm = 7,
    Foggy = 8,
    Lucky = 9,
    RainSunny = 10,
    SnowSunny = 11,
    Sandy = 12,
    Titanstorm = 13,
}

impl WeatherKind {
    pub const ALL: [Self; 14] = [
        Self::Sunny,
        Self::Cloudy,
        Self::Rain,
        Self::Thunderstorm,
        Self::Windy,
        Self::Snow,
        Self::Blizzard,
        Self::Sandstorm,
        Self::Foggy,
        Self::Lucky,
        Self::RainSunny,
        Self::SnowSunny,
        Self::Sandy,
        Self::Titanstorm,
    ];

    //解码天气编号。
    pub fn from_index(i: u8) -> Self {
        Self::ALL.get(i as usize).copied().unwrap_or(Self::Sunny)
    }

    //缺少本地译文时显示中文名称。
    pub fn label(self) -> &'static str {
        match self {
            Self::Sunny => lang::tr("assets.vanilla.sunny"),
            Self::Cloudy => lang::tr("assets.vanilla.cloudy"),
            Self::Rain => lang::tr("assets.vanilla.rain"),
            Self::Thunderstorm => lang::tr("assets.vanilla.thunderstorm"),
            Self::Windy => lang::tr("assets.vanilla.windy"),
            Self::Snow => lang::tr("assets.vanilla.snow_2"),
            Self::Blizzard => lang::tr("assets.vanilla.blizzard"),
            Self::Sandstorm => lang::tr("assets.vanilla.sandstorm"),
            Self::Foggy => lang::tr("assets.vanilla.morning_fog"),
            Self::Lucky => lang::tr("assets.vanilla.lucky_day"),
            Self::RainSunny => lang::tr("assets.vanilla.solar_rain"),
            Self::SnowSunny => lang::tr("assets.vanilla.snow"),
            Self::Sandy => lang::tr("assets.vanilla.janshah"),
            Self::Titanstorm => lang::tr("assets.vanilla.storm_titan"),
        }
    }

    //天气提示与居民交谈使用同一个翻译键。
    pub fn i18n_key(self) -> &'static str {
        match self {
            Self::Sunny => "weather.sunny",
            Self::Cloudy => "weather.cloudy",
            Self::Rain => "weather.rain",
            Self::Thunderstorm => "weather.thunderstorm",
            Self::Windy => "weather.windy",
            Self::Snow => "weather.snow",
            Self::Blizzard => "weather.blizzard",
            Self::Sandstorm => "weather.sandstorm",
            Self::Foggy => "weather.foggy",
            Self::Lucky => "weather.lucky",
            Self::RainSunny => "weather.rain_sunny",
            Self::SnowSunny => "weather.snow_sunny",
            Self::Sandy => "weather.sandy",
            Self::Titanstorm => "weather.titanstorm",
        }
    }

    //返回当前语言包下的天气名称。
    pub fn localized_label(self) -> String {
        crate::i18n::t_or(self.i18n_key(), self.label())
    }

    //场景渲染使用的光照强度。
    pub fn light_intensity_mult(self) -> f32 {
        match self {
            Self::Sunny | Self::Lucky => 1.0,
            Self::RainSunny | Self::SnowSunny => 0.92,
            Self::Cloudy | Self::Windy | Self::Foggy | Self::Sandy => 0.84,
            Self::Rain | Self::Snow => 0.72,
            Self::Thunderstorm | Self::Blizzard => 0.54,
            Self::Sandstorm => 0.70,
            Self::Titanstorm => 0.42,
        }
    }

    //寒冷天气需要提醒居民保暖。
    pub fn is_cold(self) -> bool {
        matches!(self, Self::Snow | Self::Blizzard | Self::SnowSunny)
    }

    //有降水时显示户外提示。
    pub fn is_wet(self) -> bool {
        matches!(self, Self::Rain | Self::Thunderstorm | Self::RainSunny | Self::Titanstorm)
    }

    //气象效果使用固定编号，太阳雨和晴雪分别有独立定义。
    const URIS: [&'static str; 14] = [
        "stonehearth:weather:sunny", "stonehearth:weather:cloudy", "stonehearth:weather:rain",
        "stonehearth:weather:thunderstorm", "stonehearth:weather:windy", "stonehearth:weather:snow",
        "stonehearth:weather:blizzard", "stonehearth:weather:sandstorm", "stonehearth:weather:foggy",
        "stonehearth:weather:lucky", "stonehearth:weather:rain:sunny", "stonehearth:weather:snow:sunny",
        "stonehearth:weather:sandy", "stonehearth:weather:titanstorm",
    ];

    //沙漠的同类天气仍沿用相同编号，实际定义以群系所用的别名为准。
    fn from_uri(uri: &str) -> Option<Self> {
        let key = uri.strip_suffix(":desert").unwrap_or(uri);
        Self::URIS.iter().position(|&s| s == key).map(|i| Self::ALL[i])
    }
}

//季节表在读包时编译，运行时不再按字符串解析或重新累加权重。
#[derive(Clone, Debug, Serialize)]
pub struct Forecast {
    entries: Vec<Vec<(WeatherKind, f64, u8)>>,
    seasonal: Vec<(WeatherKind, f64, u8)>,
    pub mean_growth_rate: f32,
}

impl Forecast {
    //保持原始条目顺序和小数权重，零权重不加入候选。
    pub(super) fn read(data: &Value, context: &str, weather: &[WeatherDef], duration: u32) -> Result<Self> {
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.invalid_weather_watch_marking_weight", &[format_args!("{context}")]));
        let items = data.as_array().ok_or_else(invalid)?;
        let days = if items.iter().any(|item| item["weight"].is_array()) { duration as usize } else { 1 };
        let mut entries = vec![Vec::new(); days];
        let mut growth = vec![0.0; days];
        let mut seasonal = Vec::new();
        for item in items {
            let invalid = || AssetError::Definition(lang::trf("assets.vanilla.invalid_weather_mark_weight", &[format_args!("{context}"), format_args!("{item}")]));
            let uri = item["uri"].as_str().ok_or_else(invalid)?;
            let kind = WeatherKind::from_uri(item["base"].as_str().unwrap_or(uri)).ok_or_else(invalid)?;
            let variant = if item.get("base").is_some() {
                let index = weather.iter().position(|w| w.uri == uri).ok_or_else(invalid)?;
                u8::try_from(index).map_err(|_| invalid())?
            } else { 0 };
            let index = if variant == 0 { kind as usize } else { variant as usize };
            let weights = match &item["weight"] {
                Value::Array(values) => values.as_slice(),
                value => std::slice::from_ref(value),
            };
            if weights.is_empty() || weights.iter().any(|v| !v.as_f64().is_some_and(|w| w.is_finite() && w >= 0.0)) {
                return Err(invalid());
            }
            let peak = weights.iter().map(|w| w.as_f64().unwrap()).fold(0.0, f64::max);
            if peak > 0.0 { seasonal.push((kind, peak, variant)); }
            //每种天气独立分段，同季的两段、三段和固定权重可以混用。
            for (day, choices) in entries.iter_mut().enumerate() {
                let weight = weights[day * weights.len() / days].as_f64().unwrap();
                if weight == 0.0 { continue; }
                let total = choices.last().map_or(0.0, |&(_, sum, _)| sum) + weight;
                if !total.is_finite() { return Err(invalid()); }
                growth[day] += f64::from(weather[index].growth_rate) * weight;
                choices.push((kind, total, variant));
            }
        }
        for (choices, rate) in entries.iter().zip(&mut growth) {
            *rate /= choices.last().ok_or_else(invalid)?.1;
        }
        let mean_growth_rate = (growth.iter().sum::<f64>() / days as f64) as f32;
        if !mean_growth_rate.is_finite() || mean_growth_rate <= 0.0 { return Err(invalid()); }
        Ok(Self { entries, seasonal, mean_growth_rate })
    }

    //调候从当季其余天气中抽取，分段天气以全季最大权重参加一次。
    pub fn alternative(&self, current: (WeatherKind, u8), roll: u32) -> Option<(WeatherKind, u8)> {
        let options = self.seasonal.iter().copied().filter(|&(kind, _, variant)| (kind, variant) != current);
        let total = options.clone().map(|(_, weight, _)| weight).sum::<f64>();
        let mut pick = f64::from(roll) * (1.0 / 4294967296.0) * total;
        for (kind, weight, variant) in options {
            if pick < weight { return Some((kind, variant)); }
            pick -= weight;
        }
        None
    }

    //随机数取自房主的世界状态，预估成熟时间不消耗这个序列。
    pub fn choose(&self, roll: u32) -> WeatherKind {
        self.choose_variant(roll, 0).0
    }

    //同一基础天气可以有多份季节定义，预报和当天共用一次抽取结果。
    pub fn choose_variant(&self, roll: u32, day: u32) -> (WeatherKind, u8) {
        let choices = &self.entries[day as usize % self.entries.len()];
        let total = choices.last().expect_text("assets.vanilla.weather_watch_verified").1;
        let target = f64::from(roll) * (1.0 / 4294967296.0) * total;
        let (kind, _, variant) = choices[choices.partition_point(|e| e.1 <= target)];
        (kind, variant)
    }
}

//生长、地形视距和积雪变化取自天气定义，图标和环境音不参与联机校验。
#[derive(Debug, Clone, Serialize)]
pub struct WeatherDef {
    pub uri: String,
    pub bad_weather: bool,
    #[serde(skip)]
    pub label: Option<String>,
    pub exposure: Option<exposure::Rules>,
    pub growth_rate: f32,
    pub vision_multiplier: f32,
    pub snow_accumulation_per_minute: f64,
    #[serde(skip)]
    pub icon: String,
    #[serde(skip)]
    pub ambient_sound_key: Option<String>,
}

impl WeatherDef {
    //天气文件指定的是耗时倍率。没有声明的天气沿用普通生长时间。
    fn load(vfs: &ModVfs, registry: &ModRegistry, uri: &str) -> Result<Self> {
        let doc = registry.load_merged_json(vfs, uri)?;
        let growth_rate = match doc.get("plant_growth_time_multiplier") {
            None => 1.0,
            Some(value) => value.as_f64().map(|v| (v as f32).recip())
                .filter(|n| n.is_finite() && *n > 0.0)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.time_consuming_rate_plant_growth", &[format_args!("{uri}"), format_args!("{value}")])))?,
        };
        let vision_multiplier = match doc.get("vision_multiplier") {
            None => 1.0,
            Some(value) => value.as_f64().map(|v| v as f32).filter(|v| v.is_finite() && *v > 0.0)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.invalid_range_multiplier", &[format_args!("{uri}"), format_args!("{value}")])))?,
        };
        //省略时一整天融完满地积雪，显式的零表示保持当前雪量。
        let snow_accumulation_per_minute = match doc.get("snow_accumulation_per_minute") {
            None => -1.0 / 60.0 / 24.0,
            Some(value) => value.as_f64().filter(|v| v.is_finite())
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.change_snow_per_minute_valid", &[format_args!("{uri}"), format_args!("{value}")])))?,
        };
        let icon = doc["icon"].as_str().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_weather_icon", &[format_args!("{uri}")])))?;
        let icon = registry.resolve_uri(icon, "")?;
        if !vfs.contains_file(&icon) { return Err(AssetError::NotFound(icon)); }
        let ambient_sound_key = doc["ambient_sound_key"].as_str().map(str::to_owned);
        let exposure = doc.get("sh_core:exposure").map(|data| exposure::Rules::load(vfs, registry, data, uri)).transpose()?;
        let label = doc["sh_core:weather_label"].as_str().map(str::to_owned);
        Ok(Self { uri: uri.into(), bad_weather: doc["is_bad_weather"] == true, label, exposure, growth_rate,
            vision_multiplier, snow_accumulation_per_minute, icon, ambient_sound_key })
    }

    //先选用群系实际引用的天气定义，其余编号供剧情和手动调候使用。
    pub(super) fn load_all(vfs: &ModVfs, registry: &ModRegistry, seasons: &Value) -> Result<Vec<Self>> {
        let mut uris: [&str; 14] = WeatherKind::URIS;
        let mut extra = std::collections::BTreeSet::new();
        for season in seasons.as_object().into_iter().flat_map(|s| s.values()) {
            for entry in season["weather"].as_array().into_iter().flatten() {
                if let Some(uri) = entry["uri"].as_str() && entry.get("base").is_some() {
                    extra.insert(uri);
                } else if let Some(uri) = entry["uri"].as_str() && let Some(kind) = WeatherKind::from_uri(uri) {
                    uris[kind as usize] = uri;
                }
            }
        }
        uris.into_iter().chain(extra).map(|uri| Self::load(vfs, registry, uri)).collect()
    }
}
