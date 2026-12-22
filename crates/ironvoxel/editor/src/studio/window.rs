use super::{Page, Studio};
use crate::{map, tools, view};

use glam::Vec2;
use map::{
    MATERIALS, Project,
    actors::{Motion, Traveler},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use view::View;
use winit::{
    application::ApplicationHandler,
    event::{ElementState, MouseButton, MouseScrollDelta, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

//各地图共用窗口和画笔，区域任务与撤销栈彼此隔离。
struct Editor {
    studio: Option<Studio>,
    project: Project,
    tools: tools::Tools,
    view: Option<View>,
    cursor: Vec2,
    rotating: bool,
    dragging: Option<(usize, Vec2, bool)>,
    last_frame: Option<Instant>,
    material: u8,
    show_stats: bool,
    confirm_close: bool,
    error: Option<String>,
}

impl Editor {
    //把材质、保存状态和常用操作放在原生标题栏。
    fn title(&self, status: &str) {
        if let (Some(view), Some(studio)) = (&self.view, &self.studio) {
            let page = if studio.running() { "游戏" } else { match studio.page { Page::Scene => self.project.level().scene.name.as_str(),
                Page::Files => "工程文件", Page::Models => "模型库" } };
            let changed = if self.project.changed() || studio.files.dirty() { " *" } else { "" };
            view.window.set_title(&format!("IronVoxel  ·  {}  /  {page}{changed}    {status}", studio.game.manifest.title));
            return;
        }
        let level = self.project.level();
        let changed = if self.project.changed() { "*" } else { "" };
        let name = MATERIALS[self.material as usize].0;
        let status = if status.is_empty() { &level.notice } else { status };
        let selected = match self.project.selected {
            Some((map, id)) if map == self.project.active => {
                let body = &level.actors.column::<Traveler>()[&id];
                format!("已选 #{id} · {} 步", body.steps)
            }
            Some((_, id)) => format!("跨图 #{id} · T 迁入"),
            None => String::new(),
        };
        let location = &level.scene.name;
        let p = level.focus.floor().as_ivec3();
        let details = if self.show_stats {
            let stats = level.stream.stats();
            format!(
                "实体 {} · 移动 {} · 休眠区 {} · 驻留 {} · 队列 {} · 释放 {} · 生成 {:.1} ms · 写盘 {} 次 / {:.1} ms",
                level.actors.positions().len(),
                level.actors.column::<Motion>().len(),
                level.regions.sleeping_regions(),
                level.stream.loaded().iter().len(),
                level.stream.pending(),
                stats.released,
                stats.last_load.as_secs_f32() * 1000.0,
                stats.writes,
                stats.last_save.as_secs_f32() * 1000.0
            )
        } else {
            "E 放置或选择 / G 行走 / Tab 切图 / T 迁入 / Del 移除 / F3 统计 / F5 保存".to_owned()
        };
        if let Some(view) = &self.view {
            view.window.set_title(&format!(
                "IronVoxel  •  {location} {changed} ({}, {})    {name}    {selected}    {status}    {details}",
                p.x, p.z
            ));
        }
    }

    //写入失败时保留尚未保存的区域并把具体文件名显示到标题栏。
    fn report(&self, message: &str) {
        eprintln!("{message}");
        self.title(message);
    }

    //记录不可恢复的设备或窗口错误，返回给进程调用方。
    fn fail(&mut self, events: &ActiveEventLoop, message: String) {
        self.error = Some(message);
        events.exit();
    }
}

impl ApplicationHandler for Editor {
    //只有在区域任务或模拟需要继续时才定时唤醒。
    fn new_events(&mut self, events: &ActiveEventLoop, cause: StartCause) {
        if matches!(cause, StartCause::ResumeTimeReached { .. })
            && let Some(view) = &self.view
        {
            events.set_control_flow(ControlFlow::Wait);
            view.window.request_redraw();
        }
    }

    //编辑器等待实际输入，无需在静止时持续绘制。
    fn resumed(&mut self, events: &ActiveEventLoop) {
        events.set_control_flow(ControlFlow::Wait);
        if self.view.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("IronVoxel")
            .with_inner_size(winit::dpi::LogicalSize::new(1280, 800));
        #[cfg(windows)]
        let attrs = winit::platform::windows::WindowAttributesExtWindows::with_clip_children(attrs, true);
        let result =
            events.create_window(attrs).map_err(|e| e.to_string()).and_then(|window| View::new(Arc::new(window)));
        match result {
            Ok(mut view) => {
                if let Err(e) = view.enable_overlay() { self.fail(events, e); return; }
                view.window.request_redraw();
                self.view = Some(view);
                self.title("");
            }
            Err(message) => self.fail(events, message),
        }
    }

    //鼠标直接操作体素，键盘负责选材、平移、撤销和保存。
    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(view) = &mut self.view else { return };
        #[cfg(windows)]
        if let WindowEvent::KeyboardInput { event: key, is_synthetic: false, .. } = &event
            && key.state.is_pressed() && !key.repeat && key.physical_key == PhysicalKey::Code(KeyCode::F6)
            && let Some(studio) = &mut self.studio {
            if let Err(e) = studio.play(&mut self.project) { studio.status = e; }
            view.window.request_redraw();
            return;
        }
        let handled = view.overlay.as_mut().is_some_and(|overlay| overlay.input(&view.window, &event));
        if matches!(event, WindowEvent::MouseInput { state: ElementState::Released, .. } | WindowEvent::Focused(false)) {
            self.dragging = None;
        }
        if matches!(event, WindowEvent::MouseInput { .. } | WindowEvent::KeyboardInput { .. })
            && let Some(studio) = &mut self.studio { studio.close_pending = false; }
        if matches!(event, WindowEvent::MouseInput { .. } | WindowEvent::KeyboardInput { .. }
            | WindowEvent::MouseWheel { .. } | WindowEvent::CursorMoved { .. })
            && (handled || self.studio.as_ref().is_some_and(|s| s.running() || s.page != Page::Scene)) {
            if matches!(event, WindowEvent::MouseInput { state: ElementState::Released, .. }) { self.rotating = false; }
            if let WindowEvent::CursorMoved { position, .. } = event {
                self.cursor = Vec2::new(position.x as f32, position.y as f32);
            }
            return;
        }
        match event {
            WindowEvent::DroppedFile(path) => {
                if let Err(e) = tools::open_document(&path) { self.report(&e); }
                return;
            }
            WindowEvent::CloseRequested => {
                if self.studio.as_mut().is_some_and(|s| !s.can_close()) {
                    view.window.request_redraw();
                    return;
                }
                if self.project.playing() { self.project.toggle_play().expect("停止试运行直接还原原场景"); }
                if self.confirm_close {
                    events.exit();
                } else if let Err(e) = self.project.save() {
                    self.confirm_close = true;
                    self.report(&format!("关闭保存失败 {e}，再次关闭将放弃未保存的修改"));
                } else {
                    events.exit();
                }
                return;
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let seconds = self.last_frame.map_or(0.0, |t| now.duration_since(t).as_secs_f32());
                events.set_control_flow(ControlFlow::Wait);
                self.last_frame = None;
                let mut scene = true;
                let adapter = if self.show_stats { view.adapter().to_owned() } else { String::new() };
                if let Some(overlay) = &mut view.overlay {
                    overlay.layout(&view.window, |ctx| {
                        if let Some(studio) = &mut self.studio {
                            #[cfg(windows)]
                            if studio.running() {
                                studio.playback(ctx, &view.window);
                                scene = false;
                                return;
                            }
                            studio.draw(ctx, &mut self.project, &mut self.tools);
                            scene = studio.page == Page::Scene;
                        }
                        if scene {
                            self.tools.draw(ctx, &mut self.project, &mut self.material, &mut self.show_stats);
                            if self.show_stats {
                                view.monitor.panel(ctx, &mut self.show_stats, self.project.level(), &self.project.path, &adapter);
                            }
                        }
                    });
                }
                if self.studio.as_ref().is_some_and(|s| s.task.is_some() || s.running()) {
                    events.set_control_flow(ControlFlow::wait_duration(Duration::from_millis(150)));
                }
                view.monitor.mode(scene && self.show_stats, self.project.playing());
                let result = if scene {
                    let update = view.monitor.active.then(Instant::now);
                    match self.project.update(seconds) {
                        Ok(true) => {
                            self.last_frame = Some(now);
                            events.set_control_flow(ControlFlow::WaitUntil(now + Duration::from_millis(16)));
                        }
                        Ok(false) => {}
                        Err(e) => { self.report(&e); return; }
                    }
                    if let Some(update) = update { view.monitor.update(now, update, self.project.level()); }
                    if view.monitor.active || self.project.playing() && !self.project.paused {
                        self.last_frame = Some(now);
                        view.window.request_redraw();
                    }
                    let selected = self.project.local_selection();
                    view.draw(self.project.level_mut(), selected)
                } else {
                    self.rotating = false;
                    self.dragging = None;
                    view.draw_panels()
                };
                match result {
                    Ok(()) => self.title(""),
                    Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                        let size = view.window.inner_size();
                        view.resize(size.width, size.height);
                        view.window.request_redraw();
                    }
                    Err(e) => self.fail(events, format!("画面提交失败 {e}")),
                }
                return;
            }
            WindowEvent::Resized(size) => {
                view.resize(size.width, size.height);
                view.window.request_redraw();
                return;
            }
            WindowEvent::Focused(false) => {
                self.rotating = false;
                return;
            }
            WindowEvent::CursorMoved { position, .. } => {
                let next = Vec2::new(position.x as f32, position.y as f32);
                let delta = next - self.cursor;
                self.cursor = next;
                if self.rotating {
                    View::orbit(self.project.level_mut(), delta);
                } else if let Some((i, first, moved)) = self.dragging && self.tools.objects() && self.project.level().objects.selected == Some(i) {
                    if !moved && next.distance_squared(first) < 9.0 { return; }
                    if let Some(p) = view.pick(self.project.level(), next, false, false) {
                        let level = self.project.level_mut();
                        if !moved { level.objects.remember(i); self.dragging = Some((i, first, true)); }
                        let item = &mut level.objects.items[i];
                        item.at = p.as_dvec3() + glam::DVec3::new(0.5, 1.0, 0.5);
                        item.velocity = 0.0;
                        level.dirty = true;
                    }
                } else {
                    return;
                }
            }
            WindowEvent::MouseWheel { delta, .. } => View::zoom(
                self.project.level_mut(),
                match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 55.0,
                },
            ),
            WindowEvent::MouseInput { state, button: MouseButton::Middle, .. } => {
                self.rotating = state.is_pressed();
                return;
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: button @ (MouseButton::Left | MouseButton::Right),
                ..
            } => {
                let place = button == MouseButton::Right;
                if self.tools.objects() {
                    let selected = if place { None } else { view.pick_object(self.project.level(), self.cursor) };
                    self.project.level_mut().objects.selected = selected;
                    self.dragging = selected.map(|i| (i, self.cursor, false));
                } else if let Some(at) = view.pick(self.project.level(), self.cursor, place, false) {
                    self.project.level_mut().paint(at, if place { self.material } else { 0 });
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                self.dragging = None;
                let PhysicalKey::Code(key) = event.physical_key else { return };
                self.project.level_mut().notice.clear();
                match key {
                    KeyCode::Digit1 => self.material = 1,
                    KeyCode::Digit2 => self.material = 2,
                    KeyCode::Digit3 => self.material = 3,
                    KeyCode::Digit4 => self.material = 4,
                    KeyCode::Digit5 => self.material = 5,
                    KeyCode::Digit6 => self.material = 6,
                    KeyCode::PageUp | KeyCode::PageDown => {
                        let level = self.project.level_mut();
                        let sign = if key == KeyCode::PageUp { 1.0 } else { -1.0 };
                        level.pan(glam::Vec3::Y * (sign * level.distance * 0.12));
                    }
                    KeyCode::KeyA | KeyCode::KeyD | KeyCode::KeyW | KeyCode::KeyS => {
                        let dir = match key {
                            KeyCode::KeyA => Vec2::X,
                            KeyCode::KeyD => -Vec2::X,
                            KeyCode::KeyW => Vec2::Y,
                            _ => -Vec2::Y,
                        };
                        let delta = view.pan(self.project.level(), dir * 30.0);
                        self.project.level_mut().pan(delta);
                    }
                    KeyCode::KeyZ => self.tools.undo(self.project.level_mut()),
                    KeyCode::KeyR if self.tools.objects() && !event.repeat => self.project.level_mut().rotate_object(),
                    KeyCode::Escape if self.tools.objects() => self.project.level_mut().objects.selected = None,
                    KeyCode::Delete if self.tools.objects() && !event.repeat => {
                        self.project.level_mut().objects.remove();
                        self.project.level_mut().dirty = true;
                    }
                    KeyCode::F7 if !event.repeat => self.tools.toggle_play(&mut self.project, &mut self.show_stats),
                    KeyCode::Tab if !event.repeat => self.project.switch(),
                    KeyCode::Escape => self.project.selected = None,
                    KeyCode::Delete if !event.repeat => {
                        if let Err(e) = self.project.remove() {
                            self.project.level_mut().notice = e;
                        }
                    }
                    KeyCode::KeyE | KeyCode::KeyG | KeyCode::KeyT if !event.repeat => {
                        let hit = view.pick(self.project.level(), self.cursor, false, key == KeyCode::KeyE);
                        let result = match hit.map(|p| p + glam::IVec3::Y) {
                            None => Err("请将鼠标移到地面上".into()),
                            Some(p) if key == KeyCode::KeyE => self.project.place(p),
                            Some(p) if key == KeyCode::KeyG => self.project.go(p),
                            Some(p) => self.project.transfer(p),
                        };
                        if let Err(e) = result {
                            self.project.level_mut().notice = e;
                        }
                    }
                    KeyCode::F3 if !event.repeat => self.show_stats = !self.show_stats,
                    KeyCode::F5 if !event.repeat && !self.project.playing() => {
                        self.confirm_close = false;
                        match self.project.save() {
                            Ok(()) => self.title("已保存"),
                            Err(e) => self.report(&format!("保存失败 {e}")),
                        }
                        return;
                    }
                    _ => return,
                }
            }
            _ => return,
        }
        self.confirm_close = false;
        self.title("");
        self.view.as_ref().unwrap().window.request_redraw();
    }
}

//直接打开场景时只显示场景工具，工程模式另有资源和构建工具。
pub(super) fn run(mut project: Project, studio: Option<Studio>) -> Result<(), String> {
    project.paused = true;
    let mut editor = Editor {
        studio,
        project,
        tools: tools::Tools::default(),
        view: None,
        cursor: Vec2::ZERO,
        rotating: false,
        dragging: None,
        last_frame: None,
        material: 1,
        show_stats: false,
        confirm_close: false,
        error: None,
    };
    ironvoxel_render::run(&mut editor).map_err(|e| format!("窗口事件循环失败 {e:?}"))?;
    match editor.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}
