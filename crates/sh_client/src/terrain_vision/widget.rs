use sh_assets::i18n as lang;
use egui::{Align2, Area, Color32, Context, Id, Order, Pos2, Rect, Sense, Vec2};
use sh_assets::AssetDatabase;

use super::{BuildingVision, TerrainMode, TerrainVision, UndergroundMode};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use crate::ui_shell_kit::{paint_icon_contain, paint_outlined_text};

pub(super) const ART: &str = "stonehearth/ui/game/widgets/terrain_vision/images";

const BUTTON: f32 = 55.0;
const STEP: f32 = BUTTON + 4.0;
pub(crate) const DOCK_WIDTH: f32 = STEP * 4.0 + BUTTON;

//视图按钮和弹出面板共用同一组屏幕坐标，漫步由主窗口接管输入。
pub fn draw(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    view: &mut TerrainVision,
    height: i32,
    left: f32,
    scale: f32,
    walk_tip: &str,
    settings: &crate::settings::GameSettings,
) -> bool {
    use crate::settings::hotkeys::{CAMERA, Command};
    use super::appeal::Layer;
    let mut walk = false;
    let surveys = assets.vanilla.constants.heatmaps.is_some();
    let origin = Pos2::new(left, ctx.screen_rect().bottom() - (BUTTON + 5.0) * scale);
    let area = |id: &'static str, at| {
        Area::new(Id::new(id))
            .fixed_pos(at)
            .movable(false)
            .constrain(false)
            .order(Order::Background)
    };
    let buttons = area("terrain_vision", origin).show(ctx, |ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(DOCK_WIDTH, BUTTON) * scale, Sense::hover());
        let buttons: [Rect; 5] = std::array::from_fn(|i| {
            let pos = rect.min + egui::vec2(i as f32 * STEP * scale, 0.0);
            Rect::from_min_size(pos, Vec2::splat(BUTTON * scale))
        });
        let bg = match view.building {
            BuildingVision::Normal => "building_normal",
            BuildingVision::Xray => "building_xray",
            BuildingVision::Flat => "building_rpg",
        };
        let slice = matches!(view.mode, TerrainMode::Slice(_));
        let underground = matches!(view.mode, TerrainMode::Underground(_));
        let tip = |id: &'static str, command| lang::trf(id, &[format_args!("{}", settings.shown_key(CAMERA, command))]);
        let building_tip = tip("client.terrain_vision.building_view_v_toggle_visibility", Command::BuildingView);
        let slice_tip = tip("client.terrain_vision.slice_view_show_world_below", Command::Slice);
        let underground_tip = tip("client.terrain_vision.underground_perspective_x_look_alleys", Command::Underground);
        for (i, (image, label, active, tip)) in [
            (bg, "", false, building_tip.as_str()),
            (
                if slice { "clip" } else { "normal" },
                lang::tr("client.terrain_vision.decoration"),
                slice,
                slice_tip.as_str(),
            ),
            (
                if underground { "clip" } else { "xray" },
                lang::tr("client.terrain_vision.perspective"),
                underground,
                underground_tip.as_str(),
            ),
            (
                if view.appeal_enabled {
                    "heatmap_button"
                } else {
                    "heatmap_button_disabled"
                },
                lang::tr(match view.probe.layer {
                    Layer::Appeal => "client.terrain_vision.charm",
                    Layer::Ore => "ace_ore",
                    Layer::Wilderness => "ace_wild",
                }),
                view.appeal_enabled,
                lang::tr(if surveys { "ace_map_tip" } else { "client.terrain_vision.charm_view_see_attraction_surrounding" }),
            ),
            ("rpg", lang::tr("client.walk.label"), false, walk_tip),
        ]
        .into_iter()
        .enumerate()
        {
            let r = buttons[i];
            let click = image_control(ui, tex, assets, r, image, tip);
            if !label.is_empty() {
                paint_outlined_text(
                    ui.painter(),
                    r.center() + egui::vec2(0.0, 10.0) * scale,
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
                    3 => match (view.appeal_enabled, surveys, view.probe.layer) {
                        (true, true, Layer::Appeal) => view.probe.layer = Layer::Ore,
                        (true, true, Layer::Ore) => view.probe.layer = Layer::Wilderness,
                        _ => {
                            view.appeal_enabled = !view.appeal_enabled;
                            view.probe.layer = Layer::Appeal;
                        }
                    },
                    _ => walk = true,
                }
            }
        }
        buttons
    }).inner;
    let above = |button: Rect, size: Vec2| {
        button.center_top() - egui::vec2(size.x * 0.5, size.y + 5.0 * scale)
    };
    match view.mode {
        TerrainMode::Slice(current) => {
            let size = egui::vec2(78.0, 177.0) * scale;
            area("terrain_slice_controls", above(buttons[1], size)).show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
                let x = rect.left() + 4.0 * scale;
                for (y, asset, tip, up, single) in [
                    (4.0, "clip_up", lang::tr("client.terrain_vision.slash_up_right_square_brackets"), true, false),
                    (
                        35.0,
                        "clip_up_single",
                        lang::tr("client.terrain_vision.cut_up_ctrl_right_square"),
                        true,
                        true,
                    ),
                    (
                        111.0,
                        "clip_down_single",
                        lang::tr("client.terrain_vision.cut_down_ctrl_left_square"),
                        false,
                        true,
                    ),
                    (142.0, "clip_down", lang::tr("client.terrain_vision.cut_down_one_layer_left"), false, false),
                ] {
                    let r = Rect::from_min_size(
                        egui::pos2(x, rect.top() + y * scale),
                        egui::vec2(70.0, 31.0) * scale,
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
            area("terrain_xray_controls", above(buttons[2], size)).show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(150));
                for (i, (mode, label)) in [
                    (UndergroundMode::Full, lang::tr("client.terrain_vision.full")),
                    (UndergroundMode::Flat, lang::tr("client.terrain_vision.plane")),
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
    walk
}

//贴图在按钮实际矩形中居中显示，悬停亮度使用样式数值。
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
        //魅力图标上方有十像素透明边，向上挪出标签位置，保留完整的点击区域。
        let image = if name.starts_with("heatmap_button") {
            rect.translate(egui::vec2(0.0, -8.0 * rect.height() / BUTTON))
        } else { rect };
        paint_icon_contain(ui.painter(), image, &texture, Color32::WHITE);
    }
    response.on_hover_text(tip).clicked()
}
