use egui::{Align2, Color32, Context, Rect, Vec2, vec2};
use glam::Vec3;
use sh_assets::{AssetDatabase, i18n as lang};
use sh_sim::{AnimState, GameWorld};

use super::Walk;
use super::interaction::{DoorAction, Target};
use crate::camera::OrbitCamera;
use crate::motion::{Pose, RenderMotion};
use crate::settings::{GameSettings, hotkeys::{Command, Hold, SYSTEM, WALKING}};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{control_font, outlined};
use crate::ui_hud::skin;
use crate::world_overlays::project_to_screen;

const GOLD: Color32 = Color32::from_rgb(255, 202, 73);

//两种视角都显示同伴的名牌，墙壁和切层挡住幽灵时一起隐藏。
pub(in crate::app) fn draw_names(ctx: &Context, world: &GameWorld, camera: &OrbitCamera,
    motion: &RenderMotion, cut: &crate::map_marks::MiningCut) {
    for (player, pose) in motion.ghosts(world) {
        if !cut.entity_visible(pose.pos.floor().as_ivec3()) { continue; }
        let head = pose.pos + Vec3::Y * 1.7;
        let eye = camera.eye_position();
        if eye.distance_squared(head) > 100.0 * 100.0 { continue; }
        let Some(at) = project_to_screen(camera.view_proj(), head + Vec3::Y * 0.72, ctx.screen_rect()) else { continue };
        if !world.terrain.has_line_of_sight(eye, head) { continue; }
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, "walk_names".into()));
        let [r, g, b] = player.color_rgb;
        let color = Color32::from_rgb(r.max(110), g.max(110), b.max(110));
        outlined(&painter, at, Align2::CENTER_BOTTOM, &player.display_name, control_font(16.0), color, Color32::BLACK);
    }
}

impl Walk {
    //根据最近使用的设备显示操作，距离不足时说明需要靠近。
    fn prompt(&self, world: &GameWorld, settings: &GameSettings) -> Option<String> {
        let key = if self.using_pad { "X" } else { settings.shown_key(WALKING, Command::Interact) };
        if let Some(spec) = world.mount_spec() {
            let r = &self.riding;
            if r.blocked > 0.0 { return Some(lang::tr("client.walk.clearance").into()); }
            if let Some(m) = r.pose {
                let pat = if self.using_pad { "RB" } else { settings.shown_key(WALKING, Command::Pat) };
                if m.ridden {
                    let f = &r.flight;
                    if f.landing { return Some(lang::tr("client.walk.landing").into()); }
                    if f.danger > 0.0 { return Some(lang::tr("client.walk.avoid").into()); }
                    if !m.airborne {
                        return Some(lang::trf("client.walk.saddle", &[
                            format_args!("{key}"), format_args!("{pat}"), format_args!("{}", spec.display_name(m.fire_drake)),
                        ]));
                    }
                    if f.tired > 0.8 { return Some(lang::trf("client.walk.tired", &[format_args!("{}", spec.display_name(m.fire_drake))])); }
                    if f.lift > 0.12 { return Some(lang::tr("client.walk.lift").into()); }
                    return None;
                }
            }
            if self.target.is_none() {
                let call = if self.using_pad { "Y" } else { settings.shown_key(WALKING, Command::Ask) };
                if spec.fire_drake.is_some() {
                    let modifier = if self.using_pad { "LT" } else { "Shift" };
                    return Some(lang::trf("client.walk.call_pair", &[format_args!("{call}"), format_args!("{}", spec.display_name(false)),
                        format_args!("{modifier}"), format_args!("{}", spec.display_name(true))]));
                }
                return Some(lang::trf("client.walk.call", &[format_args!("{call}"), format_args!("{}", spec.display_name(false))]));
            }
        }
        match self.target? {
            Target::Mount { close } => {
                if !close {
                    let call = if self.using_pad { "Y" } else { settings.shown_key(WALKING, Command::Ask) };
                    return Some(lang::trf("client.walk.approach", &[format_args!("{call}")]));
                }
                let pat = if self.using_pad { "RB" } else { settings.shown_key(WALKING, Command::Pat) };
                Some(lang::trf("client.walk.bond", &[format_args!("{key}"), format_args!("{pat}")]))
            }
            Target::Ladder(ladder) => {
                let text = if ladder.from_top() { "client.walk.ladder_down" } else { "client.walk.ladder_up" };
                Some(format!("[{key}]  {}", lang::tr(text)))
            }
            Target::Release => Some(format!("[{key}]  {}", lang::tr("client.walk.ladder_release"))),
            Target::Door { action, .. } => {
                Some(match action {
                    DoorAction::Open => format!("[{key}]  {}", lang::tr("client.walk.open")),
                    DoorAction::Close => format!("[{key}]  {}", lang::tr("client.walk.close")),
                    DoorAction::Locked => lang::tr("client.walk.locked").to_owned(),
                    DoorAction::Inside => lang::tr("client.walk.step_out").to_owned(),
                    DoorAction::Occupied => lang::tr("client.walk.traffic").to_owned(),
                })
            }
            Target::Citizen { id, close } => {
                let c = world.citizens.by_id(id)?;
                if !c.can_respond_to_walk() { return Some(format!("{}   ·   {}", c.name, c.status_text(&world.resources))); }
                let actions = if self.using_pad { lang::tr("client.walk.pad_actions").to_owned() }
                    else { lang::trf("client.walk.actions", &[format_args!("{key}"), format_args!("{}", settings.shown_key(WALKING, Command::Ask))]) };
                let pat = if !close { lang::tr("client.walk.closer").to_owned() }
                    else if self.using_pad { lang::tr("client.walk.pad_pat").to_owned() }
                    else { lang::trf("client.walk.pat", &[format_args!("{}", settings.shown_key(WALKING, Command::Pat))]) };
                Some(format!("{}    {actions}    {pat}", c.name))
            }
        }
    }

    //抚摸时的爱心跟着居民移动，向上飘散并逐渐淡出。
    fn hearts(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, camera: &OrbitCamera,
              pos: Vec3, age: f32) {
        let screen = ctx.screen_rect();
        let Some(anchor) = project_to_screen(camera.view_proj(), pos + Vec3::Y * 2.2, screen) else { return };
        let Some(heart) = tex.get_or_load_icon(ctx, assets,
            "stonehearth/data/horde/materials/thoughts/conversation/foreground/heart.png") else { return };
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, "pat_hearts".into()));
        for (delay, offset) in [(0.3, -1.0), (0.56, 1.0), (0.84, -0.35)] {
            let t = (age - delay) / 1.1;
            if !(0.0..1.0).contains(&t) { continue; }
            let center = anchor + vec2((36.0 + t * 40.0) * offset, -32.0 - t * 70.0);
            let size = 28.0 * (t * 6.0).min(1.0);
            painter.image(heart.id(), Rect::from_center_size(center, Vec2::splat(size)),
                Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE.gamma_multiply((2.5 * (1.0 - t)).min(1.0)));
        }
    }

    //只保留准星、当前操作和短暂回复，脚下与屏幕两侧不遮挡视野。
    pub(in crate::app) fn draw(&self, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
                               world: &GameWorld, camera: &OrbitCamera, motion: &RenderMotion, settings: &GameSettings) {
        ctx.set_cursor_icon(egui::CursorIcon::None);
        let screen = ctx.screen_rect();
        let center = screen.center();
        let scale = (screen.width() / 760.0).min(1.0);
        let p = ctx.layer_painter(egui::LayerId::background());
        //高速气流只掠过视野外围，环顾时淡出，避免遮住前方航道。
        let strength = ((self.riding.rush - 0.42) / 0.58).clamp(0.0, 1.0);
        if strength > 0.0 && !self.riding.looking {
            let time = ctx.input(|i| i.time as f32);
            for i in 0..54 {
                let phase = i as f32 * 2.39996;
                let t = (time * (1.45 + (i % 5) as f32 * 0.14) + phase).fract();
                let ray = vec2(phase.cos(), phase.sin());
                let edge = ray / (ray.x.abs() / screen.width()).max(ray.y.abs() / screen.height()) * 0.5;
                let tail = 0.58 + t * t * 0.44;
                let opacity = strength * (t * std::f32::consts::PI).sin();
                p.line_segment([center + edge * tail, center + edge * (tail + 0.15 * strength * t)],
                    (1.4, Color32::from_rgba_unmultiplied(199, 237, 255, (92.0 * opacity) as u8)));
            }
        }
        //按实际火线末端校准准星，第三人称下也能看清俯冲落点。
        let mut aim = center;
        let mut tint = if self.target.is_some() { GOLD } else { Color32::WHITE };
        if let Some(mut m) = self.riding.pose.filter(|m| m.ridden && m.fire_drake) {
            let hint = match (self.using_pad, m.fireball) {
                (true, true) => lang::tr("client.walk.pad_fireball").to_owned(),
                (true, false) => lang::tr("client.walk.pad_breathe_fire").to_owned(),
                (false, ball) => lang::trf(if ball { "client.walk.fireball" } else { "client.walk.breathe_fire" },
                    &[format_args!("{}", settings.shown_key(WALKING, Command::DrakeAttack))]),
            };
            let at = screen.center_bottom() - vec2(0.0, 54.0 * scale);
            outlined(&p, at, Align2::CENTER_CENTER, &hint, control_font(15.0 * scale), GOLD, Color32::BLACK);
            tint = if m.breath_pitch.is_some() { Color32::from_rgb(255, 107, 42) } else { GOLD };
            m.breath_pitch = Some(m.aim_pitch(self.riding.flight.aim.y));
            if !self.riding.looking && let Some(fire) = m.aim_ray(world)
                && let Some(at) = project_to_screen(camera.view_proj(), fire.origin + fire.dir * fire.length, screen) {
                aim = at;
            }
        }
        for dir in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
            let line = [aim + dir * 4.0, aim + dir * 9.0];
            p.line_segment(line, (3.5, Color32::from_black_alpha(180)));
            p.line_segment(line, (1.5, tint));
        }
        if let Some(r) = self.reaction
            && let Some(c) = world.citizens.by_id(r.citizen) {
            if r.action == AnimState::TalkDelighted {
                Self::hearts(ctx, tex, assets, camera, motion.sample(c.id, Pose::citizen(c)).pos, r.age);
            }
            let size = vec2((screen.width() - 20.0).clamp(1.0, 456.0), 92.0);
            egui::Area::new("walk_reply".into()).anchor(Align2::CENTER_TOP, vec2(0.0, 18.0))
                .interactable(false).show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    skin::border(ui, tex, assets, "stonehearth/ui/root/css/images/gui/panel.png", rect, [14.0; 4]);
                    let line = rect.shrink2(vec2(20.0, 14.0));
                    let title = format!("{}  ·  {}", c.name, world.job_title(c));
                    skin::fitted_caption(ui, line.with_max_y(line.center().y), Align2::CENTER_CENTER, &title, 20.0, 15.0, GOLD);
                    skin::fitted_caption(ui, line.with_min_y(line.center().y), Align2::CENTER_CENTER, &self.reply, 17.0, 13.0, Color32::WHITE);
                });
        }
        let bottom = screen.center_bottom();
        if !self.riding.mounted() && world.resources.orbit.is_some() {
            self.orbit.draw(ctx, world);
            if self.orbit.busy() { return; }
        }
        if let Some(prompt) = self.prompt(world, settings) {
            let font = control_font(19.0 * scale);
            let size = p.layout_no_wrap(prompt.clone(), font.clone(), GOLD).size() + vec2(32.0, 16.0);
            let at = bottom - vec2(0.0, 83.0 * scale);
            p.rect_filled(Rect::from_center_size(at, size), 2.0, Color32::from_black_alpha(190));
            outlined(&p, at, Align2::CENTER_CENTER, &prompt, font, GOLD, Color32::BLACK);
        }
        let climbing = self.walker.ladder.is_some();
        let key = |action| settings.shown_key(WALKING, Command::Held(action));
        let back = settings.shown_key(SYSTEM, Command::Back);
        let jump = settings.shown_key(WALKING, Command::Jump);
        let keys = if self.riding.mounted() {
            if self.using_pad { lang::tr("client.walk.pad_flight").into() }
            else { lang::trf("client.walk.flight", &[format_args!("{jump}"),format_args!("{}",key(Hold::Forward)),
                format_args!("{}",key(Hold::Back)),format_args!("{}",key(Hold::Left)),format_args!("{}",key(Hold::Right)),
                format_args!("{}",settings.shown_key(WALKING, Command::Interact)),
                format_args!("{}",settings.shown_key(WALKING, Command::RideView)),
                format_args!("{}",settings.key_label(crate::settings::hotkeys::WALK))]) }
        } else if self.using_pad {
            lang::tr(if climbing { "client.walk.pad_climb" } else { "client.walk.pad_controls" }).to_owned()
        } else if climbing {
            lang::trf("client.walk.climb", &[format_args!("{}", key(Hold::Forward)), format_args!("{}", key(Hold::Back)),
                format_args!("{jump}"), format_args!("{back}")])
        } else {
            let movement = [Hold::Forward, Hold::Left, Hold::Back, Hold::Right].map(key).join(" ");
            lang::trf("client.walk.controls", &[format_args!("{movement}"), format_args!("{}", key(Hold::Sprint)),
                format_args!("{jump}"), format_args!("{}", settings.shown_key(WALKING, Command::Interact)), format_args!("{back}")])
        };
        let width = p.layout_no_wrap(keys.clone(), control_font(16.0), Color32::WHITE).size().x;
        let fit = scale.min((screen.width() - 16.0).max(1.0) / width.max(1.0));
        outlined(&p, bottom - vec2(0.0, 28.0 * scale), Align2::CENTER_CENTER, &keys,
            control_font(16.0 * fit), Color32::WHITE, Color32::BLACK);
    }
}
