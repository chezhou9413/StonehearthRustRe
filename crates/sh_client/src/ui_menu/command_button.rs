use sh_assets::i18n as lang;
use egui::{Align2, Color32, FontId, Id, Pos2, Rect, Response, Sense, Ui, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::GameWorld;

use super::items::Item;
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use crate::ui_shell_kit::{paint_icon_contain, paint_outlined_text};

pub(super) const UV: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

//底栏和展开菜单使用同一套紧凑尺寸，窄按钮保留原图比例。
pub(super) fn icon_size(item: &Item) -> Vec2 {
    if item.image.ends_with("/manage_bulletins.png") || item.image.ends_with("/multiplayer_menu.png") {
        Vec2::new(40.0, 60.0)
    } else if item.image.ends_with("/manage_tasks.png") || item.image.contains("/party_") {
        Vec2::new(36.0, 60.0)
    } else if item.image.ends_with("/town_defense.png") {
        Vec2::new(56.0, 60.0)
    } else {
        Vec2::splat(60.0)
    }
}

//每张图片拥有独立的命中区域，图标抬起时空出的地图区域可继续点选。
#[allow(clippy::too_many_arguments)]
pub(super) fn command_button(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    item: &Item,
    rect: Rect,
    arrow: bool,
    badge: Option<usize>,
    root: bool,
) -> Response {
    let locked = item
        .job
        .is_some_and(|job| world.job_staff_stats(world.viewer, job).0 == 0);
    let image = if item.image.ends_with("/manage_bulletins.png") && badge.is_some() {
        "stonehearth/ui/game/start_menu/images/manage_bulletins_active.png"
    } else {
        item.image
    };
    let id = Id::new(("menu_icon", root, item.image, item.job));
    let scale = rect.width() / icon_size(item).x;
    let ctx = ui.ctx();
    let sense = if locked {
        Sense::hover()
    } else {
        Sense::click()
    };
    let response = ui.interact(rect, id, sense);
    let hover = ctx.animate_bool_with_time(id.with("hover"), response.hovered() && !locked, 0.5);
    let painter = ui.painter();
    if let Some(icon) = tex.load_icon_variant(ctx, assets, image, if locked { 100 } else { 0 }) {
        let tint = Color32::from_white_alpha(if locked { 128 } else { 255 });
        paint_icon_contain(painter, rect, &icon, tint);
        if hover > 0.0 {
            paint_icon_contain(painter, rect, &icon, Color32::from_additive_luminance((102.0 * hover) as u8));
        }
    }
    if arrow
        && let Some(icon) = tex.get_or_load_icon(
            ctx,
            assets,
            "stonehearth/ui/game/start_menu/images/active_menu_arrow.png",
        )
    {
        let size = icon.size_vec2() * scale;
        let center = rect.center_bottom() + Vec2::new(0.0, 6.0 * scale - size.y * 0.5);
        painter.image(
            icon.id(),
            Rect::from_center_size(center, size),
            UV,
            Color32::WHITE,
        );
    }
    if let Some(count) = badge {
        paint_outlined_text(
            painter,
            rect.left_bottom() + Vec2::new(5.0 * scale, 0.0),
            Align2::LEFT_BOTTOM,
            &count.to_string(),
            control_font((17.0 * scale).max(12.0)),
            Color32::from_rgb(255, 192, 0),
            2.0 * scale,
        );
    }
    if response.hovered() && !item.key.is_empty() {
        paint_outlined_text(
            painter,
            rect.right_bottom() + Vec2::new(4.0, 6.0) * scale,
            Align2::RIGHT_BOTTOM,
            item.key,
            FontId::proportional((14.0 * scale).max(10.0)),
            Color32::WHITE,
            scale,
        );
    }
    let response = if locked {
        response
    } else {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    };
    response.on_hover_ui(|ui| {
        ui.strong(item.localized_title(world));
        if locked && let Some(job) = item.job {
            ui.label(lang::trf("ui.menu.requires_active", &[format_args!("{}", world.job_display_name(world.viewer, job))]));
        } else if !item.key.is_empty() {
            ui.label(item.key);
        }
    })
}
