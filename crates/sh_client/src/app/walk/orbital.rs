mod hand;
mod panel;

use super::{ElementState, MouseButton, PhysicalKey, RunningState, WindowEvent};
use crate::audio::SfxKind;
use crate::camera::OrbitCamera;
use crate::ui_game_skin::{control_font, outlined};
use crate::world_overlays::project_to_screen;
use egui::{Align2, Color32, Context, Painter, Rect, vec2};
use sh_assets::orbital::Kind;
use sh_sim::{GameWorld, PlayerCommand, calendar::FIXED_TICK_DT as DT};
use winit::keyboard::KeyCode;

const GOLD: Color32 = Color32::from_rgb(255, 214, 72);
const RED: Color32 = Color32::from_rgb(255, 99, 77);
const INK: Color32 = Color32::from_rgba_premultiplied(11, 16, 20, 227);

//键盘输入和持球只属于本机。出手后立刻交给房主，离开漫步也不会撤回。
#[derive(Default)]
pub(super) struct Console {
    open: bool,
    code: String,
    held: Option<Kind>,
    raised: Option<f64>,
    error: Option<(f64, String)>,
    pulse: f64,
}

impl RunningState {
    //在漫步移动和鼠标互动之前消费指令，长按按键只录入一次。
    pub(super) fn orbital_event(&mut self, event: &WindowEvent) -> bool {
        let Some(walk) = &mut self.walk else { return false };
        if self.world.resources.orbit.is_none() || walk.riding.mounted() { return false; }
        let console = &mut walk.orbit;
        match event {
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                let PhysicalKey::Code(key) = event.physical_key else { return false };
                if key == KeyCode::ControlLeft {
                    if event.repeat { return true; }
                    if event.state == ElementState::Released {
                        console.open = false;
                        console.code.clear();
                        console.error = None;
                    } else if console.held.is_some() {
                        *console = Console::default();
                        self.audio.play_ui(SfxKind::Orbit("lock"));
                    } else {
                        self.keys_down.clear();
                        walk.action = None;
                        walk.jump = false;
                        walk.using_pad = false;
                        console.open = true;
                        self.audio.play_ui(SfxKind::Orbit("open"));
                    }
                    return true;
                }
                if !console.open { return false; }
                let key = match key {
                    KeyCode::KeyW => "w", KeyCode::KeyA => "a",
                    KeyCode::KeyS => "s", KeyCode::KeyD => "d",
                    KeyCode::Escape | KeyCode::F6 => return false,
                    _ => return true,
                };
                if event.state == ElementState::Pressed && !event.repeat && console.held.is_none() {
                    let now = self.egui_ctx.input(|i| i.time);
                    let cue = console.input(&self.world, key, now);
                    self.audio.play_ui(SfxKind::Orbit(key));
                    if let Some(name) = cue { self.audio.play_ui(SfxKind::Orbit(name)); }
                }
                true
            }
            WindowEvent::MouseInput { state, button, .. } if console.busy() => {
                if *button != MouseButton::Left || console.held.is_none() { return true; }
                if *state == ElementState::Pressed {
                    console.raised = Some(self.egui_ctx.input(|i| i.time));
                    self.audio.play_ui(SfxKind::Orbit("lock"));
                } else if console.raised.take().is_some() {
                    if self.world.paused {
                        self.audio.play_ui(SfxKind::Orbit("error"));
                    } else if let Some(kind) = console.held.take() {
                        let origin = self.camera.eye_position();
                        let dir = (self.camera.target - origin).normalize();
                        super::super::dispatch_player_command(self, PlayerCommand::ThrowOrbital {
                            kind, origin: origin.to_array(), dir: dir.to_array(),
                        });
                    }
                }
                true
            }
            _ => false,
        }
    }
}

impl Console {
    //持球时隐藏原有左键交互提示。
    pub(super) fn busy(&self) -> bool { self.open || self.held.is_some() }

    //方向码在载入阶段已经过前缀检查，最后一步可直接转入持球状态。
    fn input(&mut self, world: &GameWorld, key: &str, now: f64) -> Option<&'static str> {
        self.code.push_str(key);
        self.pulse = now;
        self.error = None;
        for (&kind, d) in &world.resources.orbit.as_ref().unwrap().strikes {
            if !d.code.starts_with(&self.code) { continue; }
            if self.code != d.code { return None; }
            let left = world.orbit.remaining(world.viewer, kind, world.tick_count);
            self.code.clear();
            if left > 0 {
                self.error = Some((now + 1.4, format!("冷却中  {:.0} 秒", (left as f32 * DT).ceil())));
                return Some("lock");
            }
            self.held = Some(kind);
            return Some("ready");
        }
        self.code.clear();
        self.error = Some((now + 1.2, "方向错误，请重输".to_owned()));
        Some("error")
    }

    //持球时将操作收在准星下沿，保留完整的观察和投掷视野。
    pub(super) fn draw(&self, ctx: &Context, world: &GameWorld) {
        let screen = ctx.screen_rect();
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, "orbit_console".into()));
        let now = ctx.input(|i| i.time);
        let scale = (screen.height() / 700.0).min(screen.width() / 780.0).min(1.22);
        if let Some(kind) = self.held {
            let d = &world.resources.orbit.as_ref().unwrap().strikes[&kind];
            let raised = self.raised.map_or(0.0, |t| ((now - t) as f32 * 5.0).min(1.0));
            hand::draw(&p, screen, scale, raised, ((now - self.pulse) as f32 * 4.5).min(1.0));
            let at = screen.center() + vec2(0.0, 55.0 * scale);
            for (i, key) in d.code.bytes().enumerate() {
                let x = (i as f32 - (d.code.len()-1) as f32 * 0.5) * 18.0;
                panel::arrow(&p, at + vec2(x,-22.0) * scale, key, 6.0 * scale, GOLD);
            }
            let hint = if world.paused { "已暂停，恢复后再投掷" }
                else if self.raised.is_some() { "松开左键投出" } else { "按住左键举球    左 Ctrl 取消" };
            outlined(&p, at, Align2::CENTER_CENTER, &d.name, control_font(18.0 * scale), GOLD, Color32::BLACK);
            outlined(&p, at + vec2(0.0, 23.0 * scale), Align2::CENTER_CENTER, hint, control_font(14.0 * scale),
                Color32::WHITE, Color32::BLACK);
        } else {
            self.panel(&p, world, screen, scale, now);
        }
    }
}

//俯视和第一人称共用世界落点。多人投在同一处时按顺序错开来袭标记。
pub(in crate::app) fn beacons(ctx: &Context, world: &GameWorld, camera: &OrbitCamera) {
    let Some(rules) = &world.resources.orbit else { return };
    let mut used = Vec::<Rect>::new();
    let p = ctx.layer_painter(egui::LayerId::background());
    let screen = ctx.screen_rect();
    for c in &world.orbit.calls {
        if c.land == 0 || c.fired > 0 || c.pos.distance(camera.eye_position()) > 180.0 { continue; }
        let Some(point) = project_to_screen(camera.view_proj(), c.pos + glam::Vec3::Y * 3.5, screen) else { continue };
        let owner = world.room_players().find(|a| a.player_id == c.owner).map_or("离线", |a| a.display_name.as_str());
        let left = c.first.saturating_sub(world.tick_count) as f32 * DT;
        let label = format!("{}   {:.1} 秒", rules.strikes[&c.kind].name, left);
        let size = vec2(216.0, 47.0);
        let mut at = point - vec2(0.0, 28.0);
        at.x = at.x.clamp(screen.left() + 110.0, screen.right().max(screen.left() + 220.0) - 110.0);
        at.y = at.y.max(screen.top() + 26.0);
        let shift = if at.y < screen.center().y { 49.0 } else { -49.0 };
        while used.iter().any(|r| r.intersects(Rect::from_center_size(at, size))) { at.y += shift; }
        let rect = Rect::from_center_size(at, size);
        used.push(rect);
        p.line_segment([rect.center_bottom(), point], (1.5, RED));
        p.rect_filled(rect, 1, INK);
        p.text(at - vec2(0.0, 9.0), Align2::CENTER_CENTER, label, control_font(15.0), RED);
        p.text(at + vec2(0.0, 10.0), Align2::CENTER_CENTER,
            format!("{}   ·   {:.0} 格", owner, c.pos.distance(camera.eye_position())), control_font(13.0), Color32::WHITE);
    }
}
