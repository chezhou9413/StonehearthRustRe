use glam::{IVec3, Vec2, Vec3};
use sh_sim::{GameWorld, WeatherKind};

use crate::camera::OrbitCamera;
use super::{ParticleSystem, emission::VIEW_RADIUS};

//同一场降水复用发射轨道，阵风按游戏时间独立计时。
#[derive(Default)]
pub(super) struct WeatherEffects {
    precipitation: Option<usize>,
    gust_wait: f32,
    sandstorm_dir: Option<Vec3>,
}

impl ParticleSystem {
    //雨雪挂在镜头附近，已经发射的粒子留在世界坐标内，天气切换时可自然消散。
    pub(super) fn sync_weather(&mut self, world: &GameWorld, camera: &OrbitCamera, dt: f32, hide_weather: bool) {
        let weather = if hide_weather { WeatherKind::Sunny } else { world.weather };
        let rain = match weather {
            WeatherKind::Rain | WeatherKind::RainSunny => Some(0),
            WeatherKind::Thunderstorm => Some(1),
            WeatherKind::Snow | WeatherKind::SnowSunny => Some(2),
            WeatherKind::Blizzard => Some(3),
            _ => None,
        };
        let eye = camera.eye_position();
        if rain != self.weather.precipitation {
            self.active_emitters.retain(|em| em.camera_offset.is_none());
            if let Some(i) = rain {
                let start = self.active_emitters.len();
                self.effects.weather[i].attach(&mut self.active_emitters, eye, 0.0, true);
                for em in &mut self.active_emitters[start..] { em.camera_offset = Some(em.origin - eye); }
            }
            self.weather.precipitation = rain;
        }
        let storm = (weather == WeatherKind::Sandstorm)
            .then_some(world.weather_events.sandstorm.as_ref())
            .flatten();
        let storm_dir = storm.map(|s| s.direction);
        if storm_dir != self.weather.sandstorm_dir {
            self.active_emitters.retain(|em| em.sand_index.is_none());
            self.weather.sandstorm_dir = storm_dir;
        }
        let mut attached = 0u32;
        self.active_emitters.retain_mut(|em| {
            if let Some(offset) = em.camera_offset { em.origin = eye + offset; }
            let Some(i) = em.sand_index else { return true; };
            let Some(point) = storm.and_then(|s| s.fronts[i]) else { return false; };
            em.origin = point;
            attached |= 1 << i;
            true
        });
        if let Some(storm) = storm {
            let yaw = (-storm.direction.x).atan2(-storm.direction.z);
            for (i, point) in storm.fronts.iter().enumerate() {
                let Some(point) = point else { continue; };
                if attached & (1 << i) != 0 { continue; }
                let start = self.active_emitters.len();
                self.effects.sandstorm.attach(&mut self.active_emitters, *point, yaw, true);
                for em in &mut self.active_emitters[start..] { em.sand_index = Some(i); }
            }
        }
        if weather == WeatherKind::Windy {
            if !world.paused && dt > 0.0 {
                self.weather.gust_wait -= dt;
                //镜头对着山壁时也要等到下一次阵风，避免每帧搜索空地。
                if self.weather.gust_wait <= 0.0 {
                    self.weather.gust_wait = (4.0 + 4.0 * self.rand_f32()) * sh_sim::calendar::SIM_SECONDS_PER_HOUR / 60.0;
                    self.try_gust(world, camera);
                }
            }
        } else if self.weather.gust_wait > 0.0 {
            self.weather.gust_wait = 0.0;
            self.active_emitters.retain(|em| !em.gust);
        }
    }

    //先决定阵风种类，再从屏幕内抽三个朝上的无遮挡地面候选。
    fn try_gust(&mut self, world: &GameWorld, camera: &OrbitCamera) {
        let i = usize::from(self.rand_f32() >= 0.5);
        let size = [IVec3::new(6, 5, 6), IVec3::new(5, 4, 30)][i];
        let screen = Vec2::new(1080.0 * camera.aspect, 1080.0);
        let margin = Vec2::splat(100.0).min(screen * 0.25);
        let range = camera.far.min(VIEW_RADIUS);
        for _ in 0..3 {
            let sample = Vec2::new(self.rand_f32(), self.rand_f32());
            let cursor = margin + (screen - margin * 2.0) * sample;
            let (eye, ray) = camera.screen_ray(cursor, screen);
            let Some(hit) = world.terrain.raycast(eye, ray, range) else { continue; };
            if hit.normal != IVec3::Y { continue; }
            let p = hit.cell;
            let max = p + size - IVec3::ONE;
            if !world.terrain.in_bounds(p.x, p.y + 1, p.z)
                || !world.terrain.in_bounds(max.x, max.y, max.z)
            {
                continue;
            }
            let free = (0..size.z).all(|z| (0..size.x).all(|x| (1..size.y).all(|y| {
                !world.terrain.is_solid_support(p.x + x, p.y + y, p.z + z)
            })));
            if free {
                let start = self.active_emitters.len();
                self.effects.wind[i].attach(&mut self.active_emitters, p.as_vec3(), 0.0, false);
                for em in &mut self.active_emitters[start..] { em.gust = true; }
                return;
            }
        }
    }
}
