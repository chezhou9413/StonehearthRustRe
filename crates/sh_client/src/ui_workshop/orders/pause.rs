use sh_assets::i18n as lang;
use super::{CraftOrder, CraftQueueOp, RecipeView, SfxKind, UiActions, drag, hover_sound, skin};
use egui::{Align2, Color32, Pos2, Rect, Sense, Ui, vec2};

//侧栏与详情发送相同的目标状态，重复点击不会把服务器上的暂停状态反转两次。
pub(super) fn send(view: &RecipeView<'_>, orders: &[&CraftOrder], order: &CraftOrder, actions: &mut UiActions) {
    let op = CraftQueueOp::SetPaused { order: order.id, paused: !order.paused };
    if drag::emit_queue_op(view.job, view.owner, orders, op, actions) {
        actions.sfx.push(if order.paused { SfxKind::WorkshopResume } else { SfxKind::WorkshopPause });
    }
}

//左上角标记单独暂停，右上角仍可显示正在收尾的批次遇到的问题。
pub(super) fn badge(ui: &Ui, pos: Pos2) {
    let rect = Rect::from_min_size(pos + vec2(4.0, 4.0), vec2(19.0, 19.0));
    ui.painter().rect_filled(rect, 2.0, Color32::from_black_alpha(210));
    for x in [5.0, 11.0] {
        let bar = Rect::from_min_size(rect.min + vec2(x, 4.0), vec2(3.0, 11.0));
        ui.painter().rect_filled(bar, 0.0, Color32::from_rgb(244, 207, 117));
    }
}

//操作区与拖动、撤单分开，只剩待取成品时无需再控制开工。
pub(super) fn control(ui: &Ui, pos: Pos2, view: &RecipeView<'_>, orders: &[&CraftOrder],
                      order: &CraftOrder, actions: &mut UiActions) {
    if order.awaiting_final_pickup() { return; }
    let rect = Rect::from_min_size(pos + vec2(4.0, 55.0), vec2(72.0, 28.0));
    let response = ui.interact(rect, ui.id().with(("pause_order", order.id)), Sense::click());
    hover_sound(&response, actions);
    let (title, tip) = if !order.paused {
        (lang::tr("ui.workshop.pause"), lang::tr("ui.workshop.only_one_suspended_batch_started"))
    } else if view.world.workshops[view.job.index()].paused_for(view.owner, order.mode.is_maintain()) {
        (lang::tr("ui.workshop.resume"), lang::tr("ui.workshop.unlock_list_we_t_start"))
    } else {
        (lang::tr("ui.workshop.resume"), lang::tr("ui.workshop.continue_production_original_order_remaining"))
    };
    let color = if response.hovered() { Color32::from_rgb(114, 92, 56) } else { Color32::from_rgb(71, 61, 48) };
    ui.painter().rect_filled(rect, 2.0, color);
    skin::caption(ui, rect, Align2::CENTER_CENTER, title, 16.0, Color32::from_rgb(250, 220, 161));
    if response.on_hover_text(tip).clicked() { send(view, orders, order, actions); }
}
