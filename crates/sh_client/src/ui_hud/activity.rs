use sh_assets::i18n as lang;
use egui::{Align2, Color32, CursorIcon, Rect, Sense, Ui, Vec2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{Citizen, CitizenTask, GameWorld};

use super::{animals, care, field, meal, skin};
use crate::ui::{SelectedTarget, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{VanillaBarStyle, paint_vanilla_progress_bar};

//只对能查看动作或定位对象的任务接管选中栏。
pub(super) fn visible(world: &GameWorld, c: &Citizen) -> bool {
    animals::visible(c) || c.is_incapacitated() || c.task.resting_from_injury()
        || (matches!(c.task, CitizenTask::Idle) && world.can_self_treat(c))
        || matches!(c.task, CitizenTask::SeekFood { .. } | CitizenTask::Eat { .. }
            | CitizenTask::Rescue { .. } | CitizenTask::HealPatient { .. } | CitizenTask::ClericCare { .. }
            | CitizenTask::SeekBed { .. } | CitizenTask::CraftDelivery(_))
        || c.hp < c.max_hp && world.citizens.iter().any(|m| m.pending_cleric_patient(&world.resources) == Some(c.id))
        || matches!(c.task, CitizenTask::Sleep { in_bed: true, .. }) && world.town(c.owner).medic_requests.contains(&c.id)
}

//用餐、护理、农活和成品交付共用活动区，不挤占命令按钮。
pub(super) fn draw(
    ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, c: &Citizen,
    rect: Rect, text: &str, state: &mut UiState, actions: &mut UiActions,
) {
    if !rect.is_positive() { return; }
    let meal = matches!(c.task, CitizenTask::SeekFood { .. } | CitizenTask::Eat { .. });
    let farming = field::visible(c);
    let delivering = matches!(c.task, CitizenTask::CraftDelivery(_));
    let animal = animals::visible(c);
    let helper = if meal || farming || animal || delivering { None } else { care::helper(world, c) };
    let kind = match c.task {
        CitizenTask::SeekFood { resource, .. } => c.carrying.or(resource),
        CitizenTask::Eat { food, .. } => food,
        CitizenTask::CraftDelivery(_) => c.displayed_item(&world.resources, c.anim_time),
        _ if farming => field::product(world, c),
        _ if animal => animals::feed(c),
        _ => helper.and_then(Citizen::treatment_item),
    };
    let mut label = rect;
    if let Some(kind) = kind && rect.width() >= 100.0 {
        let size = rect.height().min(28.0);
        let r = Rect::from_center_size(rect.left_center() + vec2(size / 2.0, 0.0), Vec2::splat(size));
        let image = tex.resource_icon(ui.ctx(), assets, kind);
        skin::icon(ui, &image, r, Color32::WHITE);
        label.min.x = r.right() + 4.0;
    }
    let progress = if meal { world.meal_progress(c) }
        else if farming { field::progress(world, c) }
        else if animal { c.animal_progress(world) }
        else { helper.and_then(|m| m.care_progress(world)) };
    if let Some(p) = progress && label.height() >= 26.0 {
        let bar = Rect::from_min_max(label.left_bottom() - vec2(0.0, 7.0), label.max);
        paint_vanilla_progress_bar(ui.painter(), ui.ctx(), tex, assets, bar, p, VanillaBarStyle::Health, None);
        label.max.y = bar.top() - 1.0;
    }
    let response = ui.interact(rect, ui.id().with(("citizen_activity", c.id)), Sense::click());
    let shift = ui.input(|i| i.modifiers.shift);
    let target = if !response.hovered() && !response.clicked() { None }
        else if meal { meal::destination(world, c) }
        else if farming || delivering { field::destination(world, c) }
        else if animal { animals::destination(world, c, shift) }
        else { care::destination(world, c, helper, shift) };
    let color = if target.is_some() && response.hovered() { Color32::WHITE } else { Color32::from_rgb(149, 204, 92) };
    skin::fitted_caption(ui, label, Align2::LEFT_CENTER, text, 15.0, 11.0, color);
    let response = response.on_hover_ui(|ui| {
        if meal {
            meal::describe(ui, world, c, text, progress);
        } else if delivering {
            ui.strong(text);
            if let Some(id) = kind {
                ui.label(lang::trf("ui.hud.delivery_under_way", &[format_args!("{}", world.resources.get(id).display_name)]));
            }
            ui.label(lang::trf("ui.hud.products_delivered", &[format_args!("{}", c.craft_pack.len())]));
        } else if farming {
            field::describe(ui, world, c, text, progress);
        } else if animal {
            animals::describe(ui, world, c, text, progress, shift);
        } else {
            ui.strong(text);
            let patient = care::patient(world, c).unwrap_or(c);
            if !matches!(c.task, CitizenTask::SeekBed { for_injury: false, .. }) {
                ui.label(care::describe(world, patient).details);
            }
            if helper.is_none() { care::show_issue(ui, world, patient); }
            if patient.id != c.id && !shift { ui.label(lang::tr("ui.hud.hold_down_shift_click_locate")); }
        }
        if let Some((_, _, tip)) = &target { ui.label(*tip); }
    });
    if let Some((pos, selected, _)) = target && response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        actions.focus_pos = Some(pos);
        if let Some(selected) = selected {
            if matches!(selected, SelectedTarget::StockpileZone(_))
                || matches!(selected, SelectedTarget::Furniture(id)
                    if world.furniture.iter().any(|f| f.id == id && !f.is_bed && f.storage.is_some())) {
                state.stockpile_contents = true;
            }
            actions.select_target = Some(selected);
        }
        actions.small_click = true;
        actions.clicked_ui = true;
    }
}
