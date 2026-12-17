use egui::{Align2, Area, Color32, Context, Id, Order, Pos2, Rect, Sense, Vec2};
use sh_assets::AssetDatabase;

use super::{BuildingVision, TerrainMode, TerrainVision, UndergroundMode};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use crate::ui_shell_kit::paint_outlined_text;

pub(super) const ART: &str = "stonehearth/ui/game/widgets/terrain_vision/images";

//按原版右下角顺序绘制建筑、地层、透视和魅力；窄屏把整行移到主栏上方。
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    view: &mut TerrainVision,
    height: i32,
    menu_right: f32,
    speed_left: f32,
    scale: f32,
) {
    let screen = ctx.screen_rect();
    let width = 234.0 * scale;
    let native_left = screen.right() - 300.0 * scale - width;
    let in_dock = menu_right + width + 5.0 * scale <= speed_left;
    let left = if in_dock {
        native_left.clamp(menu_right + 2.0 * scale, speed_left - width - 2.0 * scale)
    } else {
        screen.right() - width - 3.0 * scale
    };
    let bottom = screen.bottom() - if in_dock { 5.0 } else { 65.0 } * scale;
    let origin = Pos2::new(left, bottom - 55.0 * scale);
    let area = |id: &'static str, at| {
        Area::new(Id::new(id))
            .fixed_pos(at)
            .movable(false)
            .constrain(false)
            .order(Order::Background)
    };
    area("terrain_vision", origin).show(ctx, |ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(234.0, 55.0) * scale, Sense::hover());
        let mut x = rect.left();
        let bg = match view.building {
            BuildingVision::Normal => "building_normal",
            BuildingVision::Xray => "building_xray",
            BuildingVision::Flat => "building_rpg",
        };
        let slice = matches!(view.mode, TerrainMode::Slice(_));
        let underground = matches!(view.mode, TerrainMode::Underground(_));
        for (i, (image, label, active, tip)) in [
            (bg, "", false, "建筑视图 [V]：切换墙壁和屋顶的可见性"),
            (
                if slice { "clip" } else { "normal" },
                "切层",
                slice,
                "地形切层 [\\]：查看指定高度以下的世界",
            ),
            (
                if underground { "clip" } else { "xray" },
                "透视",
                underground,
                "地下透视 [X]：查看巷道、洞壁与坑底",
            ),
            (
                if view.appeal_enabled {
                    "heatmap_button"
                } else {
                    "heatmap_button_disabled"
                },
                "魅力",
                view.appeal_enabled,
                "魅力视图：查看居民眼中周围环境的吸引力",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(52.0, 55.0) * scale);
            let click = image_control(ui, tex, assets, r, image, tip);
            if !label.is_empty() {
                paint_outlined_text(
                    ui.painter(),
                    r.center() + egui::vec2(1.5, 6.0) * scale,
                    Align2::CENTER_CENTER,
                    label,
                    control_font(15.0 * scale),
                    if active {
                        Color32::from_rgb(255, 192, 0)
                    } else {
                        Color32::from_gray(170)
                    },
                    scale,
                );
            }
            if click {
                match i {
                    0 => view.cycle_buildings(),
                    1 => view.toggle_slice(height),
                    2 => view.toggle_underground(None),
                    _ => view.appeal_enabled = !view.appeal_enabled,
                }
            }
            x += if i == 0 { 66.0 } else { 56.0 } * scale;
        }
    });
    match view.mode {
        TerrainMode::Slice(current) => {
            let size = egui::vec2(78.0, 177.0) * scale;
            let pos = egui::pos2(
                left + (66.0 + 26.0 - 39.0) * scale,
                bottom - 60.0 * scale - size.y,
            );
            area("terrain_slice_controls", pos).show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
                let x = rect.center().x - 25.0 * scale;
                for (y, asset, tip, up, single) in [
                    (4.0, "clip_up", "向上切一层（右方括号）", true, false),
                    (
                        35.0,
                        "clip_up_single",
                        "向上切一格（Ctrl + 右方括号）",
                        true,
                        true,
                    ),
                    (
                        111.0,
                        "clip_down_single",
                        "向下切一格（Ctrl + 左方括号）",
                        false,
                        true,
                    ),
                    (142.0, "clip_down", "向下切一层（左方括号）", false, false),
                ] {
                    let r = Rect::from_min_size(
                        egui::pos2(x, rect.top() + y * scale),
                        egui::vec2(50.0, 31.0) * scale,
                    );
                    if image_control(ui, tex, assets, r, asset, tip) {
                        view.change_height(up, single, height);
                    }
                }
                let r = Rect::from_min_size(
                    rect.min + egui::vec2(4.0, 66.0) * scale,
                    egui::vec2(70.0, 45.0) * scale,
                );
                ui.painter().rect_filled(r, 0.0, Color32::BLACK);
                ui.painter().text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    format!("{current}m"),
                    control_font(22.0 * scale),
                    Color32::from_rgb(255, 114, 0),
                );
            });
        }
        TerrainMode::Underground(current) => {
            let size = egui::vec2(66.0, 76.0) * scale;
            area(
                "terrain_xray_controls",
                egui::pos2(left + 115.0 * scale, bottom - 60.0 * scale - size.y),
            )
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
                for (i, (mode, label)) in [
                    (UndergroundMode::Full, "完整"),
                    (UndergroundMode::Flat, "平面"),
                ]
                .into_iter()
                .enumerate()
                {
                    let r = Rect::from_min_size(
                        rect.min + egui::vec2(4.0, 4.0 + 34.0 * i as f32) * scale,
                        egui::vec2(58.0, 32.0) * scale,
                    );
                    let resp = ui.interact(r, ui.id().with(i), Sense::click());
                    ui.painter().rect_filled(r, 0.0, Color32::BLACK);
                    let color = if mode == current {
                        Color32::from_rgb(255, 192, 0)
                    } else if resp.hovered() {
                        Color32::WHITE
                    } else {
                        Color32::LIGHT_GRAY
                    };
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        label,
                        control_font(18.0 * scale),
                        color,
                    );
                    if resp.clicked() {
                        view.toggle_underground(Some(mode));
                    }
                }
            });
        }
        _ => {}
    }
    if view.appeal_enabled {
        view.probe.draw_readout(ctx, tex, assets);
    }
}

//贴图在按钮实际矩形中居中显示，悬停亮度使用原版样式数值。
fn image_control(
    ui: &mut egui::Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    rect: Rect,
    name: &str,
    tip: &str,
) -> bool {
    let response = ui.interact(rect, ui.id().with(name), Sense::click());
    let path = format!("{ART}/{name}.png");
    let texture = if response.hovered() {
        tex.bright_icon(ui.ctx(), assets, &path)
    } else {
        tex.get_or_load_icon(ui.ctx(), assets, &path)
    };
    if let Some(texture) = texture {
        let natural = texture.size_vec2();
        let size = natural * (rect.width() / natural.x).min(rect.height() / natural.y);
        ui.painter().image(
            texture.id(),
            Rect::from_center_size(rect.center(), size),
            Rect::from_min_size(Pos2::ZERO, Vec2::splat(1.0)),
            Color32::WHITE,
        );
    }
    response.on_hover_text(tip).clicked()
}
