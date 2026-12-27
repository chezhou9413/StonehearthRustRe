use crate::ui::UiActions;
use sh_assets::i18n as lang;
use sh_sim::{AnimState, Citizen, GameWorld, PlayerCommand};

//点击救援图标先呼救，未接起伤员前可以指定同伴或换人。
pub(super) fn panel(ctx: &egui::Context, world: &GameWorld, patient: &Citizen, actions: &mut UiActions) -> bool {
    let mut open = true;
    let mut command = None;
    let title = lang::trf("ui.hud.rescue_patient", &[format_args!("{}", patient.name)]);
    egui::Window::new(title).id(egui::Id::new("rescue_patient")).open(&mut open)
        .default_width(330.0).resizable(false).collapsible(false).show(ctx, |ui| {
            ui.label(super::care::describe(world, patient).details);
            let carrying = patient.anim_state == AnimState::Carried;
            if !carrying {
                ui.separator();
                ui.strong(lang::tr("ui.hud.assign_rescuer"));
                let mut people = world.citizens.iter().enumerate()
                    .filter(|(i, c)| Some(c.id) != patient.rescue_reserved_by && world.can_assign_rescuer(patient.owner, *i))
                    .map(|(_, c)| (c.pos.distance(patient.pos), c)).collect::<Vec<_>>();
                people.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
                if people.is_empty() { ui.label(lang::tr("ui.hud.no_rescuer_available")); }
                egui::ScrollArea::vertical().max_height(225.0).show_rows(ui, 28.0, people.len(), |ui, range| {
                    for &(distance, c) in &people[range] {
                        let label = lang::trf("ui.hud.rescuer_distance", &[format_args!("{}", c.name),
                            format_args!("{distance:.0}"), format_args!("{}", c.status_text(&world.resources))]);
                        if ui.add_sized([ui.available_width(), 28.0], egui::Button::new(label).truncate()).clicked() {
                            command = Some(PlayerCommand::SetRescue {
                                citizen_id: patient.id, requested: true, rescuer_id: Some(c.id),
                            });
                        }
                    }
                });
            }
            if patient.rescue_requested {
                ui.separator();
                let cancel = if carrying { "ui.hud.cancel_escort_team_will_drop" }
                    else if patient.recuperating_on_ground { "ui.hud.cancel_transfer_continue_rest_ground" }
                    else { "ui.hud.cancel_rescue_wounded_will_continue" };
                if ui.button(lang::tr(cancel)).clicked() {
                    command = Some(PlayerCommand::SetRescue {
                        citizen_id: patient.id, requested: false, rescuer_id: None,
                    });
                }
            }
        });
    if let Some(cmd) = command {
        actions.player_commands.push(cmd);
        actions.small_click = true;
        actions.clicked_ui = true;
        return false;
    }
    open
}
