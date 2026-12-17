use super::DragRuler;
use crate::camera::OrbitCamera;
use egui::{Align2, Color32, Context, FontId, Pos2, Rect, Stroke};
use glam::{Mat4, Vec3};

//按拖动方向将双向量尺布置在选区的两条外边，单格轴不显示标尺。
pub fn draw_ruler(ctx: &Context, camera: &OrbitCamera, ruler: DragRuler) {
    let min = ruler.start.min(ruler.end).as_vec2();
    let max = (ruler.start.max(ruler.end) + glam::IVec2::ONE).as_vec2();
    let y = ruler.height + 0.01;
    let x_sign = if ruler.end.x >= ruler.start.x {
        1.0
    } else {
        -1.0
    };
    let z_sign = if ruler.end.y >= ruler.start.y {
        1.0
    } else {
        -1.0
    };
    let z_side = if z_sign > 0.0 { max.y } else { min.y };
    let x_side = if x_sign > 0.0 { max.x } else { min.x };
    let screen = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    let matrix = camera.view_proj();
    let project = |world| project_label(matrix, screen, world);
    for (start, axis, outward, length) in [
        (
            Vec3::new(min.x, y, z_side),
            Vec3::X,
            Vec3::Z * z_sign,
            (max.x - min.x) as i32,
        ),
        (
            Vec3::new(x_side, y, min.y),
            Vec3::Z,
            Vec3::X * x_sign,
            (max.y - min.y) as i32,
        ),
    ] {
        if length <= 1 {
            continue;
        }
        let color = if length < ruler.min_side {
            Color32::from_rgba_unmultiplied(255, 0, 0, 128)
        } else {
            Color32::from_white_alpha(128)
        };
        let start = start + outward;
        let end = start + axis * length as f32;
        let Some(a) = project(start) else { continue };
        let Some(b) = project(end) else { continue };
        let stroke_width = project(start + outward * 0.15)
            .map_or(1.0, |p| p.distance(a))
            .max(1.0);
        let stroke = Stroke::new(stroke_width, color);
        painter.line_segment([a, b], stroke);
        for (tip, dir) in [(start, axis), (end, -axis)] {
            if let (Some(p), Some(q)) = (project(tip - outward * 0.5), project(tip + outward * 0.5))
            {
                painter.line_segment([p, q], stroke);
            }
            if let (Some(t), Some(l), Some(r)) = (
                project(tip),
                project(tip + dir * 0.8 + outward * 0.25),
                project(tip + dir * 0.8 - outward * 0.25),
            ) {
                painter.add(egui::Shape::convex_polygon(
                    vec![t, l, r],
                    color,
                    Stroke::NONE,
                ));
            }
        }
        if let Some(at) = project((start + end) * 0.5 + outward * 0.6) {
            draw_length(&painter, at, length);
        }
    }
    if let Some(depth) = ruler.depth
        && let Some(at) = project(Vec3::new(max.x, y, max.y))
    {
        draw_length(&painter, at, depth);
    }
}

//保留视口外端点，让绘图器裁剪跨出屏幕的长标尺。
fn project_label(matrix: Mat4, screen: Rect, pos: Vec3) -> Option<Pos2> {
    let p = matrix * pos.extend(1.0);
    if p.w <= 0.0 || p.z < 0.0 || p.z > p.w {
        return None;
    }
    Some(egui::pos2(
        screen.left() + (p.x / p.w + 1.0) * 0.5 * screen.width(),
        screen.top() + (1.0 - p.y / p.w) * 0.5 * screen.height(),
    ))
}

//数字带短阴影，能在不同地表颜色上看清。
fn draw_length(painter: &egui::Painter, pos: Pos2, value: i32) {
    let text = value.to_string();
    let font = FontId::proportional(14.0);
    painter.text(
        pos + egui::vec2(1.0, 1.0),
        Align2::CENTER_CENTER,
        &text,
        font.clone(),
        Color32::BLACK,
    );
    painter.text(pos, Align2::CENTER_CENTER, text, font, Color32::WHITE);
}
