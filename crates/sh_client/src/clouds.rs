use glam::{Mat4, Vec3};
use sh_sim::{DayLighting, WeatherKind};

use crate::mesh::InstanceRaw;

// 单朵原版风格 3D 分层积云团参数（由多层扁平体素方块叠加构成，随风缓慢横穿天幕）
struct CloudCluster {
    base_x: f32,
    base_z: f32,
    height_offset: f32,
    scale_x: f32,
    scale_y: f32,
    scale_z: f32,
    speed_mult: f32,
    seed: u32,
}

// 原版石炉天幕体素云层生成器（支持晴朗/多云/雨雪/雷暴/沙尘暴形态、昼夜色温与地平线淡入淡出）
pub struct SkyCloudLayer {
    clusters: Vec<CloudCluster>,
}

impl SkyCloudLayer {
    //生成固定的云团布局与层间高差。
    pub fn new() -> Self {
        let mut clusters = Vec::with_capacity(34);
        let mut rng: u32 = 0x57A1_C10D;
        let mut next_u32 = || {
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            rng
        };

        for i in 0..34u32 {
            let mut next_f = || ((next_u32() >> 8) as f32) / ((1u32 << 24) as f32);
            // 均匀网格叠加随机抖动，防止天幕出现大块空白或扎堆重叠
            let gx = (i % 6) as f32 - 2.5;
            let gz = (i / 6) as f32 - 2.5;
            let base_x = gx * 78.0 + (next_f() - 0.5) * 48.0;
            let base_z = gz * 78.0 + (next_f() - 0.5) * 48.0;
            let height_offset = next_f() * 18.0;
            let scale_x = 12.0 + next_f() * 14.0;
            let scale_z = 8.5 + next_f() * 10.5;
            let scale_y = 2.6 + next_f() * 2.2;
            let speed_mult = 0.78 + next_f() * 0.44;
            let seed = next_u32();
            clusters.push(CloudCluster {
                base_x,
                base_z,
                height_offset,
                scale_x,
                scale_y,
                scale_z,
                speed_mult,
                seed,
            });
        }
        Self { clusters }
    }

    //以可建空间的上界定位云层，云团随天气和风向变化。
    pub fn collect_instances(
        &self,
        sim_time: f32,
        focus: Vec3,
        map_ceiling: i32,
        weather: WeatherKind,
        lighting: &DayLighting,
        out: &mut Vec<InstanceRaw>,
    ) {
        let (active_count, wind_speed, size_boost, weather_rgb, base_alpha) = match weather {
            WeatherKind::Sunny => (20usize, 1.55f32, 1.00f32, [1.00, 0.99, 0.97], 0.86f32),
            WeatherKind::Lucky => (18, 1.40, 0.96, [1.04, 0.98, 0.86], 0.82),
            WeatherKind::Cloudy => (32, 1.95, 1.32, [0.85, 0.87, 0.91], 0.92),
            WeatherKind::Foggy => (34, 1.15, 1.48, [0.82, 0.86, 0.90], 0.94),
            WeatherKind::Windy => (26, 1.55 * 6.0, 1.08, [0.95, 0.96, 0.98], 0.84),
            WeatherKind::Rain => (34, 2.85, 1.45, [0.58, 0.63, 0.70], 0.94),
            WeatherKind::RainSunny => (24, 2.30, 1.18, [0.84, 0.88, 0.94], 0.86),
            WeatherKind::Thunderstorm => (34, 4.10, 1.55, [0.36, 0.40, 0.48], 0.96),
            WeatherKind::Snow => (32, 1.85, 1.36, [0.90, 0.93, 0.98], 0.92),
            WeatherKind::SnowSunny => (22, 1.65, 1.15, [0.96, 0.98, 1.00], 0.85),
            WeatherKind::Blizzard => (34, 5.20, 1.52, [0.76, 0.82, 0.90], 0.95),
            WeatherKind::Sandy => (28, 3.80, 1.24, [0.92, 0.82, 0.64], 0.86),
            WeatherKind::Sandstorm => (30, 5.60, 1.38, [0.86, 0.72, 0.50], 0.88),
            WeatherKind::Titanstorm => (34, 5.80, 1.65, [0.34, 0.24, 0.44], 0.98),
        };

        // 结合昼夜光照色温：正午奶白、日出日落染暖金玫瑰色、夜晚银灰深蓝
        let night = lighting.night_factor.clamp(0.0, 1.0);
        let sun = lighting.sun_color;
        let sky = lighting.sky_color;
        let day_tint = [
            (sun[0] * 0.58 + sky[0] * 0.46 + 0.16).clamp(0.28, 1.12),
            (sun[1] * 0.56 + sky[1] * 0.46 + 0.16).clamp(0.28, 1.10),
            (sun[2] * 0.54 + sky[2] * 0.48 + 0.18).clamp(0.32, 1.12),
        ];
        let night_tint = [0.34, 0.40, 0.54];
        let rgb = [
            (day_tint[0] * (1.0 - night) + night_tint[0] * night) * weather_rgb[0],
            (day_tint[1] * (1.0 - night) + night_tint[1] * night) * weather_rgb[1],
            (day_tint[2] * (1.0 - night) + night_tint[2] * night) * weather_rgb[2],
        ];

        const SPAN: f32 = 460.0;
        const HALF: f32 = SPAN * 0.5;
        let alt_drop = match weather {
            WeatherKind::Thunderstorm | WeatherKind::Rain | WeatherKind::Blizzard => -7.0,
            WeatherKind::Cloudy | WeatherKind::Snow => -4.0,
            _ => 0.0,
        };
        let cloud_base_y = map_ceiling as f32 + 58.0 + alt_drop;

        for c in self.clusters.iter().take(active_count) {
            let drift_x = sim_time * wind_speed * c.speed_mult;
            let drift_z = sim_time * wind_speed * 0.24 * c.speed_mult;
            let wx = focus.x + ((c.base_x + drift_x - focus.x + HALF).rem_euclid(SPAN) - HALF);
            let wz = focus.z + ((c.base_z + drift_z - focus.z + HALF).rem_euclid(SPAN) - HALF);
            let wy = cloud_base_y + c.height_offset;

            // 接近天际线外缘平滑淡出，防止云团突然切入视野
            let edge_d = (wx - focus.x).abs().max((wz - focus.z).abs());
            let horizon_fade = ((HALF - edge_d) / 56.0).clamp(0.0, 1.0);
            if horizon_fade <= 0.02 {
                continue;
            }
            let alpha = base_alpha * horizon_fade;
            let sx = c.scale_x * size_boost;
            let sy = c.scale_y * (0.95 + size_boost * 0.15);
            let sz = c.scale_z * size_boost;

            // 5 层经典石炉平底阶梯积云轮廓：宽底盘 + 中央蓬松顶冠 + 左右侧翼云朵 + 顶部小突起
            let s1 = ((c.seed & 15) as f32 / 15.0) - 0.5;
            let s2 = (((c.seed >> 4) & 15) as f32 / 15.0) - 0.5;
            let puffs: [([f32; 3], [f32; 3], f32); 5] = [
                ([0.0, 0.0, 0.0], [sx, sy * 0.62, sz], 0.92),
                ([s1 * sx * 0.18, sy * 0.58, s2 * sz * 0.16], [sx * 0.64, sy * 0.74, sz * 0.66], 1.04),
                ([sx * 0.42, sy * 0.14, sz * 0.14], [sx * 0.52, sy * 0.54, sz * 0.62], 0.97),
                ([-sx * 0.40, sy * 0.10, -sz * 0.16], [sx * 0.54, sy * 0.50, sz * 0.58], 0.96),
                ([-s1 * sx * 0.14, sy * 0.96, s2 * sz * 0.12], [sx * 0.34, sy * 0.46, sz * 0.36], 1.08),
            ];
            for (off, sc, bright) in puffs {
                let pos = Vec3::new(wx + off[0], wy + off[1], wz + off[2]);
                let mat = Mat4::from_translation(pos) * Mat4::from_scale(Vec3::from_array(sc));
                out.push(InstanceRaw {
                    model: mat.to_cols_array_2d(),
                    tint: [
                        (rgb[0] * bright).min(1.15),
                        (rgb[1] * bright).min(1.15),
                        (rgb[2] * bright).min(1.15),
                        alpha,
                    ],
                });
            }
        }
    }
}

// 计算当前天气与昼夜下地表流动云影强度（严格对齐原版 cloudy/rain 的 hide_cloud_shadows）
pub fn ground_cloud_shadow_strength(weather: WeatherKind, night_factor: f32) -> f32 {
    let base = match weather {
        WeatherKind::Sunny => 0.24,
        WeatherKind::Windy => 0.30,
        WeatherKind::Sandstorm => 0.18,
        _ => 0.0,
    };
    base * (1.0 - night_factor.clamp(0.0, 1.0))
}
