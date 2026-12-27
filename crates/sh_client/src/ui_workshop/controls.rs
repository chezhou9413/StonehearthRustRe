use sh_assets::i18n as lang;
use super::{WorkshopPage, RecipeView, SfxKind, hover_sound, label};
use crate::ui::{CraftQueueOp, UiActions};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{control_font, radio};
use crate::ui_hud::skin;
use egui::{Align2, Color32, Rect, Sense, Ui, Vec2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{CraftOrderMode, JobId, ResolvedRecipe};

//开关牌翻面用时两百毫秒，经过侧面时再切换字样和底图。
pub(super) fn sign(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect,
    job: JobId, paused: bool, actions: &mut UiActions,
) {
    let id = ui.id().with(("workshop_state", job));
    let response = ui.interact(rect, id, Sense::click());
    let t = ui.ctx().animate_bool_with_time(id, paused, 0.2);
    let closed = t >= 0.5;
    let scale = (2.0 * t - 1.0).abs();
    let angle = (8.0 * t - 4.0).to_radians();
    let rotate = egui::emath::Rot2::from_angle(angle);
    let sprite = if closed { "sign_yellow" } else { "sign_green" };
    let path = format!("stonehearth/ui/game/show_workshop/images/{sprite}.png");
    if let Some(icon) = tex.get_or_load_icon(ui.ctx(), assets, &path) {
        let mut mesh = egui::Mesh::with_texture(icon.id());
        mesh.add_rect_with_uv(rect, Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
        for v in &mut mesh.vertices {
            let offset = v.pos - rect.center();
            v.pos = rect.center() + rotate * vec2(offset.x * scale, offset.y);
        }
        ui.painter().add(mesh);
    }
    if scale > 0.65 {
        let color = if response.hovered() { Color32::GOLD } else { Color32::WHITE };
        let text = label(if closed { "workshop_closed" } else { "workshop_open" });
        for (offset, tint) in [(2.0, Color32::BLACK), (0.0, color)] {
            let line = ui.painter().layout_no_wrap(text.clone(), control_font(28.0), tint);
            let origin = rect.center() + rotate * (vec2(0.0, 24.0 + offset) - line.size() * 0.5);
            ui.painter().add(egui::epaint::TextShape::new(origin, line, tint).with_angle(angle));
        }
    }
    if response.on_hover_text(if paused { lang::tr("ui.workshop.restore_production_queue") } else { lang::tr("ui.workshop.pause_production_queues") }).clicked() {
        actions.craft_queue_action = Some((job, CraftQueueOp::TogglePause));
        actions.sfx.push(if paused { SfxKind::WorkshopResume } else { SfxKind::WorkshopPause });
    }
}

//条件不足时点“仍然加入队列”只展开下单选项，数量和模式由玩家确认。
pub(super) fn options(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect, tool: &str,
    view: &RecipeView<'_>, recipe: &ResolvedRecipe, state: &mut WorkshopPage, actions: &mut UiActions, teaching: bool,
) {
    let teach = teaching && view.world.tutorial_bench_recipe(recipe);
    let missing = view.world.ingredient_shortages(view.owner, &recipe.ingredients, None, view.stock);
    if !state.queue_anyway && !view.full && let Some(reason) = view.blocker(recipe, &missing) {
        let top = Rect::from_min_max(rect.min, rect.right_center());
        let title = if state.source_order.is_some() {
            lang::tr("ui.workshop.additional_order_unmet").to_owned()
        } else { label("requirements_unmet_general") };
        skin::caption(ui, top, Align2::CENTER_CENTER, &title, 23.0, Color32::LIGHT_RED);
        let button = Rect::from_center_size(rect.center() + vec2(0.0, 33.0), vec2(300.0, 57.0));
        skin::picture(ui, tex, assets, "stonehearth/ui/game/show_workshop/images/queueAnyway.png", button);
        let response = ui.interact(button, ui.id().with("queue_anyway"), Sense::click());
        let color = if response.hovered() { Color32::GOLD } else { Color32::WHITE };
        skin::caption(ui, button, Align2::CENTER_CENTER, &label("queue_anyway"), 21.0, color);
        hover_sound(&response, actions);
        if response.on_hover_ui(|ui| {
            ui.strong(reason);
            view.tooltip(ui, recipe, &missing);
        }).clicked() {
            state.queue_anyway = true;
            actions.sfx.push(SfxKind::WorkshopHighlight);
        }
        if teach {
            crate::ui_tutorial::highlight(ui, button, lang::tr("ui.workshop.still_join_queue"), lang::tr("ui.workshop.first_craftsmen_will_wait_until"), 0.0);
        }
        return;
    }
    let (x, size) = match recipe.job {
        JobId::Cook => (270.0, vec2(124.0, 141.0)),
        JobId::Weaver => (310.0, vec2(124.0, 141.0)),
        _ => (310.0, vec2(90.0, 151.0)),
    };
    skin::region(ui, Rect::from_min_size(rect.min, vec2(x, 80.0)), |ui| {
        ui.spacing_mut().item_spacing = vec2(5.0, 3.0);
        quantities(ui, tex, assets, view, recipe, state, actions);
    });
    let button = Rect::from_min_size(rect.min + vec2(x, -50.0), size);
    let response = ui.interact(button, ui.id().with("craft"), Sense::click());
    if let Some(icon) = tex.load_icon_variant(ui.ctx(), assets, tool, if view.full { 100 } else { 0 }) {
        let destination = if recipe.job == JobId::Geomancer { Rect::from_center_size(button.center(), icon.size_vec2()) }
            else { Rect::from_min_size(button.min, icon.size_vec2()) };
        skin::icon(ui, &icon, destination, Color32::WHITE);
    }
    if view.full {
        let notice = Rect::from_center_size(rect.center_bottom() + vec2(0.0, 34.0), vec2(rect.width(), 36.0));
        skin::caption(ui, notice, Align2::CENTER_CENTER, &label("craft_queue_full"), 22.0, Color32::LIGHT_RED);
        response.on_hover_text(label("craft_queue_full"));
        return;
    }
    if state.maintain && recipe.maintenance_yield() == 0 {
        response.on_hover_text(lang::tr("ui.workshop.recipe_will_increase_inventory_main"));
        skin::caption(ui, button, Align2::CENTER_CENTER, lang::tr("ui.workshop.limit_only"), 18.0, Color32::LIGHT_RED);
        return;
    }
    hover_sound(&response, actions);
    if response.hovered() {
        skin::caption(ui, button, Align2::CENTER_CENTER, &label("craft"), 20.0, Color32::WHITE);
    }
    let tip = if state.source_order.is_some() { lang::tr("ui.workshop.add_another_production_order_keep") } else { lang::tr("ui.workshop.add_production_order") };
    if response.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        let mode = if state.maintain {
            CraftOrderMode::Maintain(state.maintain_quantity)
        } else {
            CraftOrderMode::Make(state.make_quantity)
        };
        actions.enqueue_craft = Some((recipe.job, recipe.id.clone(), mode, ui.input(|i| i.modifiers.shift)));
        actions.sfx.push(SfxKind::UiConfirm);
    }
    if teach {
        crate::ui_tutorial::highlight(ui, button, lang::tr("ui.workshop.click_make_button"), lang::tr("ui.workshop.select_make_item_click_tool"), 0.0);
    }
}

//定量制作的数量为一时，再按减号跳到材料允许的最大批数。
fn quantities(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, view: &RecipeView<'_>, recipe: &ResolvedRecipe,
    state: &mut WorkshopPage, actions: &mut UiActions,
) {
    for (maintain, prefix, quantity) in [
        (false, "craft_number", &mut state.make_quantity),
        (true, "craft_up_to", &mut state.maintain_quantity),
    ] {
        ui.horizontal(|ui| {
            let before = (*quantity, state.maintain);
            let mode = radio(ui, tex, assets, &label(&format!("{prefix}_left")), &mut state.maintain, maintain);
            hover_sound(&mode, actions);
            let arrow = Vec2::new(12.0, 23.0);
            let tip = if maintain { lang::tr("ui.workshop.reduction") } else { lang::tr("ui.workshop.reduction_quantity_fill_maximum_quantity") };
            if skin::image_button(ui, tex, assets,
                "stonehearth/ui/root/css/images/numeric/left_arrow.png", arrow, tip).clicked()
            {
                *quantity = if !maintain && *quantity == 1 {
                    view.world.craftable_batches(view.owner, &recipe.ingredients, view.stock).max(1)
                } else {
                    quantity.saturating_sub(1).max(1)
                };
                state.maintain = maintain;
            }
            if ui.add_sized(vec2(45.0, 28.0), egui::DragValue::new(&mut *quantity).range(1..=99)).changed() {
                state.maintain = maintain;
            }
            if skin::image_button(ui, tex, assets,
                "stonehearth/ui/root/css/images/numeric/right_arrow.png", arrow, lang::tr("ui.workshop.increase")).clicked()
            {
                *quantity = (*quantity + 1).min(99);
                state.maintain = maintain;
            }
            ui.label(label(&format!("{prefix}_right")));
            if before != (*quantity, state.maintain) {
                state.source_order = None;
                actions.sfx.push(SfxKind::WorkshopAdjust);
            }
        });
    }
}
