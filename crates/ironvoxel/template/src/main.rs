use glam::{IVec3, Vec2};
use ironvoxel_editor::{map::{Project, actors::{Motion, Traveler}}, view::View};
use std::{path::PathBuf, sync::Arc, time::{Duration, Instant}};
use winit::{application::ApplicationHandler, event::{ElementState, MouseButton, MouseScrollDelta, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow}, keyboard::{KeyCode, PhysicalKey}, window::{Window, WindowId}};

//本局只控制玩家亲自放置的实体，不改写编辑器创作的初始场景。
struct Game {
    world: Project,
    view: Option<View>,
    cursor: Vec2,
    last: Instant,
    message: String,
    error: Option<String>,
}

impl Game {
    //计分规则来自工程扩展，程序只显示当前进度。
    fn progress(&self) -> i64 {
        self.world.local_selection().and_then(|id|
            self.world.level().actors.column::<Traveler>().get(&id)?.fields.0.get("trail:visits").copied()
        ).unwrap_or(0)
    }

    //首次点击出发，后续点击改派路线。等待当前一段走完才接受下一目标。
    fn choose(&mut self) -> Result<(), String> {
        if self.progress() >= 5 { return Ok(()); }
        let level = self.world.level();
        let pos = self.view.as_ref().unwrap().pick(level, self.cursor, false, false)
            .ok_or("请选择已加载地面")? + IVec3::Y;
        if let Some(id) = self.world.local_selection() {
            if level.actors.column::<Motion>().contains_key(&id) { return Err("正在赶路".into()); }
            if level.actors.positions()[&id].as_dvec3().distance_squared(pos.as_dvec3()) < 64.0 {
                return Err("请选择至少八格以外的目的地".into());
            }
            self.world.go(pos)?;
        } else {
            if level.at(pos).is_some() { return Err("请点击空地".into()); }
            self.world.place(pos)?;
            let id = self.world.local_selection().unwrap();
            let actor = self.world.level_mut().actors.get_mut::<Traveler>(id).unwrap();
            actor.lamp = 14.0;
            actor.tint = [1.0, 0.67, 0.32];
        }
        self.world.level_mut().notice.clear();
        Ok(())
    }
}

impl ApplicationHandler for Game {
    //没有待执行的移动或区域请求时休眠。
    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. }) && let Some(view) = &self.view {
            view.window.request_redraw();
        }
    }

    //运行窗口不装载编辑器工具面板。
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.view.is_some() { return; }
        let attrs = Window::default_attributes().with_title("提灯小径");
        #[cfg(windows)]
        let attrs = match ironvoxel_render::play::client(attrs) {
            Ok(attrs) => attrs,
            Err(e) => { self.error = Some(e); events.exit(); return; }
        };
        match events.create_window(attrs).map_err(|e| e.to_string()).and_then(|win| View::new(Arc::new(win))) {
            Ok(view) => { view.window.request_redraw(); self.view = Some(view); }
            Err(e) => { self.error = Some(e); events.exit(); }
        }
    }

    //视口拾取和行走都直接使用载入的世界。
    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(view) = &mut self.view else { return };
        match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => { events.exit(); return; }
            WindowEvent::Resized(s) => view.resize(s.width, s.height),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Vec2::new(position.x as f32, position.y as f32);
                return;
            }
            WindowEvent::MouseInput { button: MouseButton::Left, state: ElementState::Pressed, .. } => {
                self.message = match self.choose() { Ok(()) => String::new(), Err(e) => e };
            }
            WindowEvent::MouseWheel { delta, .. } => View::zoom(self.world.level_mut(), match delta {
                MouseScrollDelta::LineDelta(_, y) => y, MouseScrollDelta::PixelDelta(p) => p.y as f32 / 60.0,
            }),
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                let dir = match event.physical_key {
                    PhysicalKey::Code(KeyCode::KeyW) => Vec2::Y,
                    PhysicalKey::Code(KeyCode::KeyS) => -Vec2::Y,
                    PhysicalKey::Code(KeyCode::KeyA) => Vec2::X,
                    PhysicalKey::Code(KeyCode::KeyD) => -Vec2::X,
                    PhysicalKey::Code(KeyCode::KeyR) => {
                        if self.world.local_selection().is_some() && let Err(e) = self.world.remove() { self.message = e; }
                        Vec2::ZERO
                    }
                    _ => return,
                };
                let delta = view.pan(self.world.level(), dir * 30.0);
                self.world.level_mut().pan(delta);
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = (now - self.last).as_secs_f32().min(0.1);
                self.last = now;
                let moving = match self.world.update(dt) {
                    Ok(moving) => moving,
                    Err(e) => { self.error = Some(e); events.exit(); return; }
                };
                let selected = self.world.local_selection();
                let count = self.progress();
                let view = self.view.as_mut().unwrap();
                let prompt = if count >= 5 { "夜行完成！按 R 再来一局" }
                    else if selected.is_none() { "左键选择出发地" } else { "点选八格外的地面" };
                view.window.set_title(&format!("提灯小径   {count}/5   {prompt}   {}  {}", self.message, self.world.level().notice));
                if let Err(e) = view.draw(self.world.level_mut(), selected) {
                    self.error = Some(e.to_string());
                    events.exit();
                }
                events.set_control_flow(if moving { ControlFlow::wait_duration(Duration::from_millis(16)) } else { ControlFlow::Wait });
                return;
            }
            _ => return,
        }
        self.view.as_ref().unwrap().window.request_redraw();
    }
}

//从解压目录或开发工作区寻找场景，macOS 应用与外部资源共享上级目录。
fn main() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let folder = exe.ancestors().take(5).find(|p| p.join("world.mods").is_dir()).map(PathBuf::from)
        .unwrap_or(std::env::current_dir().map_err(|e| e.to_string())?);
    let mut world = Project::open(&folder.join("world.ivworld"))?;
    world.level_mut().scene.sun = 0.38;
    let mut game = Game { world, view: None, cursor: Vec2::ZERO, last: Instant::now(), message: String::new(), error: None };
    ironvoxel_render::run(&mut game).map_err(|e| format!("{e:?}"))?;
    if let Some(e) = game.error { return Err(e); }
    Ok(())
}
