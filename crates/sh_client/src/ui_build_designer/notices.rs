use egui::{Area, Color32, Context, Id, Order, Rect, Response, Sense, Vec2, vec2};
use sh_assets::AssetDatabase;

use crate::ui_assets::UiTextures;
use crate::ui_game_skin::border_image;

//同屏最多有任务反馈、普通通知、警报和一条脚本消息。只有实际显示的行占用鼠标区域。
pub(crate) struct Notices {
    next: Rect,
    scale: f32,
}

impl Notices {
    //定位到可用区域右上角，缩小时仍为四条消息留足空间。
    pub(super) fn new(space: Rect) -> Self {
        let scale = (space.height() / 212.0).min(space.width() / 292.0).min(1.0);
        let size = vec2(space.width().min(390.0 * scale), 50.0 * scale);
        Self { next: Rect::from_min_size(space.right_top() - vec2(size.x, 0.0), size), scale }
    }

    //沿用公告的底图和图标。只让徽章随提示音放大，整行点击范围保持不变。
    pub(crate) fn row(&mut self, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
                      id: Id, icon: &str, title: &str, detail: &str, alert: bool, alpha: f32, pulse: f32) -> Response {
        let rect = self.next;
        let scale = self.scale;
        self.next = rect.translate(vec2(0.0, 54.0 * scale));
        Area::new(id.with("designer")).order(Order::Background).fixed_pos(rect.min)
            .default_size(rect.size()).movable(false).constrain(false).fade_in(false).show(ctx, |ui| {
                ui.multiply_opacity(alpha);
                let (r, response) = ui.allocate_exact_size(rect.size(), Sense::click());
                let bg = if alert { "alert_bg_red" } else { "alert_bg" };
                let fill = if alert { Color32::from_rgb(81, 42, 37) } else { Color32::from_rgb(49, 47, 47) };
                ui.painter().rect_filled(r.shrink(4.0 * scale), 1.0, fill);
                let path = format!("stonehearth/ui/game/bulletin/bulletin_notification/images/{bg}.png");
                if let Some(frame) = tex.get_or_load_icon(ctx, assets, &path) {
                    let cuts = [10.0, 10.0, 10.0, 14.0];
                    border_image(ui.painter(), r, &frame, cuts, cuts.map(|v| v * scale), 10.0, Color32::WHITE);
                }
                if let Some(image) = tex.get_or_load_icon(ctx, assets, icon) {
                    let center = r.left_center() + vec2(27.0 * scale, 0.0);
                    let badge = Rect::from_center_size(center, Vec2::splat(32.0 * pulse * scale));
                    super::skin::icon(ui, &image, badge, Color32::WHITE);
                }
                let body = r.with_min_x(r.left() + 53.0 * scale).with_max_x(r.right() - 10.0 * scale);
                let ink = if alert { Color32::from_rgb(255, 192, 0) } else { super::PAPER_GOLD };
                if detail.is_empty() {
                    super::line(ui, body, title, 16.0 * scale, ink);
                } else {
                    super::line(ui, body.with_max_y(r.center().y + scale), title, 15.0 * scale, ink);
                    let first = detail.lines().next().unwrap_or_default();
                    super::line(ui, body.with_min_y(r.center().y), first, 13.0 * scale, Color32::WHITE);
                }
                response.on_hover_ui(|ui| {
                    ui.strong(title);
                    if !detail.is_empty() { ui.label(detail); }
                })
            }).inner
    }
}
