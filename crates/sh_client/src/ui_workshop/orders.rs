use sh_assets::i18n as lang;
use super::{WorkshopPage, RecipeView, SfxKind, hover_sound, label};
use crate::ui::{CraftQueueOp, UiActions};
use crate::ui_assets::UiTextures;
use crate::ui_hud::skin;
use egui::{Align2, Color32, Rect, Sense, Ui, Vec2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{CraftOrder, CraftOrderMode, JobId};

//定量单标剩余批数，最后一批尚未收走时提示待取。
fn amount(order: &CraftOrder) -> String {
    if order.awaiting_final_pickup() { return lang::tr("ui.workshop.taken").into(); }
    match order.mode {
        CraftOrderMode::Make(n) => n.saturating_sub(order.completed).to_string(),
        CraftOrderMode::Maintain(n) => format!("= {n}"),
    }
}

//侧栏与详情列表共用查看、置顶和暂停快捷键。
fn select(ui: &Ui, state: &mut WorkshopPage, view: &RecipeView<'_>, orders: &[&CraftOrder], order: &CraftOrder, actions: &mut UiActions) {
    let modifiers = ui.input(|i| i.modifiers);
    if modifiers.shift {
        let op = CraftQueueOp::PlaceAt { order: order.id, target: orders[0].id };
        drag::emit_queue_op(view.job, view.owner, orders, op, actions);
    } else if modifiers.ctrl && !order.awaiting_final_pickup() {
        pause::send(view, orders, order, actions);
        return;
    } else {
        state.inspect(super::WorkshopTarget::order(view.job, order));
    }
    actions.sfx.push(SfxKind::WorkshopHighlight);
}

mod drag;
mod pause;
pub(crate) use drag::Sorting;

//右侧队列和拖动中的订单共用图标、缺料标记及剩余数量。
fn strip_item(
    ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, r: Rect,
    view: &RecipeView<'_>, order: &CraftOrder, trash: bool,
) -> (String, bool) {
    let active = view.world.workshops[view.job.index()].family(order.id).any(|o| o.assigned_to.is_some());
    let image = if active { "queue_active_bg_70" } else { "queue_item_bg_70" };
    skin::picture(ui, tex, assets, &format!("stonehearth/ui/game/show_workshop/images/{image}.png"), r);
    let recipe = view.world.workshop_recipe(view.owner, view.job, &order.recipe_id);
    if let Some(rec) = recipe && !rec.icon_path.is_empty()
        && let Some(t) = tex.get_or_load_icon(ui.ctx(), assets, &rec.icon_path) {
        skin::icon(ui, &t, Rect::from_center_size(r.center_top() + vec2(0.0, 28.0), Vec2::splat(50.0)), Color32::WHITE);
    }
    let (status, issue) = match recipe {
        Some(rec) => view.world.order_status(order, rec, view.sources),
        None => (lang::tr("ui.workshop.current_formulation_available").into(), true),
    };
    if issue {
        let badge = Rect::from_min_size(r.right_top() + vec2(-20.0, 2.0), vec2(15.0, 16.0));
        skin::picture(ui, tex, assets, "stonehearth/ui/game/show_workshop/images/issuesIcon.png", badge);
    }
    if order.paused { pause::badge(ui, r.min); }
    let number = Rect::from_min_max(r.min, r.max - vec2(6.0, 13.0));
    skin::caption(ui, number, Align2::RIGHT_BOTTOM, &amount(order), 12.0, Color32::WHITE);
    if trash {
        skin::caption(ui, r, Align2::CENTER_BOTTOM, &label("workshop_remove_confirm"), 12.0, Color32::RED);
    }
    (status, issue)
}

//两处删除按钮使用同一张原图，空队列的垃圾桶降至三成不透明度。
fn trash_icon(ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect, enabled: bool) {
    if let Some(t) = tex.get_or_load_icon(ui.ctx(), assets, "stonehearth/ui/game/show_workshop/images/trash_button.png") {
        let tint = if enabled { Color32::WHITE } else { Color32::from_white_alpha(77) };
        skin::icon(ui, &t, Rect::from_center_size(rect.center(), t.size_vec2()), tint);
    }
}

//箭头只在有更多订单时显示，拖动期间只作提示不拦截指针，每次滚动一整行。
fn scroll_buttons(
    ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect,
    offset: f32, limit: f32, dragging: bool, actions: &mut UiActions,
) -> f32 {
    for (icon, y, height, step, enabled) in [
        ("queue_up_arrow", -25.0, 24.0, 78.0, offset > 0.5),
        ("queue_down_arrow", 620.0, 23.0, -78.0, offset + 0.5 < limit),
    ] {
        if !enabled { continue; }
        let r = Rect::from_min_size(rect.min + vec2(8.0, y), vec2(56.0, height));
        skin::picture(ui, tex, assets, &format!("stonehearth/ui/game/show_workshop/images/{icon}.png"), r);
        if dragging { continue; }
        let response = ui.interact(r, ui.id().with(icon), Sense::click());
        hover_sound(&response, actions);
        if response.clicked() {
            actions.sfx.push(SfxKind::WorkshopAdjust);
            return step;
        }
    }
    0.0
}

//侧边栏可点回配方或右键撤单，拖动越过底部箭头后进入垃圾桶。
pub(super) fn sidebar(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect,
    view: &RecipeView<'_>, orders: &[&CraftOrder], state: &mut WorkshopPage, focus: bool, actions: &mut UiActions,
) {
    let job = view.job;
    if state.sorting.as_ref().is_some_and(|s| !s.is_strip() && !state.orders_view) {
        state.cancel_sorting();
    }
    let mut list = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
    list.set_clip_rect(rect.intersect(ui.clip_rect()));
    list.spacing_mut().item_spacing.y = 4.0;
    let salt = ("order_strip", view.owner, job);
    let id = list.make_persistent_id(egui::Id::new(salt));
    let limit = (orders.len() as f32 * 78.0 - 4.0 - rect.height()).max(0.0);
    let mut scroll_state = egui::scroll_area::State::load(ui.ctx(), id).unwrap_or_default();
    let mut offset = scroll_state.offset.y.clamp(0.0, limit);
    //虚拟列表只绘制可见行，跳转时先按工单编号找行，再滚动一次。
    if focus && let Some(index) = orders.iter().position(|o| Some(o.id) == state.source_order) {
        let top = index as f32 * 78.0;
        if top < offset || top + 74.0 > offset + rect.height() {
            offset = (top + 37.0 - rect.height() * 0.5).clamp(0.0, limit);
            scroll_state.offset.y = offset;
            scroll_state.store(ui.ctx(), id);
        }
    }
    let was_sorting = state.sorting.is_some();
    let suppress_secondary = drag::take_secondary_cancel(ui);
    let step = scroll_buttons(ui, tex, assets, rect, offset, limit, was_sorting, actions);
    let bin = Rect::from_min_size(rect.min + vec2(0.0, 647.0), vec2(70.0, 83.0));
    skin::picture(ui, tex, assets, "stonehearth/ui/game/show_workshop/images/queue_control_bg_70.png", bin);
    trash_icon(ui, tex, assets, Rect::from_min_size(bin.min, vec2(70.0, 60.0)), !orders.is_empty());
    let hit = bin;
    let scroll = egui::ScrollArea::vertical().id_salt(salt)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .drag_to_scroll(false).show_rows(&mut list, 74.0, orders.len(), |ui, range| {
            if step != 0.0 && !was_sorting {
                ui.scroll_with_delta_animation(vec2(0.0, step), egui::style::ScrollAnimation::duration(0.1));
            }
            let preview = drag::preview(ui, state, job, view.owner, orders, actions, rect, range.start, 74.0, 4.0, Some(hit));
            for row in range {
                let (r, _) = ui.allocate_exact_size(vec2(70.0, 74.0), Sense::hover());
                let Some(index) = preview.as_ref().map_or(Some(row), |p| p.item(row)) else {
                    if let Some(p) = &preview {
                        drag::placeholder(ui, r, p, orders.len(), true);
                    }
                    continue;
                };
                let Some(&order) = orders.get(index) else { continue; };
                let (status, issue) = strip_item(ui, tex, assets, r, view, order, false);
                if state.source_order == Some(order.id) {
                    ui.painter().rect_stroke(r, 0.0, (2.0, Color32::GOLD), egui::StrokeKind::Inside);
                }
                if was_sorting || suppress_secondary || preview.is_some() || state.sorting.is_some() {
                    continue;
                }
                let resp = ui.interact(r, ui.id().with(order.id), Sense::click_and_drag());
                drag::start(&resp, state, job, view.owner, orders, index, true);
                hover_sound(&resp, actions);
                let recipe = view.world.workshop_recipe(view.owner, job, &order.recipe_id);
                let resp = resp.on_hover_ui(|ui| {
                    if let Some(recipe) = recipe { ui.strong(&recipe.name); }
                    ui.colored_label(if issue { Color32::LIGHT_RED } else { Color32::WHITE }, status);
                    super::outputs::on_bench(ui, view, order, Color32::WHITE);
                    ui.weak(lang::tr("ui.workshop.left_see_recipe_right_cancel"));
                    if !order.awaiting_final_pickup() { ui.weak(lang::tr("ui.workshop.shift_left_pause_restore_list")); }
                });
                if resp.secondary_clicked() {
                    if drag::emit_queue_op(job, view.owner, orders, CraftQueueOp::Remove(order.id), actions) {
                        actions.sfx.push(SfxKind::WorkshopTrash);
                    }
                } else if resp.clicked() && recipe.is_some() {
                    select(ui, state, view, orders, order, actions);
                }
            }
            preview
        });
    if let Some(p) = scroll.inner {
        drag::edge_scroll_hints(ui, rect, p.can_scroll_up, p.can_scroll_down, Some(&p), true);
        if p.auto_scroll != 0.0 {
            let (arrow_y, arrow_h) = if p.auto_scroll > 0.0 { (-25.0, 24.0) } else { (620.0, 23.0) };
            let arrow = Rect::from_min_size(rect.min + vec2(8.0, arrow_y), vec2(56.0, arrow_h));
            ui.painter().rect_stroke(arrow, 2.0, (2.0, Color32::from_rgb(255, 204, 64)), egui::StrokeKind::Inside);
        }
        if p.trash {
            ui.painter().rect_filled(bin, 0.0, Color32::from_rgba_unmultiplied(190, 40, 35, 70));
            ui.painter().rect_stroke(bin, 0.0, (2.0, Color32::from_rgb(255, 96, 88)), egui::StrokeKind::Inside);
        }
        if let Some(order) = orders.iter().copied().find(|o| o.id == p.order_id) {
            let y = p.center.clamp(rect.top() - 28.0, bin.bottom() - 24.0);
            let r = Rect::from_center_size(egui::pos2(rect.center().x, y), vec2(70.0, 74.0));
            strip_item(ui, tex, assets, r, view, order, p.trash);
            drag::floating_frame(ui, r, &p, true);
        }
    }
}

//详情行使用底图与工匠头像。详细进度和实际库存可在悬停时查看。
fn detail(
    ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, row: Rect,
    view: &RecipeView<'_>, order: &CraftOrder, deleting: bool,
) -> String {
    let at = |x, y, w, h| Rect::from_min_size(row.min + vec2(x, y), vec2(w, h));
    let world = view.world;
    match view.job {
        JobId::Blacksmith | JobId::Engineer => { ui.painter().rect_filled(row, 0.0, Color32::from_rgb(33, 39, 44)); }
        JobId::Carpenter | JobId::Cook | JobId::Weaver | JobId::Herbalist => {
            ui.painter().rect_filled(row, 0.0, Color32::from_rgb(31, 30, 30));
        }
        _ => {}
    }
    let icon = at(5.0, 10.0, 75.0, 78.0);
    let queue = &world.workshops[view.job.index()];
    let worker = queue.family(order.id).find_map(|o| o.assigned_to);
    let active = worker.is_some();
    let workers = queue.family(order.id).filter(|o| o.assigned_to.is_some()).count();
    let products = queue.family(order.id).map(CraftOrder::product_units).sum::<u32>();
    let image = if active { "queueItemListActive" } else { "queueItemList" };
    let frame = if active { at(0.0, 0.0, 85.0, 90.0) } else { icon };
    skin::picture(ui, tex, assets, &format!("stonehearth/ui/game/show_workshop/images/{image}.png"), frame);
    let count = match order.mode {
        CraftOrderMode::Make(_) if !order.awaiting_final_pickup() => format!("× {}", amount(order)),
        _ => amount(order),
    };
    skin::caption(ui, at(85.0, 0.0, 60.0, 90.0), Align2::CENTER_CENTER, &count, 18.0, Color32::WHITE);
    let end = row.width() - 90.0;
    let bin = at(end, 3.0, 80.0, 46.0);
    if deleting { ui.painter().rect_filled(bin, 2.0, Color32::from_rgb(117, 46, 39)); }
    trash_icon(ui, tex, assets, bin, true);
    let Some(recipe) = world.workshop_recipe(view.owner, view.job, &order.recipe_id) else {
        let message = lang::trf("ui.workshop.current_formulation_available_cancelled_retired", &[format_args!("{}", order.recipe_id)]);
        skin::caption(ui, at(155.0, 0.0, end - 155.0, 90.0), Align2::LEFT_CENTER, &message, 18.0, Color32::LIGHT_RED);
        return message;
    };
    if !recipe.icon_path.is_empty() && let Some(t) = tex.get_or_load_icon(ui.ctx(), assets, &recipe.icon_path) {
        skin::icon(ui, &t, at(10.0, 15.0, 60.0, 60.0), Color32::WHITE);
    }
    skin::caption(ui, at(155.0, 0.0, 200.0, 90.0), Align2::LEFT_CENTER, &recipe.name, 18.0, Color32::WHITE);
    if let Some(c) = worker.and_then(|id| world.citizens.by_id(id))
        && let Some(portrait) = tex.get_or_render_member_portrait(ui.ctx(), assets, c.race, c.outfit_style,
            c.appearance_id, c.has_trait_uri("stonehearth:traits:magnificent_beard"))
    {
        skin::icon(ui, &portrait, at(355.0, 10.5, 65.0, 69.0), Color32::WHITE);
    }
    let (status, issue) = world.order_status(order, recipe, view.sources);
    let processing = queue.family(order.id).any(|o| o.unattended_period().is_some());
    let (line, color) = if issue {
        (status.clone(), Color32::LIGHT_RED)
    } else if processing {
        (status.clone(), Color32::LIGHT_GREEN)
    } else if order.paused {
        let text = if products > 0 { lang::trf("ui.workshop.paused_pending_items", &[format_args!("{products}")]) }
            else if active { lang::trf("ui.workshop.pause_new_batch_end_line", &[format_args!("{workers}")]) }
            else { lang::tr("ui.workshop.list_suspended").into() };
        (text, Color32::from_rgb(237, 208, 122))
    } else if products > 0 {
        (lang::trf("ui.workshop.duty_man_stage_s_waiting", &[format_args!("{workers}"), format_args!("{products}")]), Color32::from_rgb(237, 208, 122))
    } else if workers > 1 {
        (lang::trf("ui.workshop.people_make_parallel", &[format_args!("{workers}")]), Color32::LIGHT_GREEN)
    } else if active {
        (label("crafting_status"), Color32::LIGHT_GREEN)
    } else if world.workshops[view.job.index()].paused(view.owner) {
        (label("workshop_paused_status"), Color32::LIGHT_GRAY)
    } else {
        (label("crafting_status_queued"), Color32::from_rgb(215, 189, 133))
    };
    let notice = at(430.0, 0.0, end - 437.0, 90.0);
    if issue || processing || products > 0 || order.paused {
        //工作台、工匠等级与原料缺口分行显示，长译名在删除按钮前换行。
        let mut job = egui::text::LayoutJob::simple(line, crate::ui_game_skin::control_font(16.0), color, notice.width());
        job.wrap.max_rows = 4;
        let painter = ui.painter().with_clip_rect(notice.intersect(ui.clip_rect()));
        let text = painter.layout_job(job);
        let top = notice.left_center() - vec2(0.0, text.size().y * 0.5);
        painter.galley(top, text, color);
    } else {
        skin::caption(ui, notice, Align2::LEFT_CENTER, &line, 18.0, color);
    }
    let done = match order.mode {
        CraftOrderMode::Make(n) => lang::trf("ui.workshop.completed_batch", &[format_args!("{}", order.completed), format_args!("{n}")]),
        CraftOrderMode::Maintain(n) => {
            let output = view.sources.output(world, recipe);
            lang::trf("ui.workshop.inventory_expected_re_production_items", &[format_args!("{}", output.available),
                        format_args!("{n}"),
                        format_args!("{}", output.incoming)])
        }
    };
    let mut progress = queue.family(order.id).filter(|o| o.assigned_to.is_some() || o.on_bench())
        .map(|o| match o.unattended_period() {
            Some(_) if o.seasonal_pause() => lang::tr("ui.workshop.s_out_production").to_owned(),
            Some((start, until)) => {
                let elapsed = world.tick_count.min(until).saturating_sub(start);
                lang::trf("ui.workshop.workspace", &[format_args!("{}", o.unattended_stage().unwrap()),
                            format_args!("{}", recipe.unattended_times.len()),
                            format_args!("{:.0}", elapsed as f32 * 100.0 / (until - start) as f32)])
            }
            None if !recipe.unattended_times.is_empty() && o.batch_seconds.is_some() =>
                lang::trf("ui.workshop.end", &[format_args!("{:.0}", o.progress * 100.0)]),
            None => format!("{:.0}%", o.progress * 100.0),
        }).collect::<Vec<_>>();
    if progress.is_empty() { progress.push("0%".to_owned()); }
    lang::trf("ui.workshop.batch_progress", &[format_args!("{}", recipe.name),
                format_args!("{done}"),
                format_args!("{}", progress.join(lang::tr("ui.common.list_separator"))),
                format_args!("{status}")])
}

//订单详情和窄队列共用订单编号，各自保持独立的滚动位置。
pub(super) fn order_list(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, view: &RecipeView<'_>,
    orders: &[&CraftOrder], state: &mut WorkshopPage, actions: &mut UiActions,
) {
    let job = view.job;
    let rect = ui.max_rect();
    let limit = (orders.len() as f32 * 92.0 - 2.0 - rect.height()).max(0.0);
    let was_sorting = state.sorting.is_some();
    ui.spacing_mut().item_spacing.y = 2.0;
    let scroll = egui::ScrollArea::vertical().id_salt(("workshop_orders", view.owner, job)).drag_to_scroll(false)
        .show_rows(ui, 90.0, orders.len(), |ui, range| {
            let preview = drag::preview(ui, state, job, view.owner, orders, actions, rect, range.start, 90.0, 2.0, None);
            for i in range {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 90.0), Sense::hover());
                let Some(index) = preview.as_ref().map_or(Some(i), |p| p.item(i)) else {
                    if let Some(p) = &preview {
                        drag::placeholder(ui, row, p, orders.len(), false);
                    }
                    continue;
                };
                let Some(&order) = orders.get(index) else { continue; };
                if was_sorting || preview.is_some() || state.sorting.is_some() {
                    detail(ui, tex, assets, row, view, order, false);
                    if state.source_order == Some(order.id) {
                        ui.painter().rect_stroke(row, 0.0, (2.0, Color32::GOLD), egui::StrokeKind::Inside);
                    }
                    continue;
                }
                let handle = Rect::from_min_max(row.min, row.max - vec2(90.0, 0.0));
                let drag = ui.interact(handle, ui.id().with(("sort_order", order.id)), Sense::click_and_drag());
                drag::start(&drag, state, job, view.owner, orders, index, false);
                let bin = Rect::from_min_size(handle.right_top() + vec2(0.0, 3.0), vec2(80.0, 46.0));
                let delete = ui.interact(bin, ui.id().with(("delete_order", order.id)), Sense::click());
                let tip = detail(ui, tex, assets, row, view, order, delete.hovered());
                pause::control(ui, handle.right_top(), view, orders, order, actions);
                if state.source_order == Some(order.id) {
                    ui.painter().rect_stroke(row, 0.0, (2.0, Color32::GOLD), egui::StrokeKind::Inside);
                }
                hover_sound(&delete, actions);
                if delete.on_hover_text(lang::tr("ui.workshop.cancel_revert")).clicked()
                    && drag::emit_queue_op(job, view.owner, orders, CraftQueueOp::Remove(order.id), actions)
                {
                    actions.sfx.push(SfxKind::WorkshopTrash);
                }
                let drag = drag.on_hover_ui(|ui| {
                    ui.label(tip);
                    ui.weak(lang::tr("ui.workshop.shift_left_pause_restore_list"));
                    super::outputs::on_bench(ui, view, order, Color32::WHITE);
                });
                if drag.clicked() && view.world.workshop_recipe(view.owner, job, &order.recipe_id).is_some() {
                    select(ui, state, view, orders, order, actions);
                }
            }
            preview
        });
    let offset = scroll.state.offset.y.clamp(0.0, limit);
    let can_up = scroll.inner.map_or(offset > 0.5, |p| p.can_scroll_up);
    let can_down = scroll.inner.map_or(offset + 0.5 < limit, |p| p.can_scroll_down);
    drag::edge_scroll_hints(ui, scroll.inner_rect, can_up, can_down, scroll.inner.as_ref(), false);
    if let Some(p) = scroll.inner
        && let Some(order) = orders.iter().copied().find(|o| o.id == p.order_id)
    {
        let min_y = scroll.inner_rect.top() + 28.0;
        let max_y = (scroll.inner_rect.bottom() - 28.0).max(min_y);
        let center = egui::pos2(scroll.inner_rect.center().x, p.center.clamp(min_y, max_y));
        let row = Rect::from_center_size(center, vec2(scroll.inner_rect.width(), 90.0));
        ui.painter().rect_filled(row, 0.0, Color32::from_black_alpha(208));
        detail(ui, tex, assets, row, view, order, false);
        drag::floating_frame(ui, row, &p, false);
    }
}
