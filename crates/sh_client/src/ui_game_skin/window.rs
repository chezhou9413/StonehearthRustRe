use egui::{
    Align, Align2, Area, Color32, Context, Id, Layout, Order, Pos2, Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2,
};
use sh_assets::AssetDatabase;

use super::{BORDER, border_image, control_font, outlined};
use crate::ui_assets::UiTextures;

//固定面板使用原版屏幕锚点，带标题把手的窗口单独记录拖动后的位置。
pub enum WindowPosition {
    Fixed(Pos2),
    TitleDrag(Pos2),
    CenteredDrag,
    Centered,
}

impl WindowPosition {
    //可拖动窗口仅在玩家主动移动后记住位置。
    fn draggable(&self) -> bool {
        matches!(self, Self::TitleDrag(_) | Self::CenteredDrag)
    }

    //屏幕尺寸改变时在当前可见范围中定位。
    fn area(&self, ctx: &Context, id: Id, size: Vec2, bounds: Rect) -> Area {
        let start = match self {
            Self::Fixed(pos) | Self::TitleDrag(pos) => *pos,
            Self::Centered | Self::CenteredDrag => bounds.center() - size * 0.5,
        };
        let position = if self.draggable() {
            ctx.data(|d| d.get_temp::<Pos2>(id.with("position"))).unwrap_or(start)
        } else {
            start
        };
        let limit = (bounds.max - size).max(bounds.min);
        Area::new(id)
            .default_size(size)
            .fixed_pos(position.max(bounds.min).min(limit))
            .constrain_to(bounds)
    }

    //只有按住标题才移动窗口，关闭按钮和窗口内滚动均有自己的命中区域。
    fn handle_drag(&self, ui: &Ui, id: Id, size: Vec2, bounds: Rect) {
        if !self.draggable() {
            return;
        }
        let outer = Rect::from_min_size(ui.next_widget_position(), size);
        let mut handle = title_bar(outer);
        handle.max.x = (handle.right() - 47.0).max(handle.left());
        let response = ui
            .interact(handle, id.with("title_drag"), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.dragged_by(egui::PointerButton::Primary) {
            let limit = (bounds.max - size).max(bounds.min);
            let position = (outer.min + response.drag_delta()).max(bounds.min).min(limit);
            ui.ctx().data_mut(|d| d.insert_temp(id.with("position"), position));
            ui.ctx().request_repaint();
        }
    }
}

//标题贴图、文字和拖动区域共用 CSS 中的边缘与高度。
fn title_bar(outer: Rect) -> Rect {
    Rect::from_min_size(
        outer.min + vec2(9.0, 9.0),
        vec2((outer.width() - 18.0).max(1.0), 65.0_f32.min(outer.height() * 0.45)),
    )
}

//标题和内容共享一个窗口矩形，关闭按钮与素材本身对齐。
pub(crate) fn window_content(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    title: &str,
    size: Vec2,
    with_close: bool,
    add_contents: impl FnOnce(&mut Ui, &mut UiTextures),
) -> bool {
    let (outer, _) = ui.allocate_exact_size(size, Sense::hover());
    let title_rect = title_bar(outer);
    let title_min = title_rect.min;
    for (path, rect, zoom) in [
        ("stonehearth/ui/root/css/images/gui/panel.png", outer, 10.0),
        ("stonehearth/ui/root/css/images/gui/title.png", title_rect, 5.0),
    ] {
        if let Some(img) = tex.get_or_load_icon(ui.ctx(), assets, path) {
            border_image(ui.painter(), rect, &img, BORDER, BORDER, zoom, Color32::WHITE);
        }
    }
    let close = Rect::from_min_size(title_rect.right_top() + vec2(-47.0, 14.0), Vec2::splat(33.0));
    let title_clip = Rect::from_min_max(
        title_min,
        pos2(
            if with_close {
                close.left() - 3.0
            } else {
                title_rect.right() - 9.0
            },
            title_rect.bottom(),
        ),
    );
    outlined(
        &ui.painter().with_clip_rect(title_clip.intersect(ui.clip_rect())),
        title_rect.left_center() + vec2(19.0, -2.0),
        Align2::LEFT_CENTER,
        title,
        control_font(20.0),
        Color32::from_rgb(255, 192, 0),
        Color32::BLACK,
    );
    let mut closed = false;
    if with_close {
        let response = ui
            .interact(close, ui.id().with("close"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if let Some(image) =
            tex.get_or_load_icon(ui.ctx(), assets, "stonehearth/ui/root/css/images/gui/close_button.png")
        {
            ui.painter().image(
                image.id(),
                close,
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        closed = response.clicked();
    }
    let min = pos2(outer.left() + 19.0, title_rect.bottom() + 10.0);
    let body = Rect::from_min_max(min, (outer.right_bottom() - vec2(19.0, 23.0)).max(min));
    let mut child = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
    child.set_clip_rect(body.intersect(ui.clip_rect()));
    add_contents(&mut child, tex);
    closed
}

//固定画布的图片、子控件、裁剪和鼠标命中共用一个缩放变换。
pub(crate) fn fitted_area<R>(
    ctx: &Context,
    name: &'static str,
    size: Vec2,
    position: WindowPosition,
    contents: impl FnOnce(&mut Ui, Rect) -> R,
) -> Option<R> {
    let mut screen = ctx.available_rect();
    if matches!(position, WindowPosition::CenteredDrag) {
        //底纹只占用部分高度，居中和缩放时还要避开上方突出的命令按钮。
        let viewport = ctx.screen_rect();
        let (_, _, dock_scale) = crate::ui_menu::dock_geometry(viewport);
        screen.max.y = screen.bottom().min(viewport.bottom() - crate::ui_menu::DOCK_HEIGHT * dock_scale);
    }
    if !screen.is_positive() {
        return None;
    }
    let scale = (screen.width() / size.x).min(screen.height() / size.y).min(1.0);
    let transform = egui::emath::TSTransform::from_scaling(scale);
    let bounds = transform.inverse() * screen;
    let id = Id::new(name);
    let area = position.area(ctx, id, size, bounds).order(Order::Middle);
    ctx.set_transform_layer(area.layer(), transform);
    Some(
        area.show(ctx, |ui| {
            ui.set_min_size(size);
            position.handle_drag(ui, id, size, bounds);
            let rect = Rect::from_min_size(ui.next_widget_position(), size);
            contents(ui, rect)
        })
        .inner,
    )
}

//模态遮罩覆盖实际屏幕，里面的固定画布独立缩放，鼠标命中使用同一变换。
pub(crate) fn fitted_modal(
    ctx: &Context,
    name: &'static str,
    size: Vec2,
    contents: impl FnOnce(&mut Ui, Rect),
) -> bool {
    fitted_modal_at(ctx, name, size, WindowPosition::Centered, contents)
}

//把模态窗口的拖动边界和位置放在屏幕坐标内，内部内容和交互按原画布缩放。
pub(crate) fn fitted_modal_at(
    ctx: &Context, name: &'static str, size: Vec2, position: WindowPosition,
    contents: impl FnOnce(&mut Ui, Rect),
) -> bool {
    let screen = ctx.screen_rect();
    if !screen.is_positive() {
        return false;
    }
    let scale = (screen.width() / size.x).min(screen.height() / size.y).min(1.0);
    let id = Id::new(name);
    let modal = egui::Modal::new(id).frame(egui::Frame::NONE);
    let modal = if !matches!(position, WindowPosition::Centered) {
        modal.area(position.area(ctx, id, size * scale, screen)
            .kind(egui::UiKind::Modal).order(Order::Foreground).sense(Sense::hover()))
    } else {
        modal
    };
    let response = modal.show(ctx, |ui| {
        let (viewport, _) = ui.allocate_exact_size(size * scale, Sense::hover());
        let rect = Rect::from_min_size(Pos2::ZERO, size);
        //滚轮按最上层 Area 命中。缩放画布须登记自己的区域，否则只会命中外层遮罩。
        let area = Area::new(id.with("canvas")).order(ui.layer_id().order)
            .fixed_pos(rect.min).default_size(size).constrain_to(rect)
            .sense(Sense::click_and_drag()).fade_in(false);
        ctx.set_sublayer(ui.layer_id(), area.layer());
        ctx.set_transform_layer(area.layer(), egui::emath::TSTransform::new(viewport.min.to_vec2(), scale));
        area.show(ctx, |canvas| {
            canvas.set_clip_rect(rect);
            canvas.set_min_size(size);
            //标题在画布内命中，窗口位置和鼠标位移使用屏幕坐标。
            if position.draggable() {
                let mut handle = title_bar(rect);
                handle.max.x -= 47.0;
                let drag = canvas.interact(handle, id.with("title_drag"), Sense::drag())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if drag.dragged_by(egui::PointerButton::Primary) {
                    let pos = viewport.min + ctx.input(|i| i.pointer.delta());
                    let pos = pos.max(screen.min).min((screen.max - viewport.size()).max(screen.min));
                    ctx.data_mut(|d| d.insert_temp(id.with("position"), pos));
                    ctx.request_repaint();
                }
            }
            contents(canvas, rect);
        });
    });
    response.is_top_modal && response.should_close()
}

//管理面板占用自身的屏幕区域，地图其他位置可继续操作。
pub fn game_window(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    id: &'static str,
    title: impl AsRef<str>,
    preferred_size: Vec2,
    position: WindowPosition,
    open: &mut bool,
    add_contents: impl FnOnce(&mut Ui, &mut UiTextures),
) {
    if !*open {
        return;
    }
    let closed = fitted_area(ctx, id, preferred_size, position, |ui, _| {
        window_content(ui, tex, assets, title.as_ref(), preferred_size, true, add_contents)
    });
    if closed == Some(true) {
        *open = false;
    }
}

//模态窗口阻止背后地图与管理面板接收输入。
pub fn game_modal(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    id: &'static str,
    title: impl AsRef<str>,
    preferred_size: Vec2,
    position: WindowPosition,
    open: &mut bool,
    add_contents: impl FnOnce(&mut Ui, &mut UiTextures),
) {
    if !*open {
        return;
    }
    let bounds = ctx.screen_rect();
    let size = preferred_size.min(bounds.size());
    let id = Id::new(id);
    let area = position
        .area(ctx, id, size, bounds)
        .kind(egui::UiKind::Modal)
        .order(Order::Foreground)
        .sense(Sense::hover());
    let response = egui::Modal::new(id)
        .area(area)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            position.handle_drag(ui, id, size, bounds);
            window_content(ui, tex, assets, title.as_ref(), size, true, add_contents)
        });
    if response.inner || (response.is_top_modal && response.should_close()) {
        *open = false;
    }
}
