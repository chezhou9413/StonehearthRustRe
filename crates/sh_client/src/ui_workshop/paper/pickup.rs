use sh_assets::i18n as lang;
use crate::ui_build_designer::list_clicked;
use crate::ui_hud::skin::fitted_caption;
use egui::{Align2, Color32, CornerRadius, CursorIcon, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sh_sim::work_supplies::{PickupIssue, PickupTarget};
use crate::ui::SelectedTarget;

//渲染工坊配方页的原料断路提示，点击返回货源定位链接。
pub(super) fn notice(ui: &mut Ui, problem: &PickupIssue) -> Option<super::RequirementLink> {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let hovered = resp.hovered();
    let bg = if hovered { Color32::from_rgba_unmultiplied(116, 44, 34, 230) } else { Color32::from_rgba_unmultiplied(88, 34, 28, 205) };
    let border = if hovered { Color32::from_rgba_unmultiplied(238, 168, 132, 235) } else { Color32::from_rgba_unmultiplied(186, 104, 84, 175) };
    ui.painter().rect(rect, CornerRadius::same(4), bg, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    let inner = rect.shrink2(vec2(10.0_f32.min(rect.width() * 0.5), 0.0));
    let right_x = (inner.max.x - 72.0).max(inner.min.x);
    let right = Rect::from_min_max(pos2(right_x, inner.min.y), inner.max);
    let left = Rect::from_min_max(inner.min, pos2((right_x - 8.0).max(inner.min.x), inner.max.y));
    let label = lang::trf("ui.workshop.yes_i_t_get", &[format_args!("{}", problem.label), format_args!("{}", problem.shortage)]);
    let right_color = if hovered { Color32::from_rgb(255, 232, 176) } else { Color32::from_rgb(232, 194, 142) };
    let clip = ui.clip_rect();
    ui.set_clip_rect(clip.intersect(left));
    fitted_caption(ui, left, Align2::LEFT_CENTER, &label, 14.0, 12.0, Color32::from_rgb(248, 224, 210));
    ui.set_clip_rect(clip.intersect(right));
    fitted_caption(ui, right, Align2::RIGHT_CENTER, lang::tr("ui.workshop.locate_source"), 14.0, 12.0, right_color);
    ui.set_clip_rect(clip);
    let c = problem.cell;
    let tip = lang::trf("ui.workshop.s_plenty_stock_town_still", &[format_args!("{}", problem.label),
            format_args!("{}", problem.shortage),
            format_args!("{}", problem.source),
            format_args!("{}", c.x),
            format_args!("{}", c.y),
            format_args!("{}", c.z)]);
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
    let selection = match problem.target {
        PickupTarget::Ground(id) => Some(SelectedTarget::DroppedItem(id)),
        PickupTarget::Container(id) => Some(SelectedTarget::Furniture(id)),
        PickupTarget::Camp => None,
    };
    list_clicked(&resp).then_some(super::RequirementLink::Pickup(c, selection))
}
