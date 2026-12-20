use sh_assets::i18n as lang;
use egui::{Color32, Ui};
use sh_sim::{ConstructionPhase, ConstructionSite, GameWorld};

use crate::ui::{SelectedTarget, ToolMode, UiActions, UiState};
use crate::ui_build_designer::SiteBill;

//恢复已有工序，保留在途物资和工单。
pub(super) fn resume(ui: &mut Ui, site: &ConstructionSite, actions: &mut UiActions) {
    ui.colored_label(Color32::GOLD, lang::tr("ui.tutorial.construction_paused"));
    if ui.small_button(lang::tr("ui.tutorial.resume_construction")).on_hover_text(&site.name).clicked() {
        actions.toggle_construction(site.id);
        actions.sfx.push(crate::audio::SfxKind::BuildButton);
    }
}

//开工前保留正在改图的草稿，避免玩家从引导卡误开工旧蓝图。
fn start(ui: &mut Ui, site: &ConstructionSite, state: &UiState, actions: &mut UiActions) {
    if state.revising_site(site.id) {
        if ui.small_button(lang::tr("ui.tutorial.edit_plan")).clicked() {
            actions.site_edit = Some(crate::ui_build::SiteEditAction::Open(site.id));
            actions.clicked_ui = true;
        }
    } else if ui.small_button(lang::tr("ui.tutorial.start_building")).on_hover_text(lang::trf("ui.tutorial.start_current_auto_order_settings", &[format_args!("{}", site.name)])).clicked() {
        actions.start_blueprint = Some(site.id);
        actions.clicked_ui = true;
    }
}

//先解决施工现场的问题。缺口已由在途物资或工单覆盖时，只提示等待交付。
pub(super) fn draw(ui: &mut Ui, world: &GameWorld, site: &ConstructionSite,
                   state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) {
    use ConstructionPhase::*;
    match site.phase {
        Designing => return start(ui, site, state, actions),
        Paused => return resume(ui, site, actions),
        Completed => { ui.label(lang::tr("ui.tutorial.house_complete")); return; }
        _ => {}
    }
    if !site.unreachable_cells.is_empty() {
        ui.colored_label(Color32::GOLD, lang::trf("ui.tutorial.blocked_areas", &[format_args!("{}", site.unreachable_cells.len())]));
        if ui.small_button(lang::tr("ui.tutorial.show_blocked_areas")).on_hover_text(state.custom_build.issue_tip(world, site)).clicked() {
            actions.select_target = Some(SelectedTarget::Building(site.id));
            state.custom_build.focus_issue(site, actions);
        }
        return;
    }
    if site.can_restock() {
        let bill = SiteBill::selected(ui.ctx(), world, site);
        if let Some(help) = bill.staffing {
            ui.colored_label(Color32::GOLD, help.title);
            help.draw(ui, state, tool, actions);
            return;
        }
        if let Some((label, item, details)) = bill.supply_summary() {
            ui.label(format!("{label} · {item}")).on_hover_text(details);
            if ui.small_button(lang::tr("ui.tutorial.view_cost")).clicked() { bill.open(ui.ctx(), state, tool, actions); }
            if let Some(mat) = bill.gather { super::gather(ui, world, state, tool, actions, super::Supply::Site(site, mat)); }
            return;
        }
    }
    if let Some(reason) = site.missing_reason.as_deref().filter(|s| !s.is_empty()) {
        ui.colored_label(Color32::GOLD, reason);
    } else {
        let text = match site.phase {
            Building => lang::trf("ui.tutorial.built_blocks", &[format_args!("{}", site.placed_voxel_count()), format_args!("{}", site.voxels.len())]),
            PlacingFixtures => lang::trf("ui.tutorial.installed", &[format_args!("{}", site.placed_fixture_count()), format_args!("{}", site.fixtures.len())]),
            _ => site.phase.label().to_owned(),
        };
        ui.label(text);
    }
}
