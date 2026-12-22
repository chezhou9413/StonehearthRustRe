mod actors;
mod objects;
mod performance;
mod overlay;
pub use overlay::Overlay;

use crate::map::{Level, actors::Traveler};
use glam::{Mat4, Vec2, Vec3};
use ironvoxel::{ecs::EntityId, stream::REGION_SIZE};
use ironvoxel_render::{
    Effects,
    camera::{build_snapped_light_vp, screen_ray},
    display::Display,
    scene::{DrawList, FrameUniforms, Scene, SceneOptions},
    terrain::PagedTerrain,
};
use std::sync::Arc;
use winit::window::Window;

//编辑视图只在相机、窗口或地图变化时重绘。
pub struct View {
    pub window: Arc<Window>,
    pub overlay: Option<Overlay>,
    pub(crate) monitor: performance::Monitor,
    colors: [[f32; 3]; 7],
    display: Display,
    scene: Scene,
    options: SceneOptions,
    terrain: PagedTerrain,
    actors: actors::Models,
    objects: objects::Models,
}

impl View {
    //编辑器使用引擎自带的着色器，不挂载游戏目录。
    pub fn new(window: Arc<Window>) -> Result<Self, String> {
        let display = Display::new(window.clone()).map_err(|e| format!("图形设备初始化失败 {e:?}"))?;
        let options = SceneOptions {
            size: [display.config.width, display.config.height],
            shadow_size: 2048,
            effects: Effects {
                ssao: true,
                bloom: false,
                smaa: false,
                sharpness: 0.2,
                volume: false,
                reflections: false,
                mirror: false,
            },
        };
        let scene =
            Scene::new(&display.device, &display.queue, display.config.format, options, REGION_SIZE as usize, None)?;
        Ok(Self {
            window,
            overlay: None,
            monitor: Default::default(),
            colors: [[0.0; 3]; 7],
            actors: actors::Models::new(&display.device),
            objects: objects::Models::default(),
            display,
            scene,
            options,
            terrain: PagedTerrain::default(),
        })
    }

    //纯游戏窗口可以省略编辑面板和中文字库。
    pub fn enable_overlay(&mut self) -> Result<(), String> {
        self.overlay = Some(Overlay::new(&self.window, &self.display)?);
        Ok(())
    }

    //性能面板展示实际提交命令的适配器。
    pub(crate) fn adapter(&self) -> &str { &self.display.gpu_name }

    //同步窗口、交换链与离屏附件的实际像素尺寸。
    pub fn resize(&mut self, width: u32, height: u32) {
        self.options.size = [width, height];
        if width == 0 || height == 0 {
            return;
        }
        let display = &mut self.display;
        display.config.width = width;
        display.config.height = height;
        display.surface.configure(&display.device, &display.config);
        self.scene.resize(&display.device, self.options);
    }

    //围绕当前焦点转动，限制俯仰以避免视线和上方向共线。
    pub fn orbit(map: &mut Level, delta: Vec2) {
        map.yaw -= delta.x * 0.009;
        map.pitch = (map.pitch + delta.y * 0.009).clamp(0.06, 1.55);
    }

    //沿相机水平方向移动焦点，缩放后保持相同的屏幕拖动速度。
    pub fn pan(&self, map: &Level, delta: Vec2) -> Vec3 {
        let right = Vec3::new(map.yaw.cos(), 0.0, -map.yaw.sin());
        (right.cross(Vec3::Y) * -delta.y - right * delta.x) * map.distance / self.options.size[1].max(1) as f32
    }

    //滚轮按当前观察距离等比缩放。
    pub fn zoom(map: &mut Level, steps: f32) {
        map.distance = (map.distance * 0.86_f32.powf(steps)).clamp(3.0, 235.0);
    }

    //拾取和渲染共用视图投影，适配窗口缩放。
    fn camera(&self, map: &Level) -> (Vec3, Mat4, Mat4) {
        let target = map.target();
        let [w, h] = self.options.size;
        let offset = Vec3::new(map.yaw.sin() * map.pitch.cos(), map.pitch.sin(), map.yaw.cos() * map.pitch.cos());
        let eye = target + offset * map.distance;
        let projection = Mat4::perspective_rh(0.9, w as f32 / h as f32, 0.1, 540.0);
        (eye, projection, projection * Mat4::look_at_rh(eye, target, Vec3::Y))
    }

    //选择可见表面，建造时沿命中面的法线向外移动一格。
    pub fn pick(&self, map: &Level, pixel: Vec2, place: bool, select_actor: bool) -> Option<glam::IVec3> {
        if self.options.size.contains(&0) {
            return None;
        }
        let size = Vec2::from_array(self.options.size.map(|s| s as f32));
        let (from, dir) = screen_ray(self.camera(map).2, pixel, size);
        let anchor = map.anchor();
        let mut actor = None;
        let hit = ironvoxel::trace_cells(from, dir, 540.0, |cell| {
            let p = anchor + cell;
            if select_actor {
                actor = [p, p - glam::IVec3::Y].into_iter().find(|&p| map.at(p).is_some());
            }
            actor.is_some() || map.stream.loaded().cell(p).is_some_and(|v| v != 0)
        })?;
        if let Some(p) = actor {
            return Some(p - glam::IVec3::Y);
        }
        Some(anchor + hit.cell + if place { hit.normal } else { glam::IVec3::ZERO })
    }

    //浏览模型或工程文件时停止地图绘制，只提交当前页所需的命令。
    pub(crate) fn draw_panels(&mut self) -> Result<(), wgpu::SurfaceError> {
        if self.options.size.contains(&0) { return Ok(()); }
        let display = &self.display;
        let frame = display.surface.get_current_texture()?;
        let target = frame.texture.create_view(&Default::default());
        let mut encoder = display.device.create_command_encoder(&Default::default());
        if let Some(overlay) = &mut self.overlay { overlay.paint(display, &mut encoder, &target); }
        display.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        frame.present();
        Ok(())
    }

    //把地图变化交给共享的区块缓存，主视图与日照使用同一批网格。
    pub fn draw(&mut self, map: &mut Level, selected: Option<EntityId>) -> Result<(), wgpu::SurfaceError> {
        if self.options.size.contains(&0) {
            return Ok(());
        }
        let (eye, projection, vp) = self.camera(map);
        let display = &self.display;
        let render_start = self.monitor.active.then(std::time::Instant::now);
        let output = display.surface.get_current_texture()?;
        let acquire = render_start.map(performance::elapsed);
        let output_view = output.texture.create_view(&Default::default());
        let (device, queue) = (&display.device, &display.queue);
        let sun = Vec3::new(-0.42, 0.85, 0.31).normalize();
        let light_vp = build_snapped_light_vp(map.target(), sun, map.distance.max(40.0), self.options.shadow_size);
        let anchor = map.anchor();
        if self.colors != map.scene.colors {
            self.colors = map.scene.colors;
            self.terrain = PagedTerrain::default();
        }
        let terrain = self.monitor.active.then(std::time::Instant::now);
        self.terrain.sync(device, queue, &mut map.stream, anchor, eye, vp, Some(light_vp), 0, |n| self.colors[n as usize]);
        if self.terrain.has_pending() { self.window.request_redraw(); }
        if let Some(t) = terrain { self.monitor.terrain(performance::elapsed(t), self.terrain.detail_counts()); }
        let mut instances = Vec::with_capacity(map.stream.loaded().iter().len());
        let mut shadows = Vec::new();
        let mut draws = self.terrain.draws(anchor, &mut instances, &mut shadows);
        let start = draws.len();
        self.actors.append(map, selected, &mut instances, &mut draws);
        self.objects.sync(device, map);
        self.objects.append(map, &mut instances, &mut draws);
        shadows.extend(draws[start..].iter().map(|d| ironvoxel_render::InstancedDraw::new(d.mesh, d.instances.clone())));
        let depth = map.is_depth();
        let sky = if depth { Vec3::new(0.34, 0.66, 0.78) } else { Vec3::new(0.47, 0.68, 0.93) };
        let mut frame = FrameUniforms {
            light_view_proj: light_vp.to_cols_array_2d(),
            sun_dir: sun.extend(1.0).to_array(),
            sun_color: (Vec3::new(1.0, 0.9, 0.78) * map.scene.sun).extend(1.0).to_array(),
            point_light_meta: [0.0, 1.0, 0.0, 0.0],
            sky_color: sky.extend(16.0).to_array(),
            ground_color: if depth { [0.029, 0.064, 0.13, 0.0] } else { [0.35, 0.30, 0.23, 0.0] },
            weather_extra: [0.0, 0.0, 0.0, 1.0],
            fog_params: if depth { [190.0, 360.0, 0.0, 0.0] } else { [240.0, 500.0, 0.0, 0.0] },
            fog_top: 12.0 - anchor.y as f32,
            fog_depth: 180.0,
            fog_extinction: if depth { 0.008 } else { 0.0 },
            terrain_size: [REGION_SIZE as u32; 2],
            static_instances: instances.len() as u32,
            ..FrameUniforms::camera(vp, projection, eye, -1.0)
        };
        let lights = map.actors.column::<Traveler>().iter().filter(|(_, actor)| actor.lamp > 0.0)
            .filter_map(|(&id, actor)| {
                let pos = (map.actors.positions()[&id].as_dvec3() - anchor.as_dvec3()).as_vec3() + Vec3::new(0.5, 1.8, 0.5);
                (pos.distance_squared(eye) < 540.0f32.powi(2)).then_some((pos.extend(actor.lamp).to_array(),
                    Vec3::from_array(actor.tint).extend(2.8).to_array()))
            });
        frame.point_sources(lights, vp, projection, 0.1, self.options.size);
        self.scene.upload(device, queue, &frame, &instances);
        let mut encoder = device.create_command_encoder(&Default::default());
        if self.monitor.active { self.monitor.begin(device, queue, &mut encoder, &draws, shadows.len()); }
        self.scene.draw(
            &mut encoder,
            DrawList {
                main: &draws,
                shadow: Some(&shadows),
                water: &[],
                overlays: &[],
                view_proj: vp,
                sky: sky.to_array(),
                mirror_height: -1.0,
                volume: false,
                reflection_source: false,
            },
            |_, _| {},
            |_, _| {},
        );
        self.scene.post.draw(queue, &mut encoder, &output_view, self.options.effects, projection, self.options.size);
        if self.monitor.active { self.monitor.end(&mut encoder); }
        if let Some(overlay) = &mut self.overlay { overlay.paint(display, &mut encoder, &output_view); }
        queue.submit([encoder.finish()]);
        if let Some(t) = render_start { self.monitor.submit(t, acquire.unwrap()); }
        self.window.pre_present_notify();
        output.present();
        Ok(())
    }
}
