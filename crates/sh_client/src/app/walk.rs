mod gamepad;
mod chase;
mod hud;
mod orbital;
mod interaction;
mod movement;
mod plants;
mod riding;

use glam::{Vec2, Vec3};
use sh_assets::i18n as lang;
use sh_sim::walk::{FACE, Reaction, WalkPose};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::keyboard::{ModifiersState, PhysicalKey};
use winit::window::CursorGrabMode;

use super::RunningState;
use crate::audio::SfxKind;
use crate::camera::OrbitCamera;
use crate::settings::hotkeys::{Command, Hold, SYSTEM, WALK, WALKING, combination, held};
use crate::terrain_vision::TerrainVision;
use crate::ui::{SelectedTarget, ToolMode};
use interaction::{Action, Target};
use movement::{Space, Walker};
pub(super) use gamepad::Gamepad;
pub(super) use hud::draw_names;
pub(super) use orbital::beacons;

//漫步独占地图输入。退出时还原原来的镜头、剖视和切层。
pub(super) struct Walk {
    previous: OrbitCamera,
    vision: TerrainVision,
    walker: Walker,
    plants: plants::Plants,
    riding: riding::Riding,
    jump: bool,
    action: Option<Action>,
    target: Option<Target>,
    reaction: Option<Reaction>,
    reply: String,
    using_pad: bool,
    orbit: orbital::Console,
}

impl Walk {
    //镜头前方是负 Z，人形模型正面朝正 Z。
    pub(super) fn network_pose(&self, yaw: f32) -> WalkPose {
        let mounted = self.walker.ladder.and_then(|ladder| ladder.mounted_pose(self.walker.feet));
        let (feet, yaw) = mounted.unwrap_or((self.walker.feet, yaw + std::f32::consts::PI));
        let (feet,yaw) = self.riding.pose.filter(|m| m.ridden).map_or((feet,yaw), |m|
            (m.pos + m.rotation() * Vec3::Y * 2.2, m.yaw + std::f32::consts::PI));
        WalkPose {
            mount: self.riding.pose,
            feet: feet.to_array(), yaw, climbing: mounted.is_some(),
            reaction: self.reaction,
        }
    }

    //使用与互动提示相同的射线结果，墙后和门后的小人不会被高亮。
    pub(super) fn highlight(&self, owner: u8) -> Option<SelectedTarget> {
        match self.target {
            Some(Target::Citizen { id, .. }) => Some(SelectedTarget::Citizen(id)),
            Some(Target::Mount { .. }) => Some(SelectedTarget::Mount(owner)),
            _ => None,
        }
    }
}

//沿用轨道镜头的方位角和投影矩阵，把注视点固定在眼前一格。
fn set_eye(camera: &mut OrbitCamera, eye: Vec3) {
    camera.target = eye + camera.flat_forward() * camera.pitch.cos() - Vec3::Y * camera.pitch.sin();
}

//上下保留少量余角，防止正对天顶时视图矩阵翻转。
fn look(camera: &mut OrbitCamera, delta: Vec2) {
    camera.yaw -= delta.x * camera.rot_speed_mult;
    camera.pitch = (camera.pitch + delta.y * camera.rot_speed_mult).clamp(-1.48, 1.48);
}

impl RunningState {
    //选中伙伴时直接接管当前飞行或从鞍旁上鞍。
    pub(super) fn enter_saddle(&mut self) {
        self.start_walk(true);
    }

    //选中居民或伙伴时落在身旁，其余情况以当前地图焦点为准。
    pub(super) fn enter_walk(&mut self) {
        self.start_walk(false);
    }

    //只有空中接管可跳过地面落脚检查，骑手和伙伴沿用同一飞行位置。
    fn start_walk(&mut self, board: bool) {
        if self.walk.is_some() || !self.world_input_enabled() || self.popup_open()
            || self.tool == ToolMode::PlaceCampBanner || !self.window.has_focus() { return; }
        self.stop_control();
        let person = match self.selected {
            Some(SelectedTarget::Citizen(id)) => self.world.citizens.by_id(id).map(|c| c.pos),
            _ => None,
        };
        let visiting = self.selected == Some(SelectedTarget::Mount(self.world.viewer));
        let mut riding = riding::Riding::new(&self.world, &self.motion, visiting);
        let mount = riding.pose.filter(|_| visiting);
        if visiting && mount.is_none() {
            self.walk_error(lang::tr("client.walk.clearance"));
            return;
        }
        let center = if let Some(m) = mount {
            m.pos + Vec3::new(m.yaw.cos(), 0.0, -m.yaw.sin()) * 4.1
        } else { person.map_or(self.camera.target, |p| p - self.camera.flat_forward() * 1.55) };
        let focus = mount.map(|m| m.pos).or(person);
        let mut plants = plants::Plants::default();
        plants.sync(center, &self.world, &mut self.renderer.scene, &self.models);
        let space = Space { terrain: &self.world.terrain, doors: &self.renderer.scene.doors, plants: &plants.cells };
        let walker = if let Some(m) = mount.filter(|m| m.airborne) {
            Walker::in_saddle(m.pos)
        } else if let Some(walker) = space.spawn(center, focus) {
            walker
        } else {
            self.walk_error(lang::tr("client.walk.no_ground"));
            return;
        };
        let grab = if cfg!(target_os = "windows") { CursorGrabMode::Confined } else { CursorGrabMode::Locked };
        if let Err(error) = self.window.set_cursor_grab(grab) {
            log::warn!("漫步时无法捕获鼠标，{error}");
            self.walk_error(lang::tr("client.walk.no_mouse"));
            return;
        }
        self.window.set_cursor_visible(false);
        self.reset_world_input();
        self.pointer_gesture = Default::default();
        self.world_input_rect = egui::Rect::NOTHING;
        self.ui_state.activate_tool(&mut self.tool, ToolMode::Select);
        self.ui_state.walk_error = None;
        self.ui_state.mod_picker = None;
        self.ui_state.character_sheet_citizen_id = None;
        self.selected = None;
        let mut camera = OrbitCamera::new(walker.eye(), self.camera.aspect);
        camera.distance = 1.0;
        camera.near = 0.075;
        camera.fov_y = 70.0_f32.to_radians();
        camera.rot_speed_mult = self.camera.rot_speed_mult;
        camera.yaw = self.camera.yaw;
        camera.pitch = 0.08;
        if board || mount.is_some_and(|m| m.airborne) {
            riding.board(&mut camera, self.world.mount_spec().unwrap().cruise);
        } else if let Some(point) = focus {
            let offset = walker.eye() - (point + Vec3::Y * FACE);
            camera.yaw = offset.x.atan2(offset.z);
            camera.pitch = (offset.y / offset.length()).asin().clamp(-1.48, 1.48);
        }
        set_eye(&mut camera, walker.eye());
        self.walk = Some(Walk {
            previous: std::mem::replace(&mut self.camera, camera),
            vision: std::mem::take(&mut self.ui_state.vision),
            walker, plants, jump: false, action: None, target: None, reaction: None, reply: String::new(), using_pad: false,
            riding,
            orbit: Default::default(),
        });
        self.audio.play_ui(SfxKind::UiMenuOpen);
    }

    //反馈保留在游戏界面中，玩家可先换一个落脚点。
    fn walk_error(&mut self, reason: &'static str) {
        self.ui_state.walk_error = Some((self.egui_ctx.input(|i| i.time) + 4.0, reason));
        self.audio.play_ui(SfxKind::UiCancel);
    }

    //切换应用、关闭窗口和主动离开共用同一个释放路径。
    pub(super) fn leave_walk(&mut self) {
        let Some(mut walk) = self.walk.take() else { return };
        if let Err(error) = self.window.set_cursor_grab(CursorGrabMode::None) {
            log::warn!("漫步结束后无法释放鼠标，{error}");
        }
        self.window.set_cursor_visible(true);
        self.renderer.scene.doors.release_manual(self.world.paused, &self.audio);
        self.world.set_walker(self.world.viewer, None);
        if let Some(m) = walk.riding.pose.filter(|m| m.ridden) {
            walk.previous.watch_flight(m.pos, m.yaw);
        }
        walk.previous.aspect = self.camera.aspect;
        self.camera = walk.previous;
        self.ui_state.vision = walk.vision;
        self.reset_world_input();
        self.audio.play_ui(SfxKind::UiMenuClose);
    }

    //鼠标原始位移直接转头，不依赖指针是否到达屏幕边缘。
    pub(super) fn walk_mouse(&mut self, dx: f32, dy: f32) {
        let Some(walk) = &mut self.walk else { return };
        walk.using_pad = false;
        let delta = Vec2::new(dx, dy)*0.0028;
        if !walk.riding.steer(delta*self.camera.rot_speed_mult) { look(&mut self.camera,delta); }
    }

    //漫步的操作不向地图工具、城镇指令和隐藏的界面继续传递。
    pub(super) fn walk_event(&mut self, event: &WindowEvent) -> bool {
        if self.orbital_event(event) { return true; }
        let Some(walk) = &mut self.walk else { return false };
        match event {
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else { return true };
                if event.state == ElementState::Released {
                    if walk.riding.held == Some(code) { walk.riding.held = None; }
                    self.keys_down.remove(&code);
                    return false;
                }
                if event.repeat || *is_synthetic { return true; }
                walk.using_pad = false;
                let combo = combination(code, self.modifiers);
                if self.settings.matches_key(WALK, &combo)
                    || SYSTEM.iter().any(|&row| row.3 == Command::Back && self.settings.matches_key(row, &combo)) {
                    self.leave_walk();
                    return true;
                }
                let find = |key: &str| WALKING.iter().find(|&&row| self.settings.matches_key(row, key)).map(|row| row.3);
                let command = find(&combo).or_else(|| {
                    if self.modifiers.is_empty() { None } else { find(&combination(code, ModifiersState::empty())) }
                });
                match command {
                    Some(Command::Jump) => {
                        walk.jump = true;
                        if walk.riding.mounted() { walk.riding.held = Some(code); }
                    }
                    Some(Command::Interact) => walk.action = Some(Action::Use),
                    Some(Command::Ask) => {
                        walk.riding.call_drake = self.modifiers.shift_key();
                        walk.action = Some(Action::Ask);
                    }
                    Some(Command::Pat) => walk.action = Some(Action::Pat),
                    Some(Command::RideView) if walk.riding.mounted() => walk.riding.third_person ^= true,
                    Some(Command::DrakeAttack) => walk.riding.toggle_attack(),
                    Some(Command::Held(_)) | None => {
                        self.keys_down.insert(code, self.settings.held_actions(code, self.modifiers, true));
                    }
                    _ => {}
                }
                true
            }
            WindowEvent::MouseInput { button, state, .. } => {
                if *button == MouseButton::Left && walk.riding.pose.is_some_and(|m| m.ridden && m.fire_drake) {
                    walk.using_pad = false;
                    walk.riding.mouse_fire = *state == ElementState::Pressed;
                    if walk.riding.mouse_fire { walk.riding.press_fire(); }
                    return true;
                }
                if *button == MouseButton::Right && walk.riding.mounted() {
                    walk.riding.looking = *state == ElementState::Pressed;
                    return true;
                }
                if *state == ElementState::Pressed {
                    walk.using_pad = false;
                    match button {
                        MouseButton::Left => walk.action = Some(Action::Use),
                        MouseButton::Right => walk.action = Some(Action::Pat),
                        _ => {}
                    }
                }
                true
            }
            WindowEvent::MouseWheel { .. } => true,
            _ => false,
        }
    }

    //手柄和键鼠共用同一个移动控制器，世界暂停和加速都不改变步速。
    pub(super) fn update_walk(&mut self, dt: f32) {
        if !self.world_input_enabled() || !self.window.has_focus() || self.tool == ToolMode::PlaceCampBanner {
            self.leave_walk();
            return;
        }
        let pad = self.gamepad.poll(self.shell_time);
        if pad.toggle {
            if self.walk.is_some() {
                self.leave_walk();
                return;
            }
            if !self.egui_ctx.wants_keyboard_input() { self.enter_walk(); }
        }
        let Some(walk) = &mut self.walk else { return };
        if pad.exit {
            self.leave_walk();
            return;
        }
        if pad.ride_view && walk.riding.mounted() { walk.riding.third_person ^= true; }
        if pad.drake_attack { walk.riding.toggle_attack(); }
        if pad.fire && !walk.riding.pad_fire { walk.riding.press_fire(); }
        if pad.toggle || pad.jump || pad.ride_view || pad.drake_attack || pad.fire || pad.action.is_some() || pad.movement != Vec2::ZERO || pad.look != Vec2::ZERO {
            walk.using_pad = true;
        }
        if pad.action == Some(Action::Ask) { walk.riding.call_drake = pad.sprint; }
        walk.riding.pad_fire = pad.fire;
        let axis = |a, b| (i8::from(held(&self.keys_down, a)) - i8::from(held(&self.keys_down, b))) as f32;
        let turn = Vec2::new(axis(Hold::TurnRight, Hold::TurnLeft), axis(Hold::LookDown, Hold::LookUp));
        let delta = (turn + Vec2::new(pad.look.x, -pad.look.y)) * (dt * 2.65);
        if !walk.riding.steer(delta*self.camera.rot_speed_mult) { look(&mut self.camera,delta); }
        let movement = (pad.movement + Vec2::new(axis(Hold::Right, Hold::Left), axis(Hold::Forward, Hold::Back))).clamp_length_max(1.0);
        let dir = self.camera.flat_forward() * movement.y + self.camera.flat_right() * movement.x;
        let speed = if pad.sprint || held(&self.keys_down, Hold::Sprint) { 7.5 } else { 4.2 };
        let jump = std::mem::take(&mut walk.jump) || pad.jump || (pad.flapping && walk.riding.mounted());
        let center = walk.riding.pose.filter(|m| m.ridden).map_or(walk.walker.feet, |m| m.pos);
        walk.plants.sync(center, &self.world, &mut self.renderer.scene, &self.models);
        let plants = walk.plants.cells.clone();
        let doors = &mut self.renderer.scene.doors;
        let space = Space { terrain: &self.world.terrain, doors, plants: &plants };
        walk.action = pad.action.or(walk.action);
        if walk.action.is_some() && !walk.riding.mounted() {
            set_eye(&mut self.camera, walk.walker.eye());
            walk.refresh_target(&self.world, &self.camera, &self.motion, doors, &self.models,
                self.egui_ctx.input(|i| i.time as f32));
        }
        if walk.ride(&self.world,&mut self.camera,&space,&mut self.audio,movement,jump,dt.min(0.1)) { return; }
        let Some(eye) = walk.walker.advance(&space, dir * speed, movement.y, jump, dt) else {
            self.leave_walk();
            self.walk_error(lang::tr("client.walk.blocked"));
            return;
        };
        set_eye(&mut self.camera, eye);
        walk.walker.hold_passage(&self.world.terrain, doors);
        walk.interact(&self.world, &self.camera, &self.motion, doors, &mut self.audio, dt);
    }
}
