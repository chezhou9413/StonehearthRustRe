use egui::{Align2, Area, Color32, Context, FontId, Id, LayerId, Order, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::ui_game_skin::{control_font, outlined};

//记录本帧真正可见的控件，高亮框不拦截目标操作，提示卡独立承接输入避免穿透。
#[derive(Clone, Copy)]
pub(super) struct Hint {
    rect: Rect,
    title: &'static str,
    description: &'static str,
    margin: f32,
}

//负值从底边定位，正值从顶边定位，零表示默认居中。
pub fn highlight(ui: &Ui, rect: Rect, title: &'static str, description: &'static str, margin: f32) {
    if !ui.is_visible() || !ui.is_enabled() { return; }
    let visible = ui.clip_rect().intersect(rect);
    if !visible.is_positive() { return; }
    let transform = ui.ctx().layer_transform_to_global(ui.layer_id()).unwrap_or_default();
    let screen_rect = (transform * visible).intersect(ui.ctx().screen_rect());
    if !screen_rect.is_positive() { return; }
    let hint = Hint { rect: screen_rect, title, description, margin };
    ui.ctx().data_mut(|d| d.insert_temp(Id::new("tutorial_target"), Some(hint)));
}

impl Hint {
    //目标窗口关闭或控件滚出可视范围后不再使用上一帧的坐标。
    pub(super) fn take(ctx: &Context) -> Option<Self> {
        ctx.data_mut(|d| d.remove_temp::<Option<Self>>(Id::new("tutorial_target")).flatten())
    }

    //按明暗周期绘制八像素边框，提示卡避让目标并在独立顶层区域内拦截点击。
    pub(super) fn draw(self, ctx: &Context) {
        let screen = ctx.screen_rect();
        if !screen.is_positive() { return; }
        let frame_painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("tutorial_help")));
        let pulse = ctx.input(|i| (0.5 - 0.5 * (i.time * std::f64::consts::PI / 0.8).cos()) as f32);
        let gold = |alpha: f32| Color32::from_rgba_unmultiplied(255, 192, 0, (alpha * 255.0) as u8);
        frame_painter.rect_filled(self.rect, 0.0, gold(pulse * 0.4));
        frame_painter.rect_stroke(self.rect, 0.0, Stroke::new(8.0_f32, gold(0.3 + pulse * 0.7)), egui::StrokeKind::Outside);

        let width = screen.width().min(564.0);
        let body = frame_painter.layout(
            self.description.into(),
            FontId::proportional(16.0),
            Color32::WHITE,
            (width - 34.0).max(1.0),
        );
        let height = if self.description.is_empty() { 63.0 } else { 72.0 + body.size().y };
        let clamp_rect = |x: f32, y: f32| {
            let x = x.clamp(screen.left(), (screen.right() - width).max(screen.left()));
            let y = y.clamp(screen.top(), (screen.bottom() - height).max(screen.top()));
            Rect::from_min_size(pos2(x, y), vec2(width, height))
        };
        let center_x = screen.center().x - width * 0.5;
        let top = if self.margin < 0.0 {
            screen.bottom() + self.margin - height
        } else if self.margin > 0.0 {
            screen.top() + self.margin
        } else {
            screen.center().y - height * 0.5
        };
        let avoid = self.rect.expand(12.0);
        let mut popup = clamp_rect(center_x, top);
        if popup.intersects(avoid) {
            let candidates = [
                clamp_rect(center_x, self.rect.top() - height - 20.0),
                clamp_rect(center_x, self.rect.bottom() + 20.0),
                clamp_rect(self.rect.left() - width - 20.0, self.rect.center().y - height * 0.5),
                clamp_rect(self.rect.right() + 20.0, self.rect.center().y - height * 0.5),
            ];
            let overlap = |r: Rect| {
                let inter = r.intersect(avoid);
                if inter.is_positive() { inter.width() * inter.height() } else { 0.0 }
            };
            if let Some(best) = candidates.into_iter().min_by(|a, b| overlap(*a).total_cmp(&overlap(*b)))
                && overlap(best) < overlap(popup)
            {
                popup = best;
            }
        }
        let intercept = !popup.intersects(self.rect);
        Area::new(Id::new("tutorial_help_popup"))
            .order(Order::Tooltip)
            .fixed_pos(popup.min)
            .movable(false)
            .constrain(false)
            .interactable(intercept)
            .fade_in(false)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(popup.size(), if intercept { Sense::click_and_drag() } else { Sense::hover() });
                let painter = ui.painter();
                painter.rect(
                    rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(108, 96, 72, 204),
                    Stroke::new(3.0_f32, Color32::BLACK),
                    egui::StrokeKind::Inside,
                );
                outlined(
                    painter,
                    rect.center_top() + vec2(0.0, 17.0),
                    Align2::CENTER_TOP,
                    self.title,
                    control_font(24.0),
                    Color32::from_rgb(255, 192, 0),
                    Color32::BLACK,
                );
                if !self.description.is_empty() {
                    painter.galley(
                        pos2(rect.center().x - body.size().x * 0.5, rect.top() + 54.0),
                        body,
                        Color32::WHITE,
                    );
                }
            });
    }
}
