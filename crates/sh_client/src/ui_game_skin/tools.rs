use egui::{Color32, CursorIcon, Id, Rect, Response, Sense, TextEdit, Ui, Vec2, pos2, vec2};
use egui::emath::GuiRounding;
use crate::ui_assets::UiTextures;

//第一行按 UiTextures 的原版建造图标排列，其余按 tool_icons.png 从左到右排列。
#[derive(Clone, Copy)]
pub(crate) enum ToolIcon {
    New, Save, Templates, Delete, Erase, Undo, Redo,
    Grid, Exit, Up, Down, Expand,
    Search, Clear, Close, Sort, Import, Back,
    Build, Pause, Resume, Stock, Check, Lock,
}

const INK: Color32 = Color32::from_rgb(11, 25, 37);
const GOLD: Color32 = Color32::from_rgb(255, 211, 79);
const SKY: Color32 = Color32::from_rgb(144, 212, 240);

impl ToolIcon {
    //原版图标保留自身边距，补充图标按图集高度确定每格宽度。
    pub(crate) fn paint(self, ui: &Ui, tex: &UiTextures, rect: Rect, tint: Color32) {
        let i = self as usize;
        if let Some(icon) = tex.building_icons.get(i) {
            crate::ui_hud::skin::icon(ui, icon, rect, tint);
            return;
        }
        let size = tex.tool_icons.size_vec2();
        let step = size.y / size.x;
        let x = (i - tex.building_icons.len()) as f32 * step;
        let uv = Rect::from_min_size(pos2(x, 0.0), vec2(step, 1.0));
        let side = rect.width().min(rect.height());
        ui.painter().image(tex.tool_icons.id(), Rect::from_center_size(rect.center(), Vec2::splat(side)), uv, tint);
    }

    //已有独立命中区的列表按钮也使用工具栏的图标和按压反馈。
    pub(crate) fn paint_button(self, ui: &Ui, tex: &UiTextures, response: &Response, active: bool, enabled: bool) {
        let inner = face(ui, response, active, enabled);
        let tint = if enabled { Color32::WHITE } else { Color32::from_white_alpha(96) };
        self.paint(ui, tex, inner, tint);
    }

    //图标按钮在禁用时仍保留悬停说明。
    pub(crate) fn button(self, ui: &mut Ui, tex: &UiTextures, size: Vec2, active: bool, enabled: bool, tip: &str) -> Response {
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let (_, response) = ui.allocate_exact_size(size, sense);
        self.paint_button(ui, tex, &response, active, enabled);
        let response = if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response };
        response.on_hover_text(tip)
    }

    //对需要明确操作结果的按钮保留图标和本地化文字。
    pub(crate) fn labeled(self, ui: &mut Ui, tex: &UiTextures, label: &str, active: bool, size: Vec2) -> Response {
        label_button(ui, label, active, size, Some((self, tex)))
    }
}

//按屏幕像素对齐外沿，按下时只下移内容，命中区保持原位。
pub(crate) fn face(ui: &Ui, response: &Response, selected: bool, enabled: bool) -> Rect {
    let p = ui.painter();
    let layer = ui.ctx().layer_transform_to_global(p.layer_id()).unwrap_or_default();
    let density = p.pixels_per_point() * layer.scaling;
    let px = 1.0 / density;
    let large = response.rect.height() >= 40.0;
    let pad = if large { 2.0 } else { 0.0 };
    let screen = layer * response.rect.shrink(pad);
    let rect = layer.inverse() * screen.round_to_pixels(p.pixels_per_point());
    let enabled = enabled && ui.is_enabled();
    let pressed = enabled && response.is_pointer_button_down_on();
    let hover = enabled && (response.hovered() || response.has_focus());
    let (light, fill, shadow) = if !enabled {
        (Color32::from_rgb(70, 91, 103), Color32::from_rgb(39, 57, 69), INK)
    } else if selected {
        (GOLD, if hover { Color32::from_rgb(47, 113, 146) } else { Color32::from_rgb(36, 89, 122) },
            Color32::from_rgb(187, 120, 32))
    } else if hover {
        (SKY, Color32::from_rgb(63, 119, 151), Color32::from_rgb(25, 59, 78))
    } else {
        (Color32::from_rgb(106, 151, 173), Color32::from_rgb(48, 83, 106), Color32::from_rgb(22, 49, 68))
    };
    let bevel = if large || selected { 2.0 * px } else { px };
    let edge = rect.shrink(if large { 2.0 * px } else { px });
    p.rect_filled(rect, 0.0, INK);
    p.rect_filled(edge, 0.0, if pressed { light } else { shadow });
    let top = edge.with_max_x(edge.right() - bevel).with_max_y(edge.bottom() - bevel - px);
    p.rect_filled(top, 0.0, if pressed { shadow } else { light });
    let inner = edge.shrink(bevel);
    let inner = if pressed { inner.with_min_y(inner.top() + px) } else { inner.with_max_y(inner.bottom() - px) };
    p.rect_filled(inner, 0.0, fill);
    inner
}

//紧凑的筛选项和工具参数只显示文字。
pub(crate) fn text_button(ui: &mut Ui, label: &str, active: bool, size: Vec2) -> Response {
    label_button(ui, label, active, size, None)
}

//按可用宽度测量整组图文，长标签缩小后仍限在自身按钮内。
fn label_button(ui: &mut Ui, label: &str, active: bool, size: Vec2, icon: Option<(ToolIcon, &UiTextures)>) -> Response {
    let (_, response) = ui.allocate_exact_size(size, Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    if !ui.is_rect_visible(response.rect) { return response; }
    let inner = face(ui, &response, active, true);
    let fg = if active && ui.is_enabled() { Color32::from_rgb(255, 233, 156) } else { Color32::WHITE };
    let side = inner.height().min(22.0);
    let gap = if icon.is_some() { side + 3.0 } else { 0.0 };
    let available = (inner.width() - gap - 4.0).max(1.0);
    //小号参数键的字高可以占用上下斜边，水平方向始终留在内框。
    let clip = response.rect.with_min_x(inner.left()).with_max_x(inner.right());
    let paint = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
    let font = (size.y * 0.55).clamp(13.0, 16.0);
    let mut text = paint.layout_no_wrap(label.to_owned(), super::blueprint_font(font), fg);
    if text.size().x > available {
        let height = (font * available / text.size().x).max(10.0);
        let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), super::blueprint_font(height), fg);
        job.wrap.max_width = available;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        text = paint.layout_job(job);
    }
    let x = inner.center().x - (gap + text.size().x.min(available)) * 0.5;
    if let Some((icon, tex)) = icon {
        let center = pos2(x + side * 0.5, inner.center().y);
        icon.paint(ui, tex, Rect::from_center_size(center, Vec2::splat(side)), Color32::WHITE);
    }
    let pos = pos2(x + gap, inner.center().y - text.size().y * 0.5);
    paint.add(egui::Shape::galley_with_override_text_color(pos + vec2(0.0, 1.0), text.clone(), INK));
    let response = if text.elided { response.on_hover_text(label) } else { response };
    paint.galley(pos, text, fg);
    response
}

//检索框使用下沉底色，点击放大镜与直接点击输入区共用同一个焦点。
pub(crate) fn search_field(ui: &mut Ui, tex: &UiTextures, rect: Rect, id: Id, edit: TextEdit<'_>, hint: &str) -> (Response, Response) {
    let border = if ui.memory(|m| m.has_focus(id)) { GOLD } else { Color32::from_rgb(105, 145, 162) };
    ui.painter().rect_filled(rect, 0.0, border);
    ui.painter().rect_filled(rect.shrink(1.0), 0.0, INK);
    ui.painter().rect_filled(rect.shrink(1.0).with_min_y(rect.top() + 3.0), 0.0, Color32::from_rgb(20, 41, 55));
    let icon = rect.with_max_x(rect.left() + rect.height().min(28.0));
    ToolIcon::Search.paint(ui, tex, Rect::from_center_size(icon.center(), Vec2::splat(20.0)), Color32::WHITE);
    let lens = ui.interact(icon, id.with("icon"), Sense::click()).on_hover_cursor(CursorIcon::Text);
    if lens.clicked() { ui.memory_mut(|m| m.request_focus(id)); }
    let field = rect.with_min_x(icon.right()).with_max_x(rect.right() - 4.0);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(ui.clip_rect().intersect(field));
    let hint = egui::RichText::new(hint).color(Color32::from_rgb(156, 185, 201));
    let edit = child.add_sized(field.size(), edit.id(id).frame(false).desired_width(field.width())
        .font(super::drawing_font(14.0)).text_color(Color32::WHITE).hint_text(hint));
    (edit, lens)
}

//清空普通搜索时同步重置光标，筛选条件另由各自的菜单管理。
pub(crate) fn search_with_clear(ui: &mut Ui, tex: &UiTextures, rect: Rect, id: Id, query: &mut String, hint: &str) -> (bool, Response) {
    let clear = rect.with_min_x(rect.right() - rect.height());
    let (edit, lens) = search_field(ui, tex, rect.with_max_x(clear.left() - 4.0), id, TextEdit::singleline(query), hint);
    let enabled = !query.is_empty();
    let response = ui.interact(clear, id.with("clear"), if enabled { Sense::click() } else { Sense::hover() });
    ToolIcon::Clear.paint_button(ui, tex, &response, false, enabled);
    let response = if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response };
    let cleared = response.on_hover_text(sh_assets::i18n::tr("ui.build_templates.empty_search_words")).clicked();
    if cleared {
        query.clear();
        TextEdit::store_state(ui.ctx(), id, Default::default());
        edit.request_focus();
    }
    (edit.changed() || cleared, lens)
}
