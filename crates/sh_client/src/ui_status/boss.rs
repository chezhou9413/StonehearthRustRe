use sh_assets::i18n as lang;
use egui::{Align2, Color32, Context, Painter, Rect, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::GameWorld;

use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{VanillaBarStyle, control_font, paint_vanilla_progress_bar};
use crate::ui_shell_kit::{paint_gui_window, paint_outlined_text};

//普通首领按最大生命值选择显示对象。只绘制血条，将实际范围交给警戒横幅避让。
pub(super) fn draw(ctx: &Context, painter: &Painter, tex: &mut UiTextures, assets: &AssetDatabase,
                   world: &GameWorld, top: f32, alert: bool) -> Option<Rect> {
    let boss = world.hostiles.iter().filter(|m| m.hp > 0.0 && m.kind.is_boss() && world.hostile_in_view(m))
        .max_by(|a, b| a.max_hp.total_cmp(&b.max_hp))?;
    let screen = ctx.screen_rect();
    let width = (screen.width() - 144.0).clamp(1.0, 420.0);
    let right = screen.right() - 136.0;
    let room = right - screen.left() - width;
    let alongside = alert && room >= super::ALERT_WIDTH + 16.0;
    let x = screen.center().x - width * 0.5 + if alongside { (super::ALERT_WIDTH + 8.0) * 0.5 } else { 0.0 };
    let rect = Rect::from_min_size(pos2(x.min(right - width), screen.top() + top + 6.0), vec2(width, 54.0));
    let painter = ctx.layer_painter(painter.layer_id()).with_clip_rect(rect);
    paint_gui_window(&painter, ctx, tex, assets, rect, 0.85);
    let title = boss.custom_name.as_deref().map(lang::resolve_text).unwrap_or_else(|| boss.kind.localized_label());
    paint_outlined_text(&painter, rect.center_top() + vec2(0.0, 14.0), Align2::CENTER_CENTER,
        &format!("⚔ {title}  ({:.0} / {:.0})", boss.hp.max(0.0), boss.max_hp),
        control_font(15.0), Color32::from_rgb(0xff, 0xc0, 0x00), 1.4);
    let bar = rect.shrink2(vec2(18.0, 0.0)).with_min_y(rect.top() + 28.0).with_max_y(rect.bottom() - 10.0);
    if bar.is_positive() {
        paint_vanilla_progress_bar(&painter, ctx, tex, assets, bar, boss.hp / boss.max_hp, VanillaBarStyle::Danger, None);
    }
    Some(rect)
}
