mod fonts;
mod input;
mod surface;
mod window;

use egui::{Align2, Color32, Context, FontId, Painter, Pos2, Rect, Response, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::AssetDatabase;

use crate::ui_assets::UiTextures;
pub use fonts::{blueprint_font, configure_egui_style, control_font, drawing_font, script_font};
pub use input::{checkbox, radio, slider};
pub(crate) use surface::border_image;
pub(crate) use window::{fitted_area, fitted_modal, fitted_modal_at, window_content};
pub use window::{WindowPosition, game_modal, game_window};

const BORDER: [f32; 4] = [9.0, 9.0, 9.0, 13.0];

//先扣除另一侧滚动条的占位，只在内容确实超出的方向接收滚轮。
pub(crate) fn scroll_axes(content: Vec2, view: Vec2, bar: f32) -> [bool; 2] {
    let horizontal = content.x > view.x;
    let vertical = content.y > view.y;
    [
        horizontal || (vertical && content.x > view.x - bar),
        vertical || (horizontal && content.y > view.y - bar),
    ]
}

//鼠标进入一个可操作项时只播一次，停留期间不重复触发。
pub(crate) fn hover_sound(response: &egui::Response, actions: &mut crate::ui::UiActions) {
    let hovered = response.hovered();
    let id = response.id.with("ui_hover");
    let entered = response.ctx.data_mut(|data| {
        let previous = data.get_temp::<bool>(id).unwrap_or(false);
        if previous != hovered {
            data.insert_temp(id, hovered);
        }
        hovered && !previous
    });
    if entered {
        actions.sfx.push(crate::audio::SfxKind::UiHover);
    }
}

//地图工具提示只参与绘制，鼠标可直接拖过提示框继续选择地块。
pub fn tool_tip(ctx: &Context, screen: Rect, title: &str, instructions: &str) {
    let width = screen.width().min(564.0);
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, "map_tool_tip".into()));
    let body = painter.layout(
        instructions.to_owned(),
        FontId::proportional(16.0),
        Color32::WHITE,
        (width - 34.0).max(1.0),
    );
    let rect = Rect::from_min_size(
        pos2(
            screen.center().x - width * 0.5,
            screen.top() + 80.0_f32.min(screen.height() * 0.1),
        ),
        vec2(width, 72.0 + body.size().y),
    );
    painter.rect(
        rect,
        0.0,
        Color32::from_black_alpha(204),
        egui::Stroke::new(3.0_f32, Color32::BLACK),
        egui::StrokeKind::Inside,
    );
    outlined(
        &painter,
        rect.center_top() + vec2(0.0, 17.0),
        Align2::CENTER_TOP,
        title,
        control_font(24.0),
        Color32::from_rgb(255, 192, 0),
        Color32::BLACK,
    );
    let pos = pos2(rect.center().x - body.size().x * 0.5, rect.top() + 54.0);
    painter.galley(pos, body, Color32::WHITE);
}

//按屏幕实际字号与字形特性绘制原版石炉描边：亮边黑字用 1px 浮雕底光，中文用锐利细描边，纯 ASCII/Grobold 数值用完整八向描边。
pub(crate) fn outlined(painter: &Painter, pos: Pos2, align: Align2, text: &str, font: FontId, color: Color32, edge: Color32) {
    let default_px = if edge == Color32::TRANSPARENT {
        0.0
    } else if font.size >= 24.0 {
        2.0
    } else if font.size >= 15.0 {
        1.5
    } else {
        1.0
    };
    outlined_with_width(painter, pos, align, text, font, color, edge, default_px);
}

//按指定像素描边宽度绘制清晰文字，兼顾 Grobold 数字厚黑描边与中文小字锐利不糊。
#[allow(clippy::too_many_arguments)]
pub(crate) fn outlined_with_width(
    painter: &Painter,
    pos: Pos2,
    align: Align2,
    text: &str,
    mut font: FontId,
    color: Color32,
    edge: Color32,
    outline_px: f32,
) {
    let layer = painter.ctx().layer_transform_to_global(painter.layer_id()).unwrap_or_default();
    font.size *= layer.scaling;
    let galley = painter.layout_no_wrap(text.to_owned(), font, color);
    use egui::emath::GuiRounding;
    let origin = align.anchor_size(layer * pos, galley.size()).min.round_to_pixels(painter.pixels_per_point());
    let paint = |mut shape: egui::Shape| {
        if layer != egui::emath::TSTransform::IDENTITY {
            shape.transform(layer.inverse());
        }
        painter.add(shape);
    };
    if edge != Color32::TRANSPARENT && outline_px > 0.05 {
        let is_light_bevel = color.r() < 80 && color.g() < 80 && color.b() < 80
            && (edge.r() > 110 || edge.g() > 110 || edge.b() > 110);
        let has_non_ascii = !text.is_ascii();
        if is_light_bevel {
            //金属/金色按钮上的黑字仅保留 1px 下方浮雕高光，杜绝八向亮晕把中文笔画糊成一团。
            let dy = (1.0 * layer.scaling).clamp(1.0, 1.5);
            paint(egui::Shape::galley_with_override_text_color(
                origin + vec2(0.0, dy),
                galley.clone(),
                edge,
            ));
        } else if has_non_ascii {
            //中文标题与提示字采用紧凑 1px 四向黑边 + 右下微阴影，保持清晰锐利不粘连笔画。
            let d = (outline_px.min(1.15) * layer.scaling).clamp(1.0, 1.25);
            for (dx, dy) in [(-d, 0.0), (d, 0.0), (0.0, -d), (0.0, d), (d, d)] {
                paint(egui::Shape::galley_with_override_text_color(
                    origin + vec2(dx, dy),
                    galley.clone(),
                    edge,
                ));
            }
        } else {
            //纯 ASCII / 原版 Grobold 数值保持完整八方向硬黑描边。
            let d = (outline_px * layer.scaling).clamp(1.0, 2.5);
            for (dx, dy) in [
                (-d, -d), (0.0, -d), (d, -d),
                (-d, 0.0),           (d, 0.0),
                (-d,  d), (0.0,  d), (d,  d),
            ] {
                paint(egui::Shape::galley_with_override_text_color(
                    origin + vec2(dx, dy),
                    galley.clone(),
                    edge,
                ));
            }
        }
    }
    paint(egui::Shape::galley(origin, galley, color));
}

// 原版石炉进度条配色与样式（对齐 base.less .ui-progressbar / citizens.less .expBar / unit_frame.less / titanstorm.less）
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VanillaBarStyle {
    Meter,
    Exp,
    Health,
    Warn,
    Danger,
}

// 使用原版石炉硬黑边凹槽与 progressbar/meter.png 九宫格绘制进度条（无圆角现代样式）
#[allow(clippy::too_many_arguments)]
pub fn paint_vanilla_progress_bar(
    painter: &Painter,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    rect: Rect,
    fraction: f32,
    style: VanillaBarStyle,
    label: Option<&str>,
) {
    let frac = fraction.clamp(0.0, 1.0);
    let border_w = if rect.height() >= 18.0 { 2.5_f32 } else if rect.height() >= 11.0 { 2.0_f32 } else { 1.5_f32 };
    let track_col = match style {
        VanillaBarStyle::Meter => Color32::from_rgb(0x40, 0x3c, 0x33),
        _ => Color32::from_rgb(0x1f, 0x28, 0x2e),
    };
    painter.rect_filled(rect, 0.0, track_col);
    let inner = rect.shrink(border_w);
    if inner.is_positive() && frac > 0.001 {
        let fill_w = (inner.width() * frac).max(1.0);
        let fill_r = Rect::from_min_size(inner.min, vec2(fill_w, inner.height()));
        if style == VanillaBarStyle::Meter
            && let Some(meter) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/root/css/images/progressbar/meter.png")
        {
            crate::ui_shell_kit::paint_nine_slice(
                painter,
                fill_r,
                &meter,
                [5.0, 5.0, 5.0, 10.0],
                (inner.height() / 24.0).clamp(0.45, 1.0),
                Color32::WHITE,
            );
        } else {
            let (base, sheen, shade) = match style {
                VanillaBarStyle::Meter => (
                    Color32::from_rgb(0x3c, 0x62, 0xc8),
                    Color32::from_rgb(0x6e, 0x98, 0xf0),
                    Color32::from_rgb(0x28, 0x42, 0x8e),
                ),
                VanillaBarStyle::Exp => (
                    Color32::from_rgb(0x7b, 0xa4, 0x2d),
                    Color32::from_rgb(0xa4, 0xd0, 0x4e),
                    Color32::from_rgb(0x58, 0x78, 0x1e),
                ),
                VanillaBarStyle::Health => (
                    Color32::from_rgb(0x42, 0xb8, 0x36),
                    Color32::from_rgb(0x76, 0xdf, 0x62),
                    Color32::from_rgb(0x2a, 0x82, 0x22),
                ),
                VanillaBarStyle::Warn => (
                    Color32::from_rgb(0xdc, 0x98, 0x26),
                    Color32::from_rgb(0xf4, 0xc4, 0x56),
                    Color32::from_rgb(0x9e, 0x68, 0x14),
                ),
                VanillaBarStyle::Danger => (
                    Color32::from_rgb(0xb8, 0x36, 0x2c),
                    Color32::from_rgb(0xe0, 0x5c, 0x4e),
                    Color32::from_rgb(0x82, 0x20, 0x1a),
                ),
            };
            painter.rect_filled(fill_r, 0.0, base);
            let h_top = (fill_r.height() * 0.28).clamp(1.0, 4.0);
            painter.rect_filled(Rect::from_min_size(fill_r.min, vec2(fill_r.width(), h_top)), 0.0, sheen);
            let h_bot = (fill_r.height() * 0.22).clamp(1.0, 3.0);
            painter.rect_filled(
                Rect::from_min_max(pos2(fill_r.left(), fill_r.bottom() - h_bot), fill_r.max),
                0.0,
                shade,
            );
        }
    }
    painter.rect_stroke(
        rect,
        0.0,
        egui::Stroke::new(border_w, Color32::BLACK),
        egui::StrokeKind::Inside,
    );
    if let Some(txt) = label
        && !txt.is_empty()
    {
        let fsize = (rect.height() - border_w * 2.0 - 2.0).clamp(10.5, 15.0);
        outlined_with_width(
            &painter.with_clip_rect(inner),
            rect.center() - vec2(0.0, 0.5),
            Align2::CENTER_CENTER,
            txt,
            control_font(fsize),
            Color32::WHITE,
            Color32::BLACK,
            1.2,
        );
    }
}

// 流式排版版原版石炉进度条控件（直接替代默认蓝色 egui::ProgressBar）
pub fn vanilla_progress_bar(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    size: Vec2,
    fraction: f32,
    style: VanillaBarStyle,
    label: Option<&str>,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        paint_vanilla_progress_bar(ui.painter(), ui.ctx(), tex, assets, rect, fraction, style, label);
    }
    resp
}

//按钮和页签各自使用原版边框宽度、背景取样和文字色。
fn control(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    label: &str,
    size: Vec2,
    active: bool,
    tab: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        let (path, source, widths, fg, stroke) = match (tab, active) {
            (false, false) => (
                "button",
                BORDER,
                BORDER,
                Color32::BLACK,
                Color32::from_rgb(157, 168, 176),
            ),
            (false, true) => (
                "button_gold",
                BORDER,
                BORDER,
                Color32::BLACK,
                Color32::from_rgb(239, 215, 100),
            ),
            (true, active) => (
                if active { "tab_active" } else { "tab" },
                [9., 9., 9., 17.],
                [8., 8., 8., 17.],
                if active {
                    Color32::from_rgb(255, 192, 0)
                } else {
                    Color32::from_rgb(173, 136, 22)
                },
                Color32::BLACK,
            ),
        };
        let path = format!("stonehearth/ui/root/css/images/gui/{path}.png");
        if let Some(texture) = tex.get_or_load_icon(ui.ctx(), assets, &path) {
            border_image(ui.painter(), rect, &texture, source, widths, 10.0, Color32::WHITE);
            let hover = ui.ctx().animate_bool_with_time(
                response.id.with("brightness"),
                response.hovered() && ui.is_enabled(),
                0.50,
            );
            if hover > 0.0
                && let Some(bright) = tex.bright_icon(ui.ctx(), assets, &path)
            {
                border_image(
                    ui.painter(),
                    rect,
                    &bright,
                    source,
                    widths,
                    10.0,
                    Color32::from_white_alpha((hover * 255.0) as u8),
                );
            }
        }
        let clip = rect.shrink2(vec2(8.0, 2.0)).intersect(ui.clip_rect());
        let mut size = if rect.height() < 40.0 { 14.5 } else { 19.0 };
        let measured = ui.painter().layout_no_wrap(label.to_owned(), control_font(size), fg).size().x;
        if measured > clip.width().max(1.0) {
            size = (size * (clip.width() / measured)).clamp(11.0, size);
        }
        outlined(
            &ui.painter().with_clip_rect(clip),
            rect.center() - vec2(0.0, 1.5),
            Align2::CENTER_CENTER,
            label,
            control_font(size),
            fg,
            stroke,
        );
    }
    response
}

//绘制金属按钮，激活状态切换为原版金色素材。
pub fn skin_button(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    label: &str,
    size: Vec2,
    selected: bool,
) -> Response {
    control(ui, tex, assets, label, size, selected, false)
}

//原版资源包中的 50×50 九宫格按钮配色。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SkinButtonStyle {
    Metal,
    Gold,
    Green,
    Warn,
    Red,
    Blue,
}

//按石炉原版按钮九宫格贴图与描边字绘制多配色按钮，紧凑尺寸自动收缩字号防止中文裁切。
pub fn skin_button_variant(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    label: &str,
    size: Vec2,
    style: SkinButtonStyle,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        let (file, fg, stroke) = match style {
            SkinButtonStyle::Metal => ("button", Color32::BLACK, Color32::from_rgb(157, 168, 176)),
            SkinButtonStyle::Gold => ("button_gold", Color32::BLACK, Color32::from_rgb(239, 215, 100)),
            SkinButtonStyle::Green => ("button_ok", Color32::WHITE, Color32::from_rgb(20, 44, 22)),
            SkinButtonStyle::Warn => ("button_warn", Color32::BLACK, Color32::from_rgb(244, 206, 98)),
            SkinButtonStyle::Red => ("button_red", Color32::WHITE, Color32::from_rgb(48, 12, 12)),
            SkinButtonStyle::Blue => ("button_blue", Color32::WHITE, Color32::from_rgb(18, 36, 56)),
        };
        let path = format!("stonehearth/ui/root/css/images/gui/{file}.png");
        let tint = if ui.is_enabled() {
            Color32::WHITE
        } else {
            Color32::from_rgba_unmultiplied(150, 150, 150, 180)
        };
        if let Some(texture) = tex.get_or_load_icon(ui.ctx(), assets, &path) {
            border_image(ui.painter(), rect, &texture, BORDER, BORDER, 10.0, tint);
            let hover = ui.ctx().animate_bool_with_time(
                response.id.with("brightness"),
                response.hovered() && ui.is_enabled(),
                0.25,
            );
            if hover > 0.0
                && let Some(bright) = tex.bright_icon(ui.ctx(), assets, &path)
            {
                border_image(
                    ui.painter(),
                    rect,
                    &bright,
                    BORDER,
                    BORDER,
                    10.0,
                    Color32::from_white_alpha((hover * 255.0) as u8),
                );
            }
        }
        let clip = rect.shrink2(vec2(8.0, 2.0)).intersect(ui.clip_rect());
        let mut font_px = if rect.height() < 32.0 {
            13.0
        } else if rect.height() < 40.0 {
            14.5
        } else {
            18.5
        };
        let text_fg = if ui.is_enabled() { fg } else { Color32::from_gray(150) };
        let measured = ui.painter().layout_no_wrap(label.to_owned(), control_font(font_px), text_fg).size().x;
        if measured > clip.width().max(1.0) {
            font_px = (font_px * (clip.width() / measured)).clamp(11.0, font_px);
        }
        outlined(
            &ui.painter().with_clip_rect(clip),
            rect.center() - vec2(0.0, 1.5),
            Align2::CENTER_CENTER,
            label,
            control_font(font_px),
            text_fg,
            stroke,
        );
    }
    response
}

//石炉原版九宫格按钮底框 + 居中图标（用于模组排序箭头、文件夹与快捷工具图标）。
#[allow(clippy::too_many_arguments)]
pub fn skin_icon_button(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    icon_path: &str,
    size: Vec2,
    style: SkinButtonStyle,
    enabled: bool,
    tip: &str,
) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let response = if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    };
    if ui.is_rect_visible(rect) {
        let file = match style {
            SkinButtonStyle::Metal => "button",
            SkinButtonStyle::Gold => "button_gold",
            SkinButtonStyle::Green => "button_ok",
            SkinButtonStyle::Warn => "button_warn",
            SkinButtonStyle::Red => "button_red",
            SkinButtonStyle::Blue => "button_blue",
        };
        let bg_path = format!("stonehearth/ui/root/css/images/gui/{file}.png");
        let tint = if enabled {
            Color32::WHITE
        } else {
            Color32::from_rgba_unmultiplied(136, 136, 136, 165)
        };
        if let Some(bg) = tex.get_or_load_icon(ui.ctx(), assets, &bg_path) {
            let edges = [6.0, 6.0, 6.0, 9.0];
            border_image(ui.painter(), rect, &bg, BORDER, edges, 10.0, tint);
            if enabled && response.hovered()
                && let Some(bright) = tex.bright_icon(ui.ctx(), assets, &bg_path)
            {
                border_image(ui.painter(), rect, &bright, BORDER, edges, 10.0, Color32::WHITE);
            }
        }
        if let Some(icon) = tex.get_or_load_icon(ui.ctx(), assets, icon_path) {
            let inner = rect.shrink2(vec2(5.0, 5.0));
            let isz = icon.size_vec2();
            let sc = (inner.width() / isz.x.max(1.0)).min(inner.height() / isz.y.max(1.0));
            let dst = Rect::from_center_size(inner.center() - vec2(0.0, 1.0), isz * sc);
            ui.painter().image(
                icon.id(),
                dst,
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                tint,
            );
        }
    }
    response.on_hover_text(tip)
}

//绘制石炉原版分类小标题条（flatTitle.png 凹槽木纹底 + 金色黑描边字）。
pub fn skin_section_bar(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    title: &str,
) {
    let w = ui.available_width().max(60.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 28.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        if let Some(bg) = tex.get_or_load_icon(
            ui.ctx(),
            assets,
            "stonehearth/ui/root/css/images/gui/flatTitle.png",
        ) {
            let cuts = [9.0, 9.0, 9.0, 9.0];
            border_image(ui.painter(), rect, &bg, cuts, cuts, 8.0, Color32::WHITE);
        } else {
            ui.painter().rect_filled(rect, 0.0, Color32::from_rgb(76, 66, 48));
        }
        outlined(
            &ui.painter().with_clip_rect(rect.shrink2(vec2(6.0, 1.0)).intersect(ui.clip_rect())),
            rect.left_center() + vec2(10.0, -0.5),
            Align2::LEFT_CENTER,
            title,
            control_font(14.5),
            Color32::from_rgb(255, 204, 58),
            Color32::BLACK,
        );
    }
}

//列表行使用连续内边框，任意行宽或缩放下都只绘制一圈。
pub fn paint_skin_row(
    ui: &Ui,
    rect: Rect,
    selected: bool,
    hovered: bool,
    even: bool,
) {
    let fill = if selected {
        Color32::from_rgb(122, 98, 54)
    } else if hovered {
        Color32::from_rgb(78, 68, 52)
    } else if even {
        Color32::from_rgb(48, 43, 36)
    } else {
        Color32::from_rgb(40, 36, 30)
    };
    ui.painter().rect_filled(rect, 0.0, fill);
    if selected || hovered {
        selection_frame(ui, rect, selected);
    }
}

//列表行与物品格共用内描边，四条边都落在屏幕整像素边界上。
pub(crate) fn selection_frame(ui: &Ui, rect: Rect, selected: bool) {
    use egui::emath::GuiRounding;
    let painter = ui.painter();
    let layer = ui.ctx().layer_transform_to_global(painter.layer_id()).unwrap_or_default();
    let ppp = painter.pixels_per_point();
    let global = layer * rect;
    let snapped = Rect::from_min_max(global.min.round_to_pixels(ppp), global.max.round_to_pixels(ppp));
    let density = ppp * layer.scaling;
    let width = (if selected { 2.0 } else { 1.0 } * density).round().max(1.0) / density;
    let color = if selected { Color32::from_rgb(237, 190, 84) } else { Color32::from_rgb(150, 131, 92) };
    painter.rect_stroke(layer.inverse() * snapped, 0.0, egui::Stroke::new(width, color), egui::StrokeKind::Inside);
}

//绘制原版选项页签。
pub fn skin_tab(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    label: &str,
    size: Vec2,
    active: bool,
) -> Response {
    control(ui, tex, assets, label, size, active, true)
}
