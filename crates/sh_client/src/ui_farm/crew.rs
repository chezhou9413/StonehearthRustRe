use sh_assets::i18n as lang;
use egui::{Align2, Color32, CursorIcon, Id, Rect, Sense, pos2, vec2};
use sh_sim::{CitizenTask, GameWorld};

use crate::ui::{SelectedTarget, UiActions};
use crate::ui_hud::skin;

const LABEL: Color32 = Color32::from_rgb(196, 188, 170);
const GOLD: Color32 = Color32::from_rgb(245, 214, 128);

//作物图标左侧显示全城人手，右侧只显示这块田的进度。
pub(super) fn draw(
    ui: &mut egui::Ui, body: Rect, slot: Rect, world: &GameWorld, zone: &sh_sim::FarmZone,
    stats: &sh_sim::FarmZoneStats, actions: &mut UiActions,
) {
    let left = Rect::from_min_max(pos2(body.left(), slot.top()), pos2(slot.left() - 6.0, slot.bottom()));
    let right = Rect::from_min_max(pos2(slot.right() + 6.0, slot.top()), pos2(body.right(), slot.bottom()));
    if left.width().min(right.width()) < 36.0 { return; }
    let green = Color32::from_rgb(164, 224, 132);
    draw_pair(ui, left, [(lang::tr("ui.farm.ready_till"), stats.tillers), (lang::tr("ui.farm.collectable"), stats.harvesters)], green);
    ui.interact(left, ui.id().with("farm_eligible"), Sense::hover()).on_hover_ui(|ui| {
        ui.strong(lang::tr("ui.farm.town_farmer"));
        ui.label(lang::tr("ui.farm.farmers_who_pollute_sow_harvest"));
        ui.label(lang::tr("ui.farm.do_count_when_stop_working"));
    });
    let has_active = stats.reserved_cells > 0;
    let sense = if has_active { Sense::click() } else { Sense::hover() };
    let response = ui.interact(right, ui.id().with("farm_crew"), sense);
    let color = if has_active && response.hovered() { Color32::WHITE } else { GOLD };
    draw_pair(ui, right, [(lang::tr("ui.farm.workers_assigned"), stats.reserved_cells), (lang::tr("ui.farm.assigned"), stats.waiting_cells)], color);
    if !response.hovered() && !response.clicked() { return; }

    let mut workers: Vec<_> = world.citizens.iter().filter(|c| {
        let CitizenTask::FarmWork { plot_idx, .. } = c.task else { return false };
        c.owner == zone.owner && world.farm_plots.get(plot_idx)
            .is_some_and(|plot| plot.zone_id == zone.id && plot.reserved_by == Some(c.id))
    }).collect();
    if workers.is_empty() {
        response.on_hover_text(lang::tr("ui.farm.number_places_honda_taken_over"));
        return;
    }
    workers.sort_by_key(|c| c.id);
    let response = response.on_hover_cursor(CursorIcon::PointingHand).on_hover_ui(|ui| {
        ui.strong(lang::tr("ui.farm.i_m_taking_care_field"));
        for worker in workers.iter().take(8) {
            ui.label(format!("{} · {}", worker.name, worker.status_text(&world.resources)));
        }
        if workers.len() > 8 { ui.label(lang::trf("ui.farm.s_more_big_helper", &[format_args!("{}", workers.len() - 8)])); }
        ui.weak(lang::tr("ui.farm.click_rotational_location_hold_down"));
    });
    if response.clicked() {
        let key = Id::new(("farm_crew_last", world.world_seed, zone.id));
        let worker = ui.data_mut(|data| {
            let last = data.get_temp::<u32>(key);
            let next = match last.and_then(|id| workers.iter().position(|c| c.id == id)) {
                Some(idx) => workers[(idx + 1) % workers.len()],
                None => workers[0],
            };
            data.insert_temp(key, next.id);
            next
        });
        actions.focus_pos = Some(worker.pos);
        actions.small_click = true;
        actions.clicked_ui = true;
        if ui.input(|input| input.modifiers.shift) {
            actions.select_target = Some(SelectedTarget::Citizen(worker.id));
        }
    }
}

//数字和标题各占一行，保留中间作物图标的完整点击范围。
fn draw_pair(ui: &egui::Ui, rect: Rect, rows: [(&str, usize); 2], color: Color32) {
    let h = rect.height() * 0.5;
    for (i, (title, value)) in rows.into_iter().enumerate() {
        let label = Rect::from_min_size(rect.min + vec2(0.0, i as f32 * h + 4.0), vec2(rect.width(), 20.0));
        let number = Rect::from_min_size(label.left_bottom(), vec2(rect.width(), h - 26.0));
        let tint = if value > 0 { color } else { Color32::from_rgb(160, 153, 141) };
        skin::fitted_caption(ui, label, Align2::CENTER_CENTER, title, 13.0, 10.0, LABEL);
        skin::fitted_caption(ui, number, Align2::CENTER_CENTER, &value.to_string(), 20.0, 13.0, tint);
    }
}
