use sh_assets::i18n as lang;
use egui::{Color32, Context, Id, Pos2, Rect, Sense, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::GameWorld;

use super::area;
use crate::ui::UiActions;
use crate::ui_assets::UiTextures;

pub(super) const SPEED_WIDTH: f32 = 156.0;

//四档速度使用各自的选择态原图，右键可以选择观察用的高倍速。
pub(super) fn draw_speed_controls(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    actions: &mut UiActions,
    scale: f32,
    settings: &crate::settings::GameSettings,
    phase_ms: [f32; 4],
) {
    let current = if world.paused { 0.0 } else { world.time_scale };
    let screen = ctx.screen_rect();
    let origin = screen.right_bottom() - Vec2::new(SPEED_WIDTH, 33.0) * scale;
    if world.ace_enabled() && settings.show_processing_meter {
        area("ace_processing_meter", origin - Vec2::new(0.0, 10.0) * scale).show(ctx, |ui| {
            let (r, response) = ui.allocate_exact_size(Vec2::new(152.0, 9.0) * scale, Sense::hover());
            ui.painter().rect_filled(r, 1.0, Color32::BLACK);
            //不限帧时用 60 FPS 作读数参考，保持刻度固定。
            let fps = if settings.frame_limit == 0 { 60 } else { settings.frame_limit };
            let budget = 1000.0 / f32::from(fps);
            let total = phase_ms.iter().sum::<f32>();
            let span = total.max(budget);
            let mut x = r.left();
            for (ms, color) in phase_ms.into_iter().zip([Color32::LIGHT_GREEN, Color32::LIGHT_BLUE, Color32::GOLD, Color32::LIGHT_RED]) {
                let w = ms * r.width() / span;
                ui.painter().rect_filled(Rect::from_min_size(egui::pos2(x, r.top() + 1.0), Vec2::new(w, r.height() - 2.0)), 0.0, color);
                x += w;
            }
            response.on_hover_ui(|ui| {
                ui.label(lang::trf("ace_times", &[
                    format_args!("{total:.2}"), format_args!("{fps}"), format_args!("{budget:.2}"),
                    format_args!("{:.2}", phase_ms[0]), format_args!("{:.2}", phase_ms[1]),
                    format_args!("{:.2}", phase_ms[2]), format_args!("{:.2}", phase_ms[3]),
                ]));
            });
        });
    }
    area("game_speed", origin).show(ctx, |ui| {
        let (all, _) = ui.allocate_exact_size(Vec2::new(152.0, 31.0) * scale, Sense::hover());
        for (i, (speed, file, tip)) in [
            (0.0, "pause", lang::tr("ui.menu.pause")),
            (1.0, "play", lang::tr("ui.menu.normal_speed")),
            (2.0, "fast_forward", lang::tr("ui.menu.double_speed")),
            (4.0, "speed_three", lang::tr("ui.menu.speed")),
        ]
        .into_iter()
        .enumerate()
        {
            let pos = all.min + Vec2::new(i as f32 * 39.0 * scale, 0.0);
            let rect = Rect::from_min_size(pos, Vec2::new(35.0, 31.0) * scale);
            let response = ui
                .interact(rect, Id::new(("speed", file)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(lang::trf("ui.menu.nright_click_choose_faster_speed", &[format_args!("{tip}"),
                    format_args!("{}", settings.shown_key(crate::settings::hotkeys::TIME, crate::settings::hotkeys::Command::Speed(speed as u8))),
                    format_args!("{current:.0}")]));
            let suffix = if current == speed || (speed == 4.0 && current > 4.0) {
                "_selected"
            } else {
                ""
            };
            let path = format!("stonehearth/ui/game/widgets/game_speed/images/{file}{suffix}.png");
            if let Some(icon) = tex.get_or_load_icon(ctx, assets, &path) {
                let crop = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 31.0 / 35.0));
                ui.painter().image(icon.id(), rect, crop, Color32::WHITE);
            }
            if response.clicked() {
                actions.playback_speed = Some(speed);
            }
            response.context_menu(|ui| {
                for speed in [10.0, 100.0] {
                    if crate::ui_game_skin::skin_button(ui,tex,assets,&format!("{speed:.0}×"),egui::vec2(72.0,34.0),current==speed).clicked() {
                        actions.playback_speed = Some(speed);
                        ui.close_menu();
                    }
                }
            });
        }
    });
}
