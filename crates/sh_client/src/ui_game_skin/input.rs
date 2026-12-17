use egui::{Align2, Color32, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use sh_assets::AssetDatabase;

use super::outlined;
use crate::ui_assets::UiTextures;

//八行复选框精灵表包含未选、选中及各自的悬停、按下、禁用状态。
pub fn checkbox(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    label: &str,
    value: &mut bool,
) -> egui::Response {
    choice(ui, tex, assets, label, value, false)
}

//单选框切换为指定选项，保留原版单选框的独立图案。
pub fn radio(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    label: &str,
    value: &mut bool,
    option: bool,
) -> Response {
    let mut selected = *value == option;
    let response = choice(ui, tex, assets, label, &mut selected, true);
    if response.changed() {
        *value = option;
    }
    response
}

//选择控件按 input.less 的顺序裁剪各个状态，图集每行显示为 32 像素。
fn choice(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    label: &str,
    value: &mut bool,
    radio: bool,
) -> Response {
    let font = egui::FontId::proportional(14.0);
    let text = ui.painter().layout_no_wrap(label.to_owned(), font, Color32::WHITE);
    let width = if label.is_empty() { 32.0 } else { 36.0 + text.size().x };
    let (rect, mut response) = ui.allocate_exact_size(vec2(width.min(ui.available_width()), 32.0), Sense::click());
    if response.clicked() && (!radio || !*value) {
        *value = radio || !*value;
        response.mark_changed();
    }
    let state = if !ui.is_enabled() {
        3
    } else if response.is_pointer_button_down_on() {
        2
    } else if response.hovered() || response.has_focus() {
        1
    } else {
        0
    };
    let row = (state + if *value { 4 } else { 0 }) as f32;
    let image = if radio {
        "stonehearth/ui/root/css/images/input/radio.png"
    } else {
        "stonehearth/ui/root/css/images/input/checkbox.png"
    };
    if let Some(img) = tex.get_or_load_icon(ui.ctx(), assets, image) {
        ui.painter().image(
            img.id(),
            Rect::from_min_size(rect.min, Vec2::splat(32.0)),
            Rect::from_min_max(pos2(0.0, row / 8.0), pos2(1.0, (row + 1.0) / 8.0)),
            Color32::WHITE,
        );
    }
    if !label.is_empty() {
        outlined(
            ui.painter(),
            rect.left_center() + vec2(36.0, 0.0),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14.0),
            if response.hovered() || response.has_focus() {
                Color32::from_rgb(255, 237, 140)
            } else {
                Color32::WHITE
            },
            Color32::BLACK,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

//jQuery UI 的滑轨为四像素高的黑槽，金色滑块四周有三像素黑边。
pub fn slider(
    ui: &mut Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    display: impl Fn(f32) -> String,
) -> Response {
    let width = ui.available_width().max(1.0);
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, 48.0), Sense::click_and_drag());
    let left = rect.left() + 10.5;
    let right = (rect.right() - 10.5).max(left + 1.0);
    let old = *value;
    if (response.clicked() || response.is_pointer_button_down_on())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let t = ((pointer.x - left) / (right - left)).clamp(0.0, 1.0);
        *value = (*range.start() + ((egui::lerp(range.clone(), t) - range.start()) / step).round() * step)
            .clamp(*range.start(), *range.end());
        response.request_focus();
    }
    if response.has_focus() {
        let delta = ui.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) as i8
                - i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) as i8
        });
        *value = (*value + step * f32::from(delta)).clamp(*range.start(), *range.end());
    }
    if old != *value {
        response.mark_changed();
    }
    let y = rect.bottom() - 9.0;
    let track = Rect::from_min_max(pos2(left, y - 4.0), pos2(right, y + 4.0));
    let painter = ui.painter();
    painter.rect(
        track,
        0.0,
        Color32::BLACK,
        Stroke::new(2.0_f32, Color32::from_rgb(66, 61, 55)),
        StrokeKind::Inside,
    );
    let x = egui::lerp(left..=right, egui::remap_clamp(*value, range, 0.0..=1.0));
    painter.rect(
        Rect::from_center_size(pos2(x, y), vec2(21.0, 12.0)),
        0.0,
        Color32::from_rgb(255, 192, 0),
        Stroke::new(3.0_f32, Color32::BLACK),
        StrokeKind::Inside,
    );
    outlined(
        painter,
        rect.left_top(),
        Align2::LEFT_TOP,
        label,
        FontId::proportional(14.0),
        Color32::WHITE,
        Color32::BLACK,
    );
    outlined(
        painter,
        rect.right_top(),
        Align2::RIGHT_TOP,
        &display(*value),
        FontId::proportional(14.0),
        Color32::WHITE,
        Color32::BLACK,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}
