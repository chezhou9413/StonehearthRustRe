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
) {
    let current = if world.paused { 0.0 } else { world.time_scale };
    let screen = ctx.screen_rect();
    let origin = screen.right_bottom() - Vec2::new(SPEED_WIDTH, 33.0) * scale;
    area("game_speed", origin).show(ctx, |ui| {
        let (all, _) = ui.allocate_exact_size(Vec2::new(152.0, 31.0) * scale, Sense::hover());
        for (i, (speed, file, tip)) in [
            (0.0, "pause", "暂停"),
            (1.0, "play", "正常速度"),
            (2.0, "fast_forward", "两倍速度"),
            (4.0, "speed_three", "四倍速度"),
        ]
        .into_iter()
        .enumerate()
        {
            let pos = all.min + Vec2::new(i as f32 * 39.0 * scale, 0.0);
            let rect = Rect::from_min_size(pos, Vec2::new(35.0, 31.0) * scale);
            let response = ui
                .interact(rect, Id::new(("speed", file)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!(
                    "{tip}  [{}]\n右键选择高倍速 · 当前 {current:.0}×",
                    i + 1
                ));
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
