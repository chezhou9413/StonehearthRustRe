mod gamepad;
mod hud;
mod interaction;
mod movement;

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

//漫步独占地图输入。退出时还原原来的镜头、剖视和切层。
pub(super) struct Walk {
    previous: OrbitCamera,
    vision: TerrainVision,
    walker: Walker,
    jump: bool,
    action: Option<Action>,
    target: Option<Target>,
    reaction: Option<Reaction>,
    reply: String,
    using_pad: bool,
}

impl Walk {
    //镜头前方是负 Z，人形模型正面朝正 Z。
    pub(super) fn network_pose(&self, yaw: f32) -> WalkPose {
        let mounted = self.walker.ladder.and_then(|ladder| ladder.mounted_pose(self.walker.feet));
        let (feet, yaw) = mounted.unwrap_or((self.walker.feet, yaw + std::f32::consts::PI));
        WalkPose {
            feet: feet.to_array(), yaw, climbing: mounted.is_some(),
            reaction: self.reaction,
        }
    }

    //使用与互动提示相同的射线结果，墙后和门后的小人不会被高亮。
    pub(super) fn highlight(&self) -> Option<SelectedTarget> {
        match self.target {
            Some(Target::Citizen { id, .. }) => Some(SelectedTarget::Citizen(id)),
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
    //选中居民时落在他身旁，其余情况以当前地图焦点为准。
    pub(super) fn enter_walk(&mut self) {
        if self.walk.is_some() || !self.world_input_enabled() || self.popup_open()
            || self.tool == ToolMode::PlaceCampBanner || !self.window.has_focus() { return; }
        let person = match self.selected {
            Some(SelectedTarget::Citizen(id)) => self.world.citizens.iter().find(|c| c.id == id).map(|c| c.pos),
            _ => None,
        };
        let center = person.map_or(self.camera.target, |p| p - self.camera.flat_forward() * 1.55);
        let space = Space { terrain: &self.world.terrain, doors: &self.renderer.scene.doors };
        let Some(walker) = space.spawn(center, person) else {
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
        if let Some(person) = person {
            let offset = walker.eye() - (person + Vec3::Y * FACE);
            camera.yaw = offset.x.atan2(offset.z);
            camera.pitch = (offset.y / offset.length()).asin().clamp(-1.48, 1.48);
        }
        set_eye(&mut camera, walker.eye());
        self.walk = Some(Walk {
            previous: std::mem::replace(&mut self.camera, camera),
            vision: std::mem::take(&mut self.ui_state.vision),
            walker, jump: false, action: None, target: None, reaction: None, reply: String::new(), using_pad: false,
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
        self.world.walkers[self.world.viewer as usize] = None;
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
        look(&mut self.camera, Vec2::new(dx, dy) * 0.0028);
    }

    //漫步的操作不向地图工具、城镇指令和隐藏的界面继续传递。
    pub(super) fn walk_event(&mut self, event: &WindowEvent) -> bool {
        let Some(walk) = &mut self.walk else { return false };
        match event {
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else { return true };
                if event.state == ElementState::Released {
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
                    Some(Command::Jump) => walk.jump = true,
                    Some(Command::Interact) => walk.action = Some(Action::Use),
                    Some(Command::Ask) => walk.action = Some(Action::Ask),
                    Some(Command::Pat) => walk.action = Some(Action::Pat),
                    Some(Command::Held(_)) | None => {
                        self.keys_down.insert(code, self.settings.held_actions(code, self.modifiers, true));
                    }
                    _ => {}
                }
                true
            }
            WindowEvent::MouseInput { button, state, .. } => {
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
        if pad.toggle || pad.jump || pad.action.is_some() || pad.movement != Vec2::ZERO || pad.look != Vec2::ZERO {
            walk.using_pad = true;
        }
        let axis = |a, b| (i8::from(held(&self.keys_down, a)) - i8::from(held(&self.keys_down, b))) as f32;
        let turn = Vec2::new(axis(Hold::TurnRight, Hold::TurnLeft), axis(Hold::LookDown, Hold::LookUp));
        look(&mut self.camera, (turn + Vec2::new(pad.look.x, -pad.look.y)) * (dt * 2.65));
        let movement = (pad.movement + Vec2::new(axis(Hold::Right, Hold::Left), axis(Hold::Forward, Hold::Back))).clamp_length_max(1.0);
        let dir = self.camera.flat_forward() * movement.y + self.camera.flat_right() * movement.x;
        let speed = if pad.sprint || held(&self.keys_down, Hold::Sprint) { 7.5 } else { 4.2 };
        let jump = std::mem::take(&mut walk.jump) || pad.jump;
        let doors = &mut self.renderer.scene.doors;
        let space = Space { terrain: &self.world.terrain, doors };
        let Some(eye) = walk.walker.advance(&space, dir * speed, movement.y, jump, dt) else {
            self.leave_walk();
            self.walk_error(lang::tr("client.walk.blocked"));
            return;
        };
        set_eye(&mut self.camera, eye);
        walk.walker.hold_passage(&self.world.terrain, doors);
        walk.action = pad.action.or(walk.action);
        walk.interact(&self.world, &self.camera, &self.motion, doors, &mut self.audio, dt);
    }
}
