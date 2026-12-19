use egui::{Align2, Color32, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sh_assets::AssetDatabase;

use super::{IMAGES, INK, fitted_font_size, label};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use crate::ui_hud::skin;

//拒批章排在说明之后，按旋转后的外框占用高度，文字不会穿过印章。
pub(super) fn denied(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase) {
    let width = ui.available_width();
    let wrap_w = (width - 40.0).min(216.0);
    let caption = label("denied");
    let font = fitted_font_size(ui, &caption, control_font, wrap_w, 17.5, 13.0);
    let tint = Color32::from_rgb(255, 224, 174);
    let text = ui.painter().layout(caption, control_font(font), tint, wrap_w);
    let size = vec2(wrap_w + 24.0, text.size().y + 18.0);
    //短窗口先减小倾斜角，尽量让整枚印章落在可视范围内。
    let angle = -((ui.available_height() - size.y - 8.0) / size.x).clamp(0.0, 8.0_f32.to_radians());
    let rotate = egui::emath::Rot2::from_angle(angle);
    let height = (size.x * angle.sin().abs() + size.y * angle.cos()).ceil() + 2.0;
    ui.add_space(((ui.available_height() - height) * 0.5).max(4.0));
    let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let center = area.center();
    let painter = ui.painter();
    if let Some(img) = tex.get_or_load_icon(ui.ctx(), assets, &format!("{IMAGES}/approved_stamp.png")) {
        let mut mesh = egui::Mesh::with_texture(img.id());
        mesh.add_rect_with_uv(
            Rect::from_center_size(center, size),
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::from_white_alpha(224),
        );
        for v in &mut mesh.vertices {
            v.pos = center + rotate * (v.pos - center);
        }
        painter.add(mesh);
    }
    let origin = center - rotate * (text.size() * 0.5);
    painter.add(egui::epaint::TextShape::new(origin, text, tint).with_angle(angle));
}

//印章按可用高度等比缩放并相对批准框落印，避免在窄屏或矮屏覆盖卷轴正文。
fn stamper(
    ui: &Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    target: Rect,
    clip: Rect,
    scale: f32,
    elapsed: f32,
) -> Rect {
    let ease = |t: f32| 0.5 - 0.5 * (std::f32::consts::PI * t.clamp(0.0, 1.0)).cos();
    let stamp_size = vec2(174.0, 168.0) * scale;
    let bottom = (58.0 - 50.0 * ease(elapsed / 0.13) + 226.0 * ease((elapsed - 0.33) / 0.15)) * scale;
    let stamp = Rect::from_center_size(
        target.center_bottom() - vec2(0.0, bottom + stamp_size.y * 0.5),
        stamp_size,
    );
    let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
    if let Some(img) = tex.get_or_load_icon(ui.ctx(), assets, &format!("{IMAGES}/approve_stamper.png")) {
        painter.image(img.id(), stamp, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }
    let max_text_w = (stamp.width() - 26.0 * scale).max(40.0);
    for (key, y, base_size) in [("stamper_top_text", 33.0, 15.0), ("stamper_bottom_text", 15.0, 21.0)] {
        let text = label(key);
        let size = fitted_font_size(ui, &text, control_font, max_text_w, base_size * scale, 10.5);
        let at = stamp.center_bottom() - vec2(0.0, y * scale);
        painter.text(at + vec2(0.0, 1.0), Align2::CENTER_CENTER, &text, control_font(size), Color32::from_rgb(128, 119, 93));
        painter.text(at, Align2::CENTER_CENTER, &text, control_font(size), INK);
    }
    stamp
}

//只在预留的落印区播放动画，抬起印章时不遮住姓名和日期。
pub(super) fn approval(ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, area: Rect, elapsed: f32) -> (Rect, Rect) {
    let stamp_scale = area.height() / 226.0;
    let target_size = vec2(188.0, 68.0) * stamp_scale;
    let target = Rect::from_center_size(area.center_bottom() - vec2(0.0, target_size.y * 0.5), target_size);
    if elapsed >= 0.13 {
        skin::picture(ui, tex, assets, &format!("{IMAGES}/approved_stamp.png"), target);
        let approved_text = label("approved");
        let font_sz = fitted_font_size(ui, &approved_text, control_font, target.width() - 16.0, 26.0 * stamp_scale, 10.5);
        ui.painter()
            .with_clip_rect(target.intersect(ui.clip_rect()))
            .text(target.center(), Align2::CENTER_CENTER, &approved_text, control_font(font_sz), Color32::from_rgb(175, 150, 100));
    } else {
        let ink = Color32::from_black_alpha(108);
        let box_rect = target.shrink2(vec2(3.0, 6.0) * stamp_scale);
        let target_painter = ui.painter().with_clip_rect(target.intersect(ui.clip_rect()));
        target_painter.rect_stroke(box_rect, 0.0, Stroke::new((4.5 * stamp_scale).max(2.5), ink), StrokeKind::Inside);
        let approve_text = label("approve");
        let font_sz = fitted_font_size(ui, &approve_text, control_font, box_rect.width() - 16.0, 24.0 * stamp_scale, 10.5);
        target_painter.text(target.center(), Align2::CENTER_CENTER, &approve_text, control_font(font_sz), ink);
    }
    let hit = stamper(ui, tex, assets, target, area, stamp_scale, elapsed);
    (target, hit)
}
