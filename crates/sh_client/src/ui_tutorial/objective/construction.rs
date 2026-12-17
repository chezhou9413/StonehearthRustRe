use egui::{Color32, Ui};
use sh_sim::{ConstructionPhase, ConstructionSite, GameWorld};

use crate::ui::{SelectedTarget, ToolMode, UiActions, UiState};
use crate::ui_build_designer::SiteBill;

//恢复已有工序，保留在途物资和工单。
pub(super) fn resume(ui: &mut Ui, site: &ConstructionSite, actions: &mut UiActions) {
    ui.colored_label(Color32::GOLD, "工地已暂停");
    if ui.small_button("恢复施工").on_hover_text(&site.name).clicked() {
        actions.toggle_construction(site.id);
        actions.sfx.push(crate::audio::SfxKind::BuildButton);
    }
}

//开工前保留正在改图的草稿，避免玩家从引导卡误开工旧蓝图。
fn start(ui: &mut Ui, site: &ConstructionSite, state: &UiState, actions: &mut UiActions) {
    if state.revising_site(site.id) {
        if ui.small_button("继续改图").clicked() {
            actions.site_edit = Some(crate::ui_build::SiteEditAction::Open(site.id));
            actions.clicked_ui = true;
        }
    } else if ui.small_button("开始建造").on_hover_text(format!("{} · 按当前自动下单设置开工", site.name)).clicked() {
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
        Completed => { ui.label("房屋已竣工"); return; }
        _ => {}
    }
    if !site.unreachable_cells.is_empty() {
        ui.colored_label(Color32::GOLD, format!("{} 处受阻", site.unreachable_cells.len()));
        if ui.small_button("查看受阻位置").on_hover_text(state.custom_build.issue_tip(world, site)).clicked() {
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
            if ui.small_button("查看造价").clicked() { bill.open(ui.ctx(), state, tool, actions); }
            if let Some(mat) = bill.gather { super::gather(ui, world, state, tool, actions, super::Supply::Site(site, mat)); }
            return;
        }
    }
    if let Some(reason) = site.missing_reason.as_deref().filter(|s| !s.is_empty()) {
        ui.colored_label(Color32::GOLD, reason);
    } else {
        let text = match site.phase {
            Building => format!("砌筑 · {} / {} 格", site.placed_voxel_count(), site.voxels.len()),
            PlacingFixtures => format!("安装 · {} / {} 件", site.placed_fixture_count(), site.fixtures.len()),
            _ => site.phase.label().to_owned(),
        };
        ui.label(text);
    }
}
