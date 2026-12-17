use egui::{Color32, Mesh, Painter, Rect, TextureHandle, pos2};

//沿边框中央排列完整图块，两端按 CSS repeat 的规则截取。
fn tiled(start: f32, end: f32, tile: f32, mut draw: impl FnMut(f32, f32, f32, f32)) {
    if end <= start || tile <= 0.0 {
        return;
    }
    let midpoint = (end + start) * 0.5;
    let middle_tile = midpoint - tile * 0.5;
    let mut origin = middle_tile - ((middle_tile - start) / tile).ceil() * tile;
    while origin < end {
        let a = origin.max(start);
        let b = (origin + tile).min(end);
        if b > a {
            draw(a, b, (a - origin) / tile, (b - origin) / tile);
        }
        origin += tile;
    }
}

//四角、重复的四条边以及居中放大的背景来自同一张原版 PNG。
pub(crate) fn border_image(
    painter: &Painter,
    rect: Rect,
    image: &TextureHandle,
    source: [f32; 4],
    widths: [f32; 4],
    background_zoom: f32,
    tint: Color32,
) {
    if !rect.is_positive() {
        return;
    }
    let [sl, st, sr, sb] = source;
    let [left, top, right, bottom] = widths;
    let scale = (rect.width() / (left + right))
        .min(rect.height() / (top + bottom))
        .min(1.0);
    let xs = [
        rect.left(),
        rect.left() + left * scale,
        rect.right() - right * scale,
        rect.right(),
    ];
    let ys = [
        rect.top(),
        rect.top() + top * scale,
        rect.bottom() - bottom * scale,
        rect.bottom(),
    ];
    let size = image.size_vec2();
    let us = [0.0, sl / size.x, 1.0 - sr / size.x, 1.0];
    let vs = [0.0, st / size.y, 1.0 - sb / size.y, 1.0];
    let mut mesh = Mesh::with_texture(image.id());
    let mut quad = |x0, y0, x1, y1, u0, v0, u1, v1| {
        mesh.add_rect_with_uv(
            Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)),
            Rect::from_min_max(pos2(u0, v0), pos2(u1, v1)),
            tint,
        );
    };
    let half_uv = 0.5 / background_zoom;
    quad(
        xs[1],
        ys[1],
        xs[2],
        ys[2],
        0.5 - half_uv,
        0.5 - half_uv,
        0.5 + half_uv,
        0.5 + half_uv,
    );
    for i in [0, 2] {
        for j in [0, 2] {
            quad(xs[i], ys[j], xs[i + 1], ys[j + 1], us[i], vs[j], us[i + 1], vs[j + 1]);
        }
        let edge_height = if i == 0 { st } else { sb };
        let tile_width = (size.x - sl - sr) * (ys[i + 1] - ys[i]) / edge_height;
        tiled(xs[1], xs[2], tile_width, |a, b, l, r| {
            quad(
                a,
                ys[i],
                b,
                ys[i + 1],
                egui::lerp(us[1]..=us[2], l),
                vs[i],
                egui::lerp(us[1]..=us[2], r),
                vs[i + 1],
            );
        });
        let edge_width = if i == 0 { sl } else { sr };
        let tile_height = (size.y - st - sb) * (xs[i + 1] - xs[i]) / edge_width;
        tiled(ys[1], ys[2], tile_height, |a, b, t, d| {
            quad(
                xs[i],
                a,
                xs[i + 1],
                b,
                us[i],
                egui::lerp(vs[1]..=vs[2], t),
                us[i + 1],
                egui::lerp(vs[1]..=vs[2], d),
            );
        });
    }
    painter.add(mesh);
}
