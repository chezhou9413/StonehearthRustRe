use crate::{palette::BiomeKind, vfs::ModVfs};
use serde::Deserialize;

//地貌台阶按所属群系的生成数据解释。
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Steps {
    pub step_size: i32,
    pub step_count: i32,
    #[serde(default)]
    pub valley_count: i32,
}

//噪声频谱同时供选址图和实体地图使用。
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct TerrainNoise {
    pub octaves: u8,
    pub persistence_ratio: f32,
    pub bandlimit: f32,
    pub aspect_ratio: f32,
}

//悬崖边沿多层块状岩突细化参数（对齐 terrain_detailer.lua）。
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct DetailFnParams {
    #[serde(default = "default_detail_octaves")]
    pub octaves: u8,
    #[serde(default = "default_detail_persistence")]
    pub persistence_ratio: f32,
    #[serde(default = "default_detail_amplitude")]
    pub amplitude: f32,
    #[serde(default = "default_one")]
    pub layer_thickness: i32,
    #[serde(default = "default_one")]
    pub layer_count: i32,
    #[serde(default = "default_unit_len")]
    pub unit_length: i32,
}

fn default_detail_octaves() -> u8 { 4 }
fn default_detail_persistence() -> f32 { 0.2 }
fn default_detail_amplitude() -> f32 { 2.5 }
fn default_one() -> i32 { 1 }
fn default_unit_len() -> i32 { 8 }

//单层地貌（丘陵/山地）的深宽与高差细化配置。
#[derive(Debug, Clone, Copy)]
pub struct DetailLayerProfile {
    pub depth: DetailFnParams,
    pub height: DetailFnParams,
}

//水域 Simplex 噪声分布参数（对应 landscape.water.noise_map_settings）。
#[derive(Debug, Clone, Copy)]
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

//单个地形阶层的树木高斯噪声参数（均值、标准差与密度）。
#[derive(Debug, Clone, Copy)]
pub struct TreeBandParams {
    pub mean: f32,
    pub std_dev: f32,
    pub density: f32,
}

//林木高斯分布参数（对应 landscape.trees.noise_map_parameters，支持沙漠绿洲聚林）。
#[derive(Debug, Clone, Copy)]
pub struct TreeNoiseProfile {
    pub water_offset: f32,
    pub boundary_offset: f32,
    pub plains_1: TreeBandParams,
    pub plains_2: TreeBandParams,
    pub foothills_1: TreeBandParams,
    pub foothills_2: TreeBandParams,
    pub mountains_1: TreeBandParams,
}

//环状亮边宽度参数（对应 ring_tesselation）。
#[derive(Debug, Clone, Copy)]
pub struct RingWidths {
    pub dirt_edge_1: u8,
    pub grass_edge_1: u8,
    pub grass_edge_2: u8,
    pub grass_hills_edge_1: u8,
    pub grass_hills_edge_2: u8,
}

#[derive(Debug, Clone, Copy)]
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
    pub water_threshold: f32,
    pub trees: TreeNoiseProfile,
    pub rings: RingWidths,
}

#[derive(Debug, Deserialize)]
struct RawTerrainSection {
    height_base: i32,
    plains_percentage: f32,
    noise_map_settings: TerrainNoise,
    plains: Steps,
    foothills: Steps,
    mountains: Steps,
}

impl TerrainProfile {
    //独立构造地形时使用随程序支持的三个原版群系精确参数。
    pub fn standard(b: BiomeKind) -> Self {
        let rings = RingWidths {
            dirt_edge_1: 8,
            grass_edge_1: 4,
            grass_edge_2: 6,
            grass_hills_edge_1: 3,
            grass_hills_edge_2: 5,
        };
        match b {
            BiomeKind::Temperate => Self {
                height_base: 36,
                plains_percentage: 40.0,
                noise_map_settings: TerrainNoise {
                    octaves: 4,
                    persistence_ratio: 0.015,
                    bandlimit: 3.5,
                    aspect_ratio: 1.0,
                },
                plains: Steps { step_size: 2, step_count: 2, valley_count: 1 },
                foothills: Steps { step_size: 10, step_count: 2, valley_count: 0 },
                mountains: Steps { step_size: 15, step_count: 7, valley_count: 0 },
                detail_mountains: DetailLayerProfile {
                    depth: DetailFnParams { octaves: 4, persistence_ratio: 0.2, amplitude: 2.5, layer_thickness: 3, layer_count: 2, unit_length: 12 },
                    height: DetailFnParams { octaves: 4, persistence_ratio: 0.1, amplitude: 2.5, layer_thickness: 5, layer_count: 1, unit_length: 16 },
                },
                detail_foothills: DetailLayerProfile {
                    depth: DetailFnParams { octaves: 4, persistence_ratio: 0.2, amplitude: 2.5, layer_thickness: 1, layer_count: 2, unit_length: 6 },
                    height: DetailFnParams { octaves: 4, persistence_ratio: 0.1, amplitude: 2.5, layer_thickness: 3, layer_count: 1, unit_length: 8 },
                },
                water_depth: [5, 10],
                water_noise: WaterNoiseParams {
                    octaves: 4,
                    persistence_ratio: 0.01,
                    bandlimit: 4.0,
                    range: 80.0,
                    aspect_ratio: 1.2,
                    mean_plains: -5.0,
                    mean_foothills: -20.0,
                    mean_mountains: -18.0,
                },
                water_threshold: 0.5625,
                trees: TreeNoiseProfile {
                    water_offset: 50.0,
                    boundary_offset: -5.0,
                    plains_1: TreeBandParams { mean: -40.0, std_dev: 0.0, density: 0.0 },
                    plains_2: TreeBandParams { mean: -5.0, std_dev: 50.0, density: 1.0 },
                    foothills_1: TreeBandParams { mean: 15.0, std_dev: 15.0, density: 0.9 },
                    foothills_2: TreeBandParams { mean: 8.0, std_dev: 20.0, density: 0.7 },
                    mountains_1: TreeBandParams { mean: 8.0, std_dev: 20.0, density: 0.7 },
                },
                rings,
            },
            BiomeKind::Desert => Self {
                height_base: 36,
                plains_percentage: 80.0,
                noise_map_settings: TerrainNoise {
                    octaves: 2,
                    persistence_ratio: 0.5,
                    bandlimit: 3.0,
                    aspect_ratio: 1.0,
                },
                plains: Steps { step_size: 2, step_count: 2, valley_count: 1 },
                foothills: Steps { step_size: 5, step_count: 2, valley_count: 0 },
                mountains: Steps { step_size: 20, step_count: 4, valley_count: 0 },
                detail_mountains: DetailLayerProfile {
                    depth: DetailFnParams { octaves: 2, persistence_ratio: 0.4, amplitude: 2.5, layer_thickness: 3, layer_count: 4, unit_length: 12 },
                    height: DetailFnParams { octaves: 4, persistence_ratio: 0.1, amplitude: 2.5, layer_thickness: 3, layer_count: 1, unit_length: 2 },
                },
                detail_foothills: DetailLayerProfile {
                    depth: DetailFnParams { octaves: 4, persistence_ratio: 0.2, amplitude: 2.5, layer_thickness: 3, layer_count: 6, unit_length: 6 },
                    height: DetailFnParams { octaves: 4, persistence_ratio: 0.1, amplitude: 2.5, layer_thickness: 1, layer_count: 1, unit_length: 24 },
                },
                water_depth: [2, 5],
                water_noise: WaterNoiseParams {
                    octaves: 5,
                    persistence_ratio: 0.01,
                    bandlimit: 2.0,
                    range: 100.0,
                    aspect_ratio: 1.2,
                    mean_plains: -25.0,
                    mean_foothills: -60.0,
                    mean_mountains: -60.0,
                },
                water_threshold: 0.75,
                trees: TreeNoiseProfile {
                    water_offset: 50.0,
                    boundary_offset: -5.0,
                    plains_1: TreeBandParams { mean: -5.0, std_dev: 0.0, density: 0.3 },
                    plains_2: TreeBandParams { mean: -2.0, std_dev: 0.0, density: 0.3 },
                    foothills_1: TreeBandParams { mean: -5.0, std_dev: 0.0, density: 0.3 },
                    foothills_2: TreeBandParams { mean: -5.0, std_dev: 0.0, density: 0.3 },
                    mountains_1: TreeBandParams { mean: -5.0, std_dev: 0.0, density: 0.3 },
                },
                rings,
            },
            BiomeKind::Arctic => Self {
                height_base: 36,
                plains_percentage: 82.0,
                noise_map_settings: TerrainNoise {
                    octaves: 3,
                    persistence_ratio: 0.005,
                    bandlimit: 4.0,
                    aspect_ratio: 0.5,
                },
                plains: Steps { step_size: 2, step_count: 2, valley_count: 2 },
                foothills: Steps { step_size: 20, step_count: 2, valley_count: 0 },
                mountains: Steps { step_size: 10, step_count: 7, valley_count: 0 },
                detail_mountains: DetailLayerProfile {
                    depth: DetailFnParams { octaves: 4, persistence_ratio: 0.2, amplitude: 2.5, layer_thickness: 3, layer_count: 1, unit_length: 12 },
                    height: DetailFnParams { octaves: 4, persistence_ratio: 0.1, amplitude: 2.5, layer_thickness: 5, layer_count: 1, unit_length: 16 },
                },
                detail_foothills: DetailLayerProfile {
                    depth: DetailFnParams { octaves: 4, persistence_ratio: 0.2, amplitude: 2.5, layer_thickness: 1, layer_count: 2, unit_length: 8 },
                    height: DetailFnParams { octaves: 4, persistence_ratio: 0.1, amplitude: 2.5, layer_thickness: 1, layer_count: 1, unit_length: 10 },
                },
                water_depth: [5, 10],
                water_noise: WaterNoiseParams {
                    octaves: 2,
                    persistence_ratio: 1.0,
                    bandlimit: 64.0,
                    range: 100.0,
                    aspect_ratio: 1.0,
                    mean_plains: 0.0,
                    mean_foothills: -100.0,
                    mean_mountains: -100.0,
                },
                water_threshold: 0.50,
                trees: TreeNoiseProfile {
                    water_offset: 120.0,
                    boundary_offset: 0.0,
                    plains_1: TreeBandParams { mean: -300.0, std_dev: 0.0, density: 0.0 },
                    plains_2: TreeBandParams { mean: -8.0, std_dev: 50.0, density: 1.0 },
                    foothills_1: TreeBandParams { mean: 10.0, std_dev: 40.0, density: 0.9 },
                    foothills_2: TreeBandParams { mean: 10.0, std_dev: 30.0, density: 0.8 },
                    mountains_1: TreeBandParams { mean: -4.0, std_dev: 80.0, density: 0.6 },
                },
                rings,
            },
        }
    }

    //读取已挂载群系的完整高程、悬崖细化器、水域、林木与亮边参数。
    pub fn load(vfs: &ModVfs, b: BiomeKind) -> Self {
        let path = format!("stonehearth/data/biome/{}_generation_data.json", b.key());
        let mut p = Self::standard(b);
        let parsed = (|| -> Result<(), String> {
            let bytes = vfs.read_bytes(&path).map_err(|e| e.to_string())?;
            let doc: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            let raw: RawTerrainSection =
                serde_json::from_value(doc["terrain"].clone()).map_err(|e| e.to_string())?;
            if [raw.plains, raw.foothills, raw.mountains]
                .iter()
                .any(|s| s.step_size <= 0 || s.step_count <= 0)
                || !(1.0..100.0).contains(&raw.plains_percentage)
            {
                return Err("无效的地貌分层参数".into());
            }
            p.height_base = raw.height_base;
            p.plains_percentage = raw.plains_percentage;
            p.noise_map_settings = raw.noise_map_settings;
            p.plains = raw.plains;
            p.foothills = raw.foothills;
            p.mountains = raw.mountains;

            if let Ok(d) = serde_json::from_value::<DetailFnParams>(doc["terrain_detailer"]["mountains"]["depth_function"].clone()) {
                p.detail_mountains.depth = d;
            }
            if let Ok(h) = serde_json::from_value::<DetailFnParams>(doc["terrain_detailer"]["mountains"]["height_function"].clone()) {
                p.detail_mountains.height = h;
            }
            if let Ok(d) = serde_json::from_value::<DetailFnParams>(doc["terrain_detailer"]["foothills"]["depth_function"].clone()) {
                p.detail_foothills.depth = d;
            }
            if let Ok(h) = serde_json::from_value::<DetailFnParams>(doc["terrain_detailer"]["foothills"]["height_function"].clone()) {
                p.detail_foothills.height = h;
            }

            let w = &doc["landscape"]["water"];
            if let (Some(sh), Some(dp)) = (w["depth"]["shallow"].as_i64(), w["depth"]["deep"].as_i64())
                && sh >= 1
                && dp >= sh
            {
                p.water_depth = [sh as i32, dp as i32];
            }
            let wn = &w["noise_map_settings"];
            if let (Some(oct), Some(pr), Some(bl), Some(rg), Some(ar)) = (
                wn["octaves"].as_u64(),
                wn["persistence_ratio"].as_f64(),
                wn["bandlimit"].as_f64(),
                wn["range"].as_f64(),
                wn["aspect_ratio"].as_f64(),
            ) && rg > 0.0
                && bl > 0.0
            {
                let mp = wn["mean"]["plains"].as_f64().unwrap_or(p.water_noise.mean_plains as f64);
                let mf = wn["mean"]["foothills"].as_f64().unwrap_or(p.water_noise.mean_foothills as f64);
                let mm = wn["mean"]["mountains"].as_f64().unwrap_or(p.water_noise.mean_mountains as f64);
                p.water_noise = WaterNoiseParams {
                    octaves: oct.clamp(1, 8) as u8,
                    persistence_ratio: pr as f32,
                    bandlimit: bl as f32,
                    range: rg as f32,
                    aspect_ratio: ar.max(0.1) as f32,
                    mean_plains: mp as f32,
                    mean_foothills: mf as f32,
                    mean_mountains: mm as f32,
                };
                p.water_threshold = (0.5 - mp / rg).clamp(0.0, 1.0) as f32;
            }

            let tn = &doc["landscape"]["trees"]["noise_map_parameters"];
            if let Some(wo) = tn["mean_offset"]["water"].as_f64() {
                p.trees.water_offset = wo as f32;
            }
            if let Some(bo) = tn["mean_offset"]["boundary"].as_f64() {
                p.trees.boundary_offset = bo as f32;
            }
            let read_band = |node: &serde_json::Value, fallback: TreeBandParams| -> TreeBandParams {
                if node.is_object() {
                    TreeBandParams {
                        mean: node["mean"].as_f64().map(|v| v as f32).unwrap_or(fallback.mean),
                        std_dev: node["std_dev"].as_f64().map(|v| v as f32).unwrap_or(fallback.std_dev),
                        density: node["density"].as_f64().map(|v| v as f32).unwrap_or(fallback.density),
                    }
                } else {
                    fallback
                }
            };
            let tb = &tn["terrain_based"];
            p.trees.plains_1 = read_band(&tb["plains"]["1"], p.trees.plains_1);
            p.trees.plains_2 = read_band(&tb["plains"]["2"], p.trees.plains_2);
            p.trees.foothills_1 = read_band(&tb["foothills"]["1"], p.trees.foothills_1);
            p.trees.foothills_2 = read_band(&tb["foothills"]["2"], p.trees.foothills_2);
            p.trees.mountains_1 = read_band(&tb["mountains"]["1"], p.trees.mountains_1);

            let rt = &doc["ring_tesselation"];
            if let Some(w) = rt["dirt"][0]["width"].as_u64() {
                p.rings.dirt_edge_1 = w.clamp(1, 16) as u8;
            }
            if let Some(w) = rt["grass"][0]["width"].as_u64() {
                p.rings.grass_edge_1 = w.clamp(1, 16) as u8;
            }
            if let Some(w) = rt["grass"][1]["width"].as_u64() {
                p.rings.grass_edge_2 = w.clamp(1, 16) as u8;
            }
            if let Some(w) = rt["grass_hills"][0]["width"].as_u64() {
                p.rings.grass_hills_edge_1 = w.clamp(1, 16) as u8;
            }
            if let Some(w) = rt["grass_hills"][1]["width"].as_u64() {
                p.rings.grass_hills_edge_2 = w.clamp(1, 16) as u8;
            }
            Ok(())
        })();
        if let Err(e) = parsed {
            log::warn!("读取群系 {path} 失败：{e}");
        }
        p
    }

    // 严格对齐原版 biome.lua:186-210 的各阶层高程基准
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
