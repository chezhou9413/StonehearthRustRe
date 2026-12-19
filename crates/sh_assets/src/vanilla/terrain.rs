use crate::error::{AssetError, Result};
use serde_json::Value;
use serde::Deserialize;

//地貌台阶按所属群系的生成数据解释。
#[derive(Debug, Clone, Copy, Deserialize, serde::Serialize)]
pub struct Steps {
    pub step_size: i32,
    pub step_count: i32,
    #[serde(default)]
    pub valley_count: i32,
}

//噪声频谱同时供选址图和实体地图使用。
#[derive(Debug, Clone, Copy, Deserialize, serde::Serialize)]
pub struct TerrainNoise {
    pub octaves: u8,
    pub persistence_ratio: f32,
    pub bandlimit: f32,
    pub aspect_ratio: f32,
}

//悬崖边沿多层块状岩突细化参数。
#[derive(Debug, Clone, Copy, Deserialize, serde::Serialize)]
pub struct DetailFnParams {
    pub octaves: u8,
    pub persistence_ratio: f32,
    pub amplitude: f32,
    pub layer_thickness: i32,
    #[serde(default = "single_layer")]
    pub layer_count: i32,
    pub unit_length: i32,
}

//未指定叠加层数的高度函数只计算一层。
fn single_layer() -> i32 { 1 }

//单层地貌（丘陵/山地）的深宽与高差细化配置。
#[derive(Debug, Clone, Copy, Deserialize, serde::Serialize)]
pub struct DetailLayerProfile {
    #[serde(rename = "depth_function")]
    pub depth: DetailFnParams,
    #[serde(rename = "height_function")]
    pub height: DetailFnParams,
}

//水域 Simplex 噪声分布参数。
#[derive(Debug, Clone, Copy, Deserialize, serde::Serialize)]
pub struct WaterNoiseParams {
    pub octaves: u8,
    pub persistence_ratio: f32,
    pub bandlimit: f32,
    pub range: f32,
    pub aspect_ratio: f32,
    pub mean_plains: f32,
    pub mean_foothills: f32,
    pub mean_mountains: f32,
}

//环状亮边宽度参数。
#[derive(Debug, Clone, Copy, Deserialize, serde::Serialize)]
pub struct RingWidths {
    pub dirt_edge_1: u8,
    pub grass_edge_1: u8,
    pub grass_edge_2: u8,
    pub grass_hills_edge_1: u8,
    pub grass_hills_edge_2: u8,
}

#[derive(Debug, Clone, Copy, Deserialize, serde::Serialize)]
pub struct TerrainProfile {
    pub height_base: i32,
    pub plains_percentage: f32,
    pub noise_map_settings: TerrainNoise,
    pub plains: Steps,
    pub foothills: Steps,
    pub mountains: Steps,
    pub detail_mountains: DetailLayerProfile,
    pub detail_foothills: DetailLayerProfile,
    pub water_depth: [i32; 2],
    pub water_noise: WaterNoiseParams,
    pub rings: RingWidths,
}

impl TerrainProfile {
    //选址和实景共用同一份分层参数，加载时拦截空层和非法噪声尺度。
    pub(super) fn load(doc: &Value, uri: &str) -> Result<Self> {
        let terrain = &doc["terrain"];
        let water = &doc["landscape"]["water"];
        let noise = &water["noise_map_settings"];
        let rings = &doc["ring_tesselation"];
        let p = Self::deserialize(&serde_json::json!({
            "height_base": terrain["height_base"],
            "plains_percentage": terrain["plains_percentage"],
            "noise_map_settings": terrain["noise_map_settings"],
            "plains": terrain["plains"], "foothills": terrain["foothills"], "mountains": terrain["mountains"],
            "detail_mountains": doc["terrain_detailer"]["mountains"],
            "detail_foothills": doc["terrain_detailer"]["foothills"],
            "water_depth": [water["depth"]["shallow"], water["depth"]["deep"]],
            "water_noise": {
                "octaves": noise["octaves"], "persistence_ratio": noise["persistence_ratio"],
                "bandlimit": noise["bandlimit"], "range": noise["range"], "aspect_ratio": noise["aspect_ratio"],
                "mean_plains": noise["mean"]["plains"], "mean_foothills": noise["mean"]["foothills"],
                "mean_mountains": noise["mean"]["mountains"]
            },
            "rings": {
                "dirt_edge_1": rings["dirt"][0]["width"],
                "grass_edge_1": rings["grass"][0]["width"], "grass_edge_2": rings["grass"][1]["width"],
                "grass_hills_edge_1": rings["grass_hills"][0]["width"],
                "grass_hills_edge_2": rings["grass_hills"][1]["width"]
            }
        })).map_err(|e| AssetError::Definition(format!("{uri} 地形参数无效，{e}")))?;
        if [p.plains, p.foothills, p.mountains].iter().any(|s| s.step_size <= 0 || s.step_count <= 0)
            || !(1.0..100.0).contains(&p.plains_percentage)
            || !(0..=p.plains.step_count).contains(&p.plains.valley_count)
            || p.water_depth[0] <= 0 || p.water_depth[1] < p.water_depth[0]
            || p.water_noise.range <= 0.0 || p.water_noise.bandlimit <= 0.0 || p.water_noise.aspect_ratio <= 0.0
            || p.noise_map_settings.bandlimit <= 0.0 || p.noise_map_settings.aspect_ratio <= 0.0
            || [p.detail_foothills, p.detail_mountains].iter().flat_map(|l| [l.depth, l.height])
                .any(|d| d.unit_length <= 0 || d.layer_thickness <= 0 || d.layer_count <= 0)
        {
            return Err(crate::error::AssetError::Definition(format!("{uri} 地形分层、水深或噪声参数无效")));
        }
        Ok(p)
    }

    //河谷标高由平原台阶和谷地层数决定。
    pub fn valley_level(self) -> i32 {
        self.height_base + self.plains.valley_count * self.plains.step_size
    }

    pub fn plains_max(self) -> i32 {
        self.height_base + self.plains.step_size * self.plains.step_count
    }

    pub fn water_level(self) -> i32 {
        self.valley_level() - 1
    }

    pub fn hill_base(self) -> i32 {
        self.plains_max() + self.foothills.step_size
    }

    // 丘陵顶层高程（同时也是原版 mountains.height_base）
    pub fn foothills_max(self) -> i32 {
        self.plains_max() + self.foothills.step_size * self.foothills.step_count
    }

    // 首级裸岩山地台阶高程（foothills_max + mountains.step_size）
    pub fn mountain_base(self) -> i32 {
        self.foothills_max() + self.mountains.step_size
    }

    pub fn peak(self) -> i32 {
        self.foothills_max() + self.mountains.step_size * self.mountains.step_count
    }

    // 严格对齐原版 height_map_renderer.lua:20-34 的 6 层岩层高程映射
    pub fn rock_layer_index(self, wy: i32) -> usize {
        let mbase = self.foothills_max();
        let mstep = self.mountains.step_size.max(1);
        for layer in 0..6 {
            let max_h = mbase + mstep * (layer as i32 + 1);
            if wy <= max_h {
                return layer;
            }
        }
        5
    }
}
