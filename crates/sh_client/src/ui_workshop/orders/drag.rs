use super::{CraftQueueOp, SfxKind, UiActions, WorkshopPage};
use crate::ui_hud::skin;
use egui::{Align2, Color32, PointerButton, Rect, Response, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use sh_sim::{CraftOrder, JobId};

mod markers;
pub(super) use markers::{placeholder, floating_frame, edge_scroll_hints};

//一次交互只提交一条命令，订单编号和归属必须仍与当前视图一致。
pub(super) fn emit_queue_op(job: JobId, owner: u8, orders: &[&CraftOrder], op: CraftQueueOp, actions: &mut UiActions) -> bool {
    let present = |id| orders.iter().any(|o| o.id == id && o.owner == owner);
    let valid = match &op {
        CraftQueueOp::Remove(id) => present(*id),
        CraftQueueOp::PlaceAt { order, target } => order != target && present(*order) && present(*target),
        CraftQueueOp::SetPaused { order, paused } => orders.iter().any(|o|
            o.id == *order && o.owner == owner && o.paused != *paused && !o.awaiting_final_pickup()),
        CraftQueueOp::TogglePause | CraftQueueOp::SetGroupPaused { .. } => true,
    };
    if !valid || actions.craft_queue_action.is_some() { return false; }
    actions.craft_queue_action = Some((job, op));
    true
}

//以稳定订单编号追踪拖动状态，并记录上一帧可见队列与目标以防松手错序。
pub(crate) struct Sorting {
    job: JobId,
    owner: u8,
    order_id: u32,
    strip: bool,
    grab: f32,
    trash: bool,
    visible_ids: Vec<u32>,
}

//记录右键取消拖动状态，避免同一次右键穿透到侧栏误删工单。
fn cancel_secondary_id() -> egui::Id {
    egui::Id::new("workshop_order_drag_cancel_secondary")
}

//消费右键取消拖动后的屏蔽标记，直到本次右键完全抬起。
pub(super) fn take_secondary_cancel(ui: &Ui) -> bool {
    let id = cancel_secondary_id();
    let active = ui.ctx().data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    if !active {
        return false;
    }
    let (pressed, down, released) = ui.input(|i| (
        i.pointer.button_pressed(PointerButton::Secondary),
        i.pointer.secondary_down(),
        i.pointer.secondary_released(),
    ));
    if !pressed && !down && !released {
        ui.ctx().data_mut(|d| d.insert_temp(id, false));
        return false;
    }
    if !down {
        ui.ctx().data_mut(|d| d.insert_temp(id, false));
    }
    true
}

impl Sorting {
    //拖动期间若窗口失焦、禁用、取消按键或当前拖动订单消失，立即结束排序。
    pub(crate) fn valid(&self, ui: &Ui, orders: &[&CraftOrder]) -> bool {
        let secondary_cancel = ui.is_enabled()
            && ui.input(|i| i.focused && i.pointer.button_pressed(PointerButton::Secondary));
        if secondary_cancel {
            ui.ctx().data_mut(|d| d.insert_temp(cancel_secondary_id(), true));
        }
        let active_input = ui.is_enabled() && ui.input(|i| {
            i.focused
                && !i.key_pressed(egui::Key::Escape)
                && !secondary_cancel
                && (i.pointer.primary_down() || i.pointer.primary_released())
        });
        active_input && orders.iter().any(|o| o.id == self.order_id && o.owner == self.owner)
    }

    //区分侧栏拖动与详细列表拖动。
    pub(super) fn is_strip(&self) -> bool {
        self.strip
    }
}

//当前帧的占位索引、跟随图块位置以及自动滚动状态。
#[derive(Clone, Copy)]
pub(super) struct Preview {
    pub order_id: u32,
    pub from: usize,
    pub to: usize,
    pub center: f32,
    pub inside: bool,
    pub trash: bool,
    pub auto_scroll: f32,
    pub can_scroll_up: bool,
    pub can_scroll_down: bool,
}

impl Preview {
    //为拖动项腾出目标行，相邻的条目随指针移动补位。
    pub fn item(&self, row: usize) -> Option<usize> {
        if row == self.to {
            return None;
        }
        if (self.from..self.to).contains(&row) {
            return Some(row + 1);
        }
        if self.to < row && row <= self.from {
            return Some(row - 1);
        }
        Some(row)
    }

    //判断松手后是否会真正改变订单顺序。
    pub fn will_move(&self) -> bool {
        self.inside && !self.trash && self.to != self.from
    }
}

//保留按下时的局部偏移并限制在条目高度内，避免缩放或滑入动画导致图块跳偏。
pub(super) fn start(
    response: &Response,
    state: &mut WorkshopPage,
    job: JobId,
    owner: u8,
    orders: &[&CraftOrder],
    from: usize,
    strip: bool,
) {
    if state.sorting.is_some()
        || !response.drag_started_by(PointerButton::Primary)
        || !response.ctx.input(|i| i.pointer.primary_down())
    {
        return;
    }
    let Some(order) = orders.get(from).copied().filter(|o| o.owner == owner) else {
        return;
    };
    let from_global = response
        .ctx
        .layer_transform_from_global(response.layer_id)
        .unwrap_or_default();
    let local = response
        .ctx
        .input(|i| i.pointer.press_origin())
        .map(|p| from_global * p)
        .or_else(|| response.interact_pointer_pos());
    let Some(local) = local else {
        return;
    };
    let half_h = response.rect.height() * 0.5;
    state.sorting = Some(Sorting {
        job,
        owner,
        order_id: order.id,
        strip,
        grab: (response.rect.center().y - local.y).clamp(-half_h, half_h),
        trash: false,
        visible_ids: orders.iter().map(|o| o.id).collect(),
    });
    response.ctx.request_repaint();
}

//计算拖动目标、处理边缘自动滚动，并在松手时按稳定订单编号提交结果。
#[allow(clippy::too_many_arguments)]
pub(super) fn preview(
    ui: &Ui,
    state: &mut WorkshopPage,
    job: JobId,
    owner: u8,
    orders: &[&CraftOrder],
    actions: &mut UiActions,
    viewport: Rect,
    first: usize,
    row_height: f32,
    spacing: f32,
    trash_rect: Option<Rect>,
) -> Option<Preview> {
    let sorting_here = state.sorting.as_ref().is_some_and(|d|
        d.strip == trash_rect.is_some() && orders.iter().any(|o| o.id == d.order_id));
    if !sorting_here {
        return None;
    }
    let drag = state.sorting.as_mut()?;
    if drag.job != job || drag.owner != owner {
        state.cancel_sorting();
        return None;
    }
    let Some(from) = orders.iter().position(|o| o.id == drag.order_id && o.owner == owner) else {
        state.cancel_sorting();
        return None;
    };
    let released = ui.input(|i| i.pointer.primary_released());
    let Some(pointer) = ui.ctx().pointer_latest_pos() else {
        if released {
            state.cancel_sorting();
        }
        return None;
    };
    let in_screen = ui.ctx().screen_rect().contains(pointer);
    let p = ui
        .ctx()
        .layer_transform_from_global(ui.layer_id())
        .unwrap_or_default()
        * pointer;
    let drop_rect = viewport;
    let trash = in_screen && trash_rect.is_some_and(|r| r.contains(p));
    if trash && !drag.trash {
        actions.sfx.push(SfxKind::WorkshopHighlight);
    }

    let stride = row_height + spacing;
    let content_top = ui.max_rect().top() - first as f32 * stride;
    let content_height = (orders.len() as f32 * stride - spacing).max(0.0);
    let max_offset = (content_height - viewport.height()).max(0.0);
    let offset = (viewport.top() - content_top).clamp(0.0, max_offset);
    let can_scroll_up = offset > 0.5;
    let can_scroll_down = offset + 0.5 < max_offset;

    let edge_zone = (if drag.strip { 56.0_f32 } else { 64.0 }).min(viewport.height() * 0.25);
    let scroll_x_ok = in_screen && !trash && p.x >= drop_rect.left() && p.x <= drop_rect.right();
    let mut auto_scroll = 0.0_f32;
    if scroll_x_ok {
        if can_scroll_up && p.y < viewport.top() + edge_zone && p.y >= viewport.top() - 28.0 {
            let t = ((viewport.top() + edge_zone - p.y) / edge_zone).clamp(0.0, 1.0);
            auto_scroll = egui::lerp(0.25..=1.0, t * t);
        } else if can_scroll_down && p.y > viewport.bottom() - edge_zone && p.y <= viewport.bottom() + 24.0 {
            let t = ((p.y - (viewport.bottom() - edge_zone)) / edge_zone).clamp(0.0, 1.0);
            auto_scroll = -egui::lerp(0.25..=1.0, t * t);
        }
    }

    let inside = in_screen && !trash && drop_rect.contains(p);
    let center = p.y + drag.grab;
    let to = if inside && !orders.is_empty() {
        let low = viewport.top() + 1.0;
        let high = (viewport.bottom() - 1.0).max(low);
        let sample_y = center.clamp(low, high);
        (((sample_y - content_top).max(0.0) / stride).floor() as usize).min(orders.len() - 1)
    } else {
        from
    };

    //提交时要求指针仍在可见目标上。松手这一帧若刚好有其他订单完成，取消本次排序。
    if released {
        let order = drag.order_id;
        let same_queue = drag.visible_ids.iter().copied().eq(orders.iter().map(|o| o.id));
        state.cancel_sorting();
        if same_queue && ui.is_enabled() {
            if trash {
                if emit_queue_op(job, owner, orders, CraftQueueOp::Remove(order), actions) {
                    actions.sfx.push(SfxKind::WorkshopTrash);
                }
            } else if inside && to != from {
                emit_queue_op(job, owner, orders, CraftQueueOp::PlaceAt { order, target: orders[to].id }, actions);
            }
        }
        return None;
    }

    if auto_scroll != 0.0 {
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        let raw = auto_scroll * 760.0 * dt;
        let delta = if raw > 0.0 {
            raw.min(offset)
        } else {
            -((-raw).min(max_offset - offset))
        };
        if delta.abs() > 0.01 {
            ui.scroll_with_delta_animation(vec2(0.0, delta), egui::style::ScrollAnimation::none());
            ui.ctx().request_repaint();
        } else {
            auto_scroll = 0.0;
        }
    }

    drag.trash = trash;
    drag.visible_ids.clear();
    drag.visible_ids.extend(orders.iter().map(|o| o.id));

    Some(Preview {
        order_id: drag.order_id,
        from,
        to,
        center,
        inside,
        trash,
        auto_scroll,
        can_scroll_up,
        can_scroll_down,
    })
}
