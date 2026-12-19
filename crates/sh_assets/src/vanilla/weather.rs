use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

// 原版全部 14 种天气状态（对齐 stonehearth/data/weather/*/*.json：含雾天/幸运日/太阳雨/晴雪/扬沙/泰坦风暴）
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
            Self::Sunny => "晴朗",
            Self::Cloudy => "多云",
            Self::Rain => "细雨",
            Self::Thunderstorm => "雷暴",
            Self::Windy => "大风",
            Self::Snow => "降雪",
            Self::Blizzard => "暴风雪",
            Self::Sandstorm => "沙尘暴",
            Self::Foggy => "晨雾",
            Self::Lucky => "幸运之日",
            Self::RainSunny => "太阳雨",
            Self::SnowSunny => "晴雪",
            Self::Sandy => "扬沙",
            Self::Titanstorm => "泰坦风暴",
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
    entries: Vec<(WeatherKind, f64)>,
    pub mean_growth_rate: f32,
}

impl Forecast {
    //保持原始条目顺序和小数权重，零权重不加入候选。
    pub(super) fn read(data: &Value, context: &str, weather: &[WeatherDef]) -> Result<Self> {
        let invalid = || AssetError::Definition(format!("{context} 的天气表、标识或权重无效，{data}"));
        let mut entries = Vec::new();
        let mut total = 0.0;
        let mut growth = 0.0;
        for item in data.as_array().ok_or_else(invalid)? {
            let kind = item["uri"].as_str().and_then(WeatherKind::from_uri).ok_or_else(invalid)?;
            let weight = item["weight"].as_f64().filter(|w| w.is_finite() && *w >= 0.0).ok_or_else(invalid)?;
            if weight == 0.0 { continue; }
            total += weight;
            growth += f64::from(weather[kind as usize].growth_rate) * weight;
            if !total.is_finite() { return Err(invalid()); }
            entries.push((kind, total));
        }
        if entries.is_empty() { return Err(invalid()); }
        let mean_growth_rate = (growth / total) as f32;
        if !mean_growth_rate.is_finite() || mean_growth_rate <= 0.0 { return Err(invalid()); }
        Ok(Self { entries, mean_growth_rate })
    }

    //随机数取自房主的世界状态，预估成熟时间不消耗这个序列。
    pub fn choose(&self, roll: u32) -> WeatherKind {
        let total = self.entries.last().expect("天气表已校验").1;
        let target = f64::from(roll) * (1.0 / 4294967296.0) * total;
        self.entries[self.entries.partition_point(|e| e.1 <= target)].0
    }
}

//生长、地形视距和积雪变化取自天气定义，图标和环境音不参与联机校验。
#[derive(Debug, Clone, Serialize)]
pub struct WeatherDef {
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
                .ok_or_else(|| AssetError::Definition(format!("{uri} 的植物生长耗时倍率无效，{value}")))?,
        };
        let vision_multiplier = match doc.get("vision_multiplier") {
            None => 1.0,
            Some(value) => value.as_f64().map(|v| v as f32).filter(|v| v.is_finite() && *v > 0.0)
                .ok_or_else(|| AssetError::Definition(format!("{uri} 的视距倍率无效，{value}")))?,
        };
        //省略时一整天融完满地积雪，显式的零表示保持当前雪量。
        let snow_accumulation_per_minute = match doc.get("snow_accumulation_per_minute") {
            None => -1.0 / 60.0 / 24.0,
            Some(value) => value.as_f64().filter(|v| v.is_finite())
                .ok_or_else(|| AssetError::Definition(format!("{uri} 的每分钟积雪变化量无效，{value}")))?,
        };
        let icon = doc["icon"].as_str().ok_or_else(|| AssetError::Definition(format!("{uri} 缺少天气图标")))?;
        let icon = registry.resolve_uri(icon, "")?;
        if !vfs.contains_file(&icon) { return Err(AssetError::NotFound(icon)); }
        let ambient_sound_key = doc["ambient_sound_key"].as_str().map(str::to_owned);
        Ok(Self { growth_rate, vision_multiplier, snow_accumulation_per_minute, icon, ambient_sound_key })
    }

    //先选用群系实际引用的天气定义，其余编号供剧情和手动调候使用。
    pub(super) fn load_all(vfs: &ModVfs, registry: &ModRegistry, seasons: &Value) -> Result<Vec<Self>> {
        let mut uris: [&str; 14] = WeatherKind::URIS;
        for season in seasons.as_object().into_iter().flat_map(|s| s.values()) {
            for entry in season["weather"].as_array().into_iter().flatten() {
                if let Some(uri) = entry["uri"].as_str() && let Some(kind) = WeatherKind::from_uri(uri) {
                    uris[kind as usize] = uri;
                }
            }
        }
        uris.into_iter().map(|uri| Self::load(vfs, registry, uri)).collect()
    }
}
