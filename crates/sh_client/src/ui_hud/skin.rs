use egui::{Align, Align2, Color32, Layout, Rect, Response, Sense, TextureHandle, Ui, UiBuilder, Vec2};
use sh_assets::AssetDatabase;

use crate::ui_assets::UiTextures;
use crate::ui_game_skin::border_image;
use crate::ui_game_skin::control_font;

//在父控件的裁剪范围内建立纵向排版区域。
pub fn region(ui: &mut Ui, rect: Rect, draw: impl FnOnce(&mut Ui)) {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    draw(&mut child);
}

//铺设指定的界面原图，尺寸来自对应窗口的布局。
pub fn picture(ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, path: &str, rect: Rect) {
    if let Some(image) = tex.get_or_load_icon(ui.ctx(), assets, path) {
        ui.painter().image(
            image.id(),
            rect,
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

//以原图宽高比把纹理居中绘制在矩形中。
pub fn icon(ui: &Ui, texture: &TextureHandle, rect: Rect, tint: Color32) {
    let size = texture.size_vec2();
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    let destination = Rect::from_center_size(rect.center(), size * scale);
    ui.painter().image(
        texture.id(),
        destination,
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
        tint,
    );
}

//按源图边距铺九宫格，拉长中心时保留四角和边线。
pub fn border(ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, path: &str, rect: Rect, edges: [f32; 4]) {
    if let Some(texture) = tex.get_or_load_icon(ui.ctx(), assets, path) {
        border_image(ui.painter(), rect, &texture, edges, edges, 10.0, Color32::WHITE);
    }
}

//日志和图鉴共用书页贴图。左页只取图集左半边，内侧给书脊留出距离。
pub fn book_page(ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, page: Rect, left: bool) -> Rect {
    let image = if left { "stonehearth/ui/root/css/images/book/page_left.png" }
        else { "stonehearth/ui/root/css/images/book/page_right.png" };
    if let Some(tex) = tex.get_or_load_icon(ui.ctx(), assets, image) {
        let uv = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(if left { 0.5 } else { 1.0 }, 1.0));
        ui.painter().image(tex.id(), page, uv, Color32::WHITE);
    }
    let inset = if left { 41.0 } else { 25.0 };
    Rect::from_min_max(page.min + egui::vec2(inset, 15.0), page.max - egui::vec2(66.0 - inset, 21.0))
}

//管理窗口的凹陷列表背景。
pub fn well(ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect) {
    border(
        ui,
        tex,
        assets,
        "stonehearth/ui/root/css/images/gui/well.png",
        rect,
        [7.0, 11.0, 7.0, 14.0],
    );
}

//日志和分析器共用搜索图标与凹槽，输入长名称时只滚动文字区域。
pub fn search(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, query: &mut String, hint: &str, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 34.0), Sense::hover());
    well(ui, tex, assets, rect);
    let icon = Rect::from_center_size(rect.left_center() + egui::vec2(17.0, 0.0), Vec2::splat(18.0));
    picture(ui, tex, assets, "stonehearth/ui/game/modes/build_mode/building_templates/images/search_icon.png", icon);
    let field = rect.shrink2(egui::vec2(7.0, 4.0)).with_min_x(icon.right() + 5.0);
    region(ui, field, |ui| {
        ui.add_sized(field.size(), egui::TextEdit::singleline(query).frame(false).hint_text(hint)
            .font(egui::FontId::proportional(14.0)).text_color(Color32::WHITE).desired_width(field.width()));
    });
}

//文字与边界对齐，使用硬黑描边确保数字与标题在深色及浅色面板上均清晰锐利。
pub fn caption(ui: &Ui, rect: Rect, alignment: Align2, text: &str, size: f32, color: Color32) {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    crate::ui_game_skin::outlined(
        &painter,
        alignment.pos_in_rect(&rect),
        alignment,
        text,
        control_font(size),
        color,
        Color32::BLACK,
    );
}

//图标按钮使用控件分配的整个矩形接收点击，并提供中文悬停说明。
pub fn image_button(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    path: &str,
    size: Vec2,
    tip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if let Some(icon_tex) = tex.get_or_load_icon(ui.ctx(), assets, path) {
        let tint = if response.is_pointer_button_down_on() {
            Color32::LIGHT_GRAY
        } else {
            Color32::WHITE
        };
        icon(ui, &icon_tex, rect, tint);
    }
    response
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

//单行标题超宽时先适度缩小字号，仍超出则按字符边界加省略号，避免硬切半字。
pub(crate) fn fitted_caption(
    ui: &Ui,
    rect: Rect,
    align: Align2,
    text: &str,
    max_size: f32,
    min_size: f32,
    color: Color32,
) -> bool {
    let max_w = rect.width().max(1.0);
    let measure = |s: &str, sz: f32| {
        ui.painter()
            .layout_no_wrap(s.to_owned(), control_font(sz), color)
            .size()
            .x
    };
    let full_w = measure(text, max_size);
    if full_w <= max_w {
        caption(ui, rect, align, text, max_size, color);
        return false;
    }
    let shrunk = (max_size * (max_w / full_w)).clamp(min_size, max_size);
    if measure(text, shrunk) <= max_w {
        caption(ui, rect, align, text, shrunk, color);
        return false;
    }
    let mut clipped = String::new();
    for ch in text.chars() {
        let mut next = clipped.clone();
        next.push(ch);
        next.push('…');
        if measure(&next, min_size) > max_w {
            break;
        }
        clipped.push(ch);
    }
    clipped.push('…');
    caption(ui, rect, align, &clipped, min_size, color);
    true
}
