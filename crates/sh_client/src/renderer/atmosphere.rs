use std::time::Instant;

use glam::Vec4;
use sh_sim::{GameWorld, WeatherKind};

//只在当前场景中保存视野和天气的显示进度，换图时直接采用新地图的状态。
#[derive(Default)]
pub(super) struct Atmosphere {
    revision: Option<(u8, u64)>,
    step: f32,
    fading: std::ops::Range<usize>,
    words: Vec<[u32; 2]>,
    levels: Vec<[u8; 2]>,
    changed_at: Option<Instant>,
    weather: Option<(Instant, Vec4)>,
}

impl Atmosphere {
    //视野变化时才展开位图。红、绿通道分别存放变化前和目标亮度，帧间由显卡插值。
    pub(super) fn sight(&mut self, world: &GameWorld, queue: &wgpu::Queue, texture: &wgpu::Texture) -> (f32, f32) {
        let Some(revision) = world.terrain_sight_revision() else {
            if self.revision.take().is_some() {
                self.words.clear();
                self.levels.clear();
                self.fading = 0..0;
                self.changed_at = None;
            }
            return (0.0, 1.0);
        };
        let now = Instant::now();
        let t = self.changed_at.map_or(1.0, |start| ((now - start).as_secs_f32() / 0.72).min(1.0));
        let blend = t * (2.0 - t);
        if self.revision == Some(revision) { return (self.step, blend); }
        self.revision = Some(revision);
        let (mut rows, step, stride) = world.sync_terrain_sight(&mut self.words);
        self.step = step as f32;
        if rows.is_empty() { return (self.step, blend); }

        let width = (world.terrain.size_x() as u32).div_ceil(step);
        let height = (world.terrain.size_z() as u32).div_ceil(step);
        let first = self.levels.is_empty();
        self.levels.resize((width * height) as usize, [0; 2]);
        //全图共用渐变进度。重置进度前也要结清上次仍在渐变的行，避免旧区域闪回。
        if !self.fading.is_empty() {
            rows.start = rows.start.min(self.fading.start);
            rows.end = rows.end.max(self.fading.end);
        }
        self.fading = 0..0;
        let levels = &mut self.levels[rows.start * width as usize..rows.end * width as usize];
        for (y, row) in rows.clone().zip(levels.chunks_exact_mut(width as usize)) {
            let words = &self.words[y * stride..];
            let mut fading = false;
            for (x, pair) in row.iter_mut().enumerate() {
                let [visible, known] = words[x / 32];
                let bit = 1 << (x % 32);
                let target = if visible & bit != 0 { 255 } else if known & bit != 0 { 148 } else { 0 };
                //再度刷新时从当前画面续接，快速移动和加速游戏都不会跳到上次目标。
                let old = f32::from(pair[0]);
                let current = old + (f32::from(pair[1]) - old) * blend;
                *pair = [if first { target } else { current.round() as u8 }, target];
                fading |= pair[0] != target;
            }
            if fading {
                if self.fading.is_empty() { self.fading.start = y; }
                self.fading.end = y + 1;
            }
        }
        self.changed_at = Some(now);
        let mut region = texture.as_image_copy();
        region.origin.y = rows.start as u32;
        sh_assets::profile::count("client.renderer.field_view_texture_upload_lines", rows.len());
        queue.write_texture(
            region, bytemuck::cast_slice(levels),
            wgpu::TexelCopyBufferLayout { bytes_per_row: Some(width * 2), ..Default::default() },
            wgpu::Extent3d { width, height: rows.len() as u32, depth_or_array_layers: 1 },
        );
        (step as f32, 0.0)
    }

    //天光、雾浓度、日晕和云影同步过渡，不改变天气判定和实际视野。
    pub(super) fn weather(&mut self, weather: WeatherKind, night: f32) -> [f32; 4] {
        use WeatherKind::*;
        let density = match weather {
            Foggy => 0.011,
            Blizzard | Sandstorm | Titanstorm => 0.0085,
            Rain | Thunderstorm | Snow | Sandy => 0.004,
            _ => 0.0012,
        };
        let sun = match weather {
            Sunny | Lucky | Windy => 1.0,
            RainSunny | SnowSunny | Cloudy => 0.55,
            _ => 0.12,
        };
        let clouds = crate::clouds::ground_cloud_shadow_strength(weather, night);
        let target = Vec4::new(weather.light_intensity_mult(), density, sun, clouds);
        let now = Instant::now();
        let value = self.weather.map_or(target, |(prev, value)| {
            value.lerp(target, 1.0 - (-0.86 * (now - prev).as_secs_f32()).exp())
        });
        self.weather = Some((now, value));
        value.to_array()
    }
}
