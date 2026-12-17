use glam::Vec3;
use serde_json::Value;
use sh_assets::cubemitter::{RgbCurvePoint, ScalarCurve, eval_rgb_curve, parse_scalar, rgb_points};
use super::{ParticleSystem, tracks::Light};

//净化灯光有独立的寿命，效果结束时间可以早于光源曲线的终点。
pub(super) struct Flash {
    offset: Vec3,
    duration: f32,
    end: f32,
    radius: ScalarCurve,
    intensity: ScalarCurve,
    colors: [Vec<RgbCurvePoint>; 2],
}

impl Flash {
    //原版战锣和巨弩都从两条颜色曲线之间取样。
    pub(super) fn read(light: &Value, track: &Value, offset: Vec3) -> Option<Self> {
        let colors = &light["color"]["over_lifetime"]["values"];
        let duration = light["duration"].as_f64()? as f32 / 1000.0;
        let end = track["end_time"].as_f64()? as f32 / 1000.0;
        if duration <= 0.0 || end <= 0.0 { return None; }
        Some(Self {
            offset, duration, end,
            radius: parse_scalar(light["radius"].get("over_lifetime")?),
            intensity: parse_scalar(light["intensity"].get("over_lifetime")?),
            colors: [rgb_points(&colors[0])?, rgb_points(&colors[1])?],
        })
    }
}

//每件正在转换的家具只抽一次颜色比例，避免每帧闪烁。
#[derive(Clone, Copy)]
pub(super) struct Active {
    pos: Vec3,
    elapsed: f32,
    mix: f32,
}

impl Active {
    //光源锚点固定在原位置，切换家具后继续淡出。
    pub(super) fn new(pos: Vec3, mix: f32) -> Self {
        Self { pos, elapsed: 0.0, mix }
    }
}

impl ParticleSystem {
    //与粒子使用同一模拟时间，暂停时光色和范围一起保持不动。
    pub(super) fn step_relic_lights(&mut self, dt: f32) {
        for (slot, tracks) in self.relic_flashes.iter_mut().zip(&self.effects.relic) {
            let Some(active) = slot else { continue };
            let Some(light) = &tracks.relic_light else { *slot = None; continue };
            active.elapsed += dt;
            if active.elapsed >= light.end { *slot = None; continue; }
            let t = active.elapsed / light.duration;
            let radius = light.radius.sample(t, active.mix);
            let intensity = light.intensity.sample(t, active.mix);
            if radius <= 0.0 || intensity <= 0.0 { continue; }
            let [a, b] = light.colors.each_ref().map(|points| Vec3::from_array(eval_rgb_curve(points, t)));
            self.effect_lights.push(Light::fixed(active.pos + light.offset, radius,
                a.lerp(b, active.mix).extend(intensity).to_array()));
        }
    }
}
