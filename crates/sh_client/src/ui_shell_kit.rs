use egui::{
    Align2, Color32, Context, FontId, Painter, Pos2, Rect, Sense, Stroke, TextureHandle, Ui, Vec2,
};
use sh_assets::AssetDatabase;

use crate::ui_assets::UiTextures;

// 原版石炉 1920×1080 逻辑画布坐标映射器（保持 16:9 完整比例与原版 .less 像素坐标精准对齐）
#[derive(Clone, Copy)]
pub struct Stage1080 {
    pub screen: Rect,
    pub rect: Rect,
    pub scale: f32,
}

impl Stage1080 {
    //开局页在原始书页坐标中排版，文字、输入框、绘制和点击区域随画布一起缩放。
    pub fn show_page(ctx: &Context, name: &'static str, contents: impl FnOnce(&mut Ui, Self)) {
        let screen = ctx.screen_rect();
        if !screen.is_positive() {
            return;
        }
        let fit = Self::from_screen(screen);
        let transform = egui::emath::TSTransform::new(fit.rect.min.to_vec2(), fit.scale);
        let bounds = transform.inverse() * screen;
        let page = Self {
            screen: bounds,
            rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0)),
            scale: 1.0,
        };
        let area = egui::Area::new(name.into())
            .order(egui::Order::Middle)
            .fixed_pos(bounds.min)
            .default_size(bounds.size())
            .constrain_to(bounds)
            .fade_in(false);
        ctx.set_transform_layer(area.layer(), transform);
        area.show(ctx, |ui| {
            ui.set_min_size(bounds.size());
            contents(ui, page);
        });
    }

    //将书页画布等比居中放入可用屏幕。
    pub fn from_screen(screen: Rect) -> Self {
        let sx = screen.width() / 1920.0;
        let sy = screen.height() / 1080.0;
        let scale = sx.min(sy);
        let size = Vec2::new(1920.0 * scale, 1080.0 * scale);
        let rect = Rect::from_center_size(screen.center(), size);
        Self { screen, rect, scale }
    }

    //换算原版的间距和尺寸。
    #[inline]
    pub fn px(&self, v: f32) -> f32 {
        v * self.scale
    }

    //按同一比例设置正文字号。
    #[inline]
    pub fn font(&self, px_1080: f32) -> FontId {
        FontId::proportional(px_1080 * self.scale)
    }

    //换算原版画布中的位置。
    #[inline]
    pub fn pos(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(self.rect.left() + x * self.scale, self.rect.top() + y * self.scale)
    }

    //换算画布中的绘图和点击矩形。
    #[inline]
    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.pos(x, y), Vec2::new(w * self.scale, h * self.scale))
    }

    // 绘制原版 .newGameFlowBackground 暗青渐变底色（#344a49 -> #1b302f -> #000000）
    pub fn paint_backdrop(&self, painter: &Painter) {
        let mut mesh = egui::Mesh::default();
        let top = Color32::from_rgb(0x34, 0x4a, 0x49);
        let mid = Color32::from_rgb(0x1b, 0x30, 0x2f);
        let bot = Color32::BLACK;
        let y_mid = self.screen.top() + self.screen.height() * 0.60;

        let push_strip = |mesh: &mut egui::Mesh, y0: f32, y1: f32, c0: Color32, c1: Color32| {
            let base = mesh.vertices.len() as u32;
            mesh.colored_vertex(Pos2::new(self.screen.left(), y0), c0);
            mesh.colored_vertex(Pos2::new(self.screen.right(), y0), c0);
            mesh.colored_vertex(Pos2::new(self.screen.right(), y1), c1);
            mesh.colored_vertex(Pos2::new(self.screen.left(), y1), c1);
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base, base + 2, base + 3);
        };
        push_strip(&mut mesh, self.screen.top(), y_mid, top, mid);
        push_strip(&mut mesh, y_mid, self.screen.bottom(), mid, bot);
        painter.add(egui::Shape::mesh(mesh));
    }

    // 将 1920×1080 原版手绘底图完整铺入画布（位于控件之下，永不遮挡按钮与文本）
    pub fn paint_canvas(&self, painter: &Painter, tex: &TextureHandle) {
        painter.image(
            tex.id(),
            self.rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

// 绘制原版石炉九宫格边框贴图（border-image 等价实现，缩放时四角与边框绝不变形）
pub fn paint_nine_slice(
    painter: &Painter,
    rect: Rect,
    tex: &TextureHandle,
    border: [f32; 4], // [left, top, right, bottom] 源贴图像素
    scale: f32,
    tint: Color32,
) {
    let sz = tex.size_vec2();
    let tw = sz.x.max(1.0);
    let th = sz.y.max(1.0);
    let [bl, bt, br, bb] = border;

    let sx = scale.min(rect.width() / (bl + br).max(1.0));
    let sy = scale.min(rect.height() / (bt + bb).max(1.0));
    let (dl, dr, dt, db) = (bl * sx, br * sx, bt * sy, bb * sy);

    let xs = [rect.left(), rect.left() + dl, rect.right() - dr, rect.right()];
    let ys = [rect.top(), rect.top() + dt, rect.bottom() - db, rect.bottom()];
    let us = [0.0, bl / tw, 1.0 - br / tw, 1.0];
    let vs = [0.0, bt / th, 1.0 - bb / th, 1.0];

    for row in 0..3 {
        if ys[row + 1] <= ys[row] + 0.1 {
            continue;
        }
        for col in 0..3 {
            if xs[col + 1] <= xs[col] + 0.1 {
                continue;
            }
            let r = Rect::from_min_max(Pos2::new(xs[col], ys[row]), Pos2::new(xs[col + 1], ys[row + 1]));
            let uv = Rect::from_min_max(Pos2::new(us[col], vs[row]), Pos2::new(us[col + 1], vs[row + 1]));
            painter.image(tex.id(), r, uv, tint);
        }
    }
}

// 在指定矩形内创建严格裁剪的子布局（防止文本、图标或子控件溢出羊皮纸/木框边界）
//按给定矩形建立独立子容器并裁切溢出绘制，为每个子容器分配稳定唯一 ID。
pub fn sh_clipped_child(ui: &mut Ui, rect: Rect, add_contents: impl FnOnce(&mut Ui)) {
    let salt = ui.next_auto_id();
    ui.skip_ahead_auto_ids(1);
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(salt).max_rect(rect));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    add_contents(&mut child);
}

//公告正文和表单可滚动到底，外框维持原图尺寸并为实心滚动条预留拖拽安全区。
pub fn sh_scrolling_child(ui: &mut Ui, rect: Rect, add_contents: impl FnOnce(&mut Ui)) {
    let salt = ui.next_auto_id();
    ui.skip_ahead_auto_ids(1);
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(salt).max_rect(rect));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical()
        .id_salt(("sh_scroll", salt))
        .max_height(rect.height())
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            ui.set_max_width((rect.width() - 22.0).max(40.0));
            add_contents(ui);
        });
}

// 按 UTF-8 字符数安全截断前缀（用于原版石炉故事书 textillate 打字机逐字浮现动效）
pub fn reveal_chars(text: &str, max_chars: usize) -> &str {
    if max_chars == 0 {
        return "";
    }
    match text.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => &text[..byte_idx],
        None => text,
    }
}

//开局页面和游戏内控件共用原版八向硬描边文字绘制。
pub fn paint_outlined_text(
    painter: &Painter,
    pos: Pos2,
    align: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    outline: f32,
) {
    let edge = if outline > 0.0 { Color32::BLACK } else { Color32::TRANSPARENT };
    crate::ui_game_skin::outlined_with_width(painter, pos, align, text, font, color, edge, outline);
}

// 保持原始像素宽高比将贴图居中缩放绘制在目标矩形内（等价 CSS object-fit: contain，杜绝任何图标拉伸变形）
pub fn paint_icon_contain(painter: &Painter, rect: Rect, tex: &TextureHandle, tint: Color32) {
    let sz = tex.size_vec2();
    if sz.x <= 0.0 || sz.y <= 0.0 || !rect.is_positive() {
        return;
    }
    let sc = (rect.width() / sz.x).min(rect.height() / sz.y);
    let dst = Rect::from_center_size(rect.center(), sz * sc);
    painter.image(tex.id(), dst, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint);
}

// 流式排版中等比缩放绘制图标（替代会强制拉方的 fit_to_exact_size(Vec2::splat(...))）
pub fn ui_icon_contain(ui: &mut Ui, tex: &TextureHandle, max_size: Vec2) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(max_size, Sense::hover());
    if ui.is_rect_visible(rect) {
        paint_icon_contain(ui.painter(), rect, tex, Color32::WHITE);
    }
    resp
}

//绘制列表末项及独立红按钮。
#[allow(clippy::too_many_arguments)]
pub fn sh_flat_button(ui: &mut Ui, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect,
    label: &str, font_size: f32, scale: f32, enabled: bool) -> egui::Response {
    flat_button(ui, ctx, tex, assets, rect, label, font_size, scale, enabled, true)
}

//首页相连的第一行共用下一行的上边框。
pub fn title_flat_button(ui: &mut Ui, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect,
    label: &str, scale: f32) -> egui::Response {
    flat_button(ui, ctx, tex, assets, rect, label, 40.0 * scale, scale, true, false)
}

//原版红按钮悬停时只改变文字颜色，禁用时使用专用灰色边框。
#[allow(clippy::too_many_arguments)]
fn flat_button(ui: &mut Ui, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
    rect: Rect, label: &str, font_size: f32, scale: f32, enabled: bool, last: bool) -> egui::Response {
    let response = ui.allocate_rect(rect, if enabled { Sense::click() } else { Sense::hover() });
    let (path, fill) = if enabled {
        ("stonehearth/ui/root/css/images/default/controls/button/flat_button_red.png", Color32::from_rgb(93, 0, 0))
    } else {
        ("stonehearth/ui/root/css/images/default/controls/button/flat_button_red_disabled.png", Color32::from_rgb(49, 47, 47))
    };
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 0.0, fill);
    if let Some(border) = tex.get_or_load_icon(ctx, assets, path) {
        let border_rect = if last { rect } else { Rect::from_min_max(rect.min, rect.max + egui::vec2(0.0, 14.0 * scale)) };
        paint_nine_slice(&painter, border_rect, &border, [6.0, 6.0, 6.0, 14.0], scale, Color32::WHITE);
    }
    let color = if !enabled { Color32::from_gray(167) } else if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        Color32::from_rgb(255, 229, 53)
    } else { Color32::WHITE };
    let midpoint = rect.center() - egui::vec2(0.0, if last { 4.0 } else { -3.0 }) * scale;
    paint_outlined_text(&painter, midpoint, Align2::CENTER_CENTER, label, crate::ui_game_skin::control_font(font_size), color, 1.5 * scale);
    response
}

//绘制原版绿底木框按钮，边框图的灰色中心在网页中由 CSS 底色填充。
#[allow(clippy::too_many_arguments)]
pub fn sh_green_button(ui: &mut Ui, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
    rect: Rect, label: &str, font_size: f32, scale: f32) -> egui::Response {
    let response = ui.allocate_rect(rect, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let path = if response.hovered() { "stonehearth/ui/root/css/images/default/controls/button/hover_button_border.png" }
        else { "stonehearth/ui/root/css/images/default/controls/button/normal_button_border.png" };
    let fill = Color32::from_rgb(71, 98, 72);
    painter.rect_filled(rect, 0.0, fill);
    if let Some(border) = tex.get_or_load_icon(ctx, assets, path) {
        paint_nine_slice(&painter, rect, &border, [10.0, 13.0, 10.0, 16.0], scale, Color32::WHITE);
        let face = Rect::from_min_max(rect.min + egui::vec2(10.0, 13.0)*scale, rect.max - egui::vec2(10.0, 16.0)*scale);
        if face.is_positive() { painter.rect_filled(face, 0.0, fill); }
    }
    paint_outlined_text(&painter, rect.center() - egui::vec2(0.0,1.5)*scale, Align2::CENTER_CENTER,
        label, crate::ui_game_skin::control_font(font_size), if response.hovered() { Color32::from_rgb(255,229,53) } else { Color32::WHITE }, 1.5*scale);
    response
}

// 绘制原版 .gui .window 面板背景（gui/panel.png）
pub fn paint_gui_window(
    painter: &Painter,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    rect: Rect,
    scale: f32,
) {
    if let Some(t) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/root/css/images/gui/panel.png") {
        let cuts = [9.0, 9.0, 9.0, 13.0];
        crate::ui_game_skin::border_image(painter, rect, &t, cuts, cuts.map(|n| n*scale), 5.0, Color32::WHITE);
    } else {
        painter.rect_filled(rect, 4.0, Color32::from_rgb(48, 42, 34));
        painter.rect_stroke(rect, 4.0, Stroke::new(2.0_f32, Color32::BLACK), egui::StrokeKind::Inside);
    }
}

// 绘制原版 .gui .title 标题栏（gui/title.png）
pub fn paint_gui_title(
    painter: &Painter,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    rect: Rect,
    title: &str,
    font_size: f32,
    scale: f32,
) {
    if let Some(t) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/root/css/images/gui/title.png") {
        let cuts = [9.0, 9.0, 9.0, 13.0];
        crate::ui_game_skin::border_image(painter, rect, &t, cuts, cuts.map(|n| n*scale), 5.0, Color32::WHITE);
    } else {
        painter.rect_filled(rect, 3.0, Color32::from_rgb(76, 66, 48));
    }
    paint_outlined_text(
        painter,
        Pos2::new(rect.left() + 14.0 * scale, rect.center().y - 1.5 * scale),
        Align2::LEFT_CENTER,
        title,
        crate::ui_game_skin::control_font(font_size),
        Color32::from_rgb(0xff, 0xc0, 0x00),
        (1.5 * scale).max(1.0),
    );
}

// 绘制原版凹陷列表底框（gui/well.png）
pub fn paint_gui_well(
    painter: &Painter,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    rect: Rect,
) {
    if let Some(t) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/root/css/images/gui/well.png") {
        let cuts = [7.0, 11.0, 7.0, 14.0];
        crate::ui_game_skin::border_image(painter, rect, &t, cuts, cuts, 10.0, Color32::WHITE);
    } else {
        painter.rect_filled(rect, 3.0, Color32::from_rgb(34, 30, 26));
    }
}

// 绘制原版羊皮纸卷轴背景（parchment.png 平铺 + 细边框）
pub fn paint_parchment_bg(
    painter: &Painter,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    rect: Rect,
) {
    if let Some(tile) = tex.get_or_load_repeat_icon(ctx, assets, "stonehearth/ui/shell/title/images/parchment.png") {
        let rep = rect.size() / tile.size_vec2();
        painter.image(tile.id(), rect, Rect::from_min_size(Pos2::ZERO, rep), Color32::WHITE);
    } else {
        painter.rect_filled(rect, 4.0, Color32::from_rgb(232, 214, 174));
    }
    painter.rect_stroke(rect, 2.0, Stroke::new(1.5_f32, Color32::from_rgb(138, 108, 68)), egui::StrokeKind::Inside);
}

// 原版窗口右上角关闭叉按钮（懒加载 close_button.png）
pub fn sh_close_button(
    ui: &mut Ui,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    rect: Rect,
) -> bool {
    let resp = ui.allocate_rect(rect, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    if let Some(ic) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/game/start_menu/images/close_button.png") {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let sz = ic.size_vec2();
        let sc = (rect.width() / sz.x).min(rect.height() / sz.y);
        let tint = if resp.hovered() { Color32::from_rgb(255, 240, 210) } else { Color32::WHITE };
        ui.painter().image(ic.id(), Rect::from_center_size(rect.center(), sz * sc), uv, tint);
    } else {
        paint_outlined_text(ui.painter(), rect.center(), Align2::CENTER_CENTER, "×", FontId::proportional(16.0), Color32::WHITE, 1.0);
    }
    resp.clicked()
}

// 绘制原版四角金色选中高亮（.highlightBorderBox / highlight_*.png）
pub fn paint_highlight_corners(
    painter: &Painter,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    rect: Rect,
    scale: f32,
) {
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let outer = rect.expand(4.0*scale);
    let corners = [
        ("stonehearth/ui/root/css/images/gui/highlight_top_left.png", outer.left_top(), Align2::LEFT_TOP),
        ("stonehearth/ui/root/css/images/gui/highlight_top_right.png", outer.right_top(), Align2::RIGHT_TOP),
        ("stonehearth/ui/root/css/images/gui/highlight_bottom_left.png", outer.left_bottom(), Align2::LEFT_BOTTOM),
        ("stonehearth/ui/root/css/images/gui/highlight_bottom_right.png", outer.right_bottom(), Align2::RIGHT_BOTTOM),
    ];
    for (path, pos, anchor) in corners {
        if let Some(t) = tex.get_or_load_icon(ctx, assets, path) {
            painter.image(t.id(), anchor.anchor_size(pos, t.size_vec2()*scale), uv, Color32::WHITE);
        }
    }
}
