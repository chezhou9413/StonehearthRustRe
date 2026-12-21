use sh_assets::i18n as lang;
use super::*;
use sh_sim::{Citizen, CitizenTask, ConstructionSite};
use crate::ui::{ManagementPanel, StartSubMenu};
use crate::ui_menu::Command;

//仅统计未挖的地基格，有挡路物资时一并显示待搬件数。
pub(crate) fn ground_summary(world: &GameWorld, site: &ConstructionSite) -> String {
    let left = site.excavation.iter().filter(|c| !c.done).count();
    let items = world.clearance_count(site);
    if items > 0 {
        lang::trf("ui.build_designer.moved_items_cleared_location_wait", &[format_args!("{items}"), format_args!("{}", site.clear_nodes.len()), format_args!("{left}")])
    } else {
        lang::trf("ui.build_designer.cleared_location_wait_dig_blocks", &[format_args!("{}", site.clear_nodes.len()), format_args!("{left}")])
    }
}

//暂停后显示待恢复的工序，清障计数随仍在工作的采集者变化。
pub(crate) fn paused_summary(world: &GameWorld, site: &ConstructionSite) -> String {
    if let Some(reason) = &site.missing_reason { return lang::trf("ui.build_designer.paused", &[format_args!("{reason}")]); }
    match site.work_phase() {
        ConstructionPhase::Clearing => lang::trf("ui.build_designer.paused", &[format_args!("{}", ground_summary(world, site))]),
        ConstructionPhase::Building => lang::trf("ui.build_designer.construction_suspended_blocks", &[format_args!("{}", site.placed_voxel_count()), format_args!("{}", site.voxels.len())]),
        ConstructionPhase::PlacingFixtures => lang::trf("ui.build_designer.installation_paused_items", &[format_args!("{}", site.placed_fixture_count()), format_args!("{}", site.fixtures.len())]),
        ConstructionPhase::TeardownScaffolding => {
            let (scaffolds, ladders) = site.active_support_counts();
            lang::trf("ui.build_designer.ending_paused_arsenal_blocks_ladder", &[format_args!("{scaffolds}"), format_args!("{ladders}")])
        }
        _ => site.phase.label().to_owned(),
    }
}

//说明恢复时哪些工作会重新核对，避免重复订货。
pub(super) fn resume_tip(site: &ConstructionSite) -> &'static str {
    match site.work_phase() {
        ConstructionPhase::Clearing => lang::tr("ui.build_designer.factory_orders_kept"),
        ConstructionPhase::Building => lang::tr("ui.build_designer.continue_construction_remaining_structures_retai"),
        ConstructionPhase::PlacingFixtures => lang::tr("ui.build_designer.spare_parts_continue_installed_finished"),
        ConstructionPhase::TeardownScaffolding => lang::tr("ui.build_designer.continue_arrange_evacuation_population_removal"),
        _ => lang::tr("ui.build_designer.work_continues"),
    }
}

//只打开对应管理页，不替玩家解除警戒、出售物资或改动分工。
#[derive(Clone, Copy)]
pub(crate) struct WorkHelp {
    pub title: &'static str,
    pub tip: &'static str,
    command: Command,
}

impl WorkHelp {
    //清障和开挖依赖不同的分工，按钮都指向居民名册。
    fn roster(title: &'static str, tip: &'static str) -> Self {
        Self { title, tip, command: Command::Panel(ManagementPanel::Citizens) }
    }

    //沿用底栏的窗口切换与音效，查看库存时清除上一次的过滤条件。
    pub fn draw(self, ui: &mut egui::Ui, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) {
        let label = match self.command {
            Command::Panel(ManagementPanel::Town) => lang::tr("ui.build_designer.urban_inventory"),
            Command::Menu(StartSubMenu::Fight) => lang::tr("ui.build_designer.defence_menu"),
            _ => lang::tr("ui.build_designer.hearthlings"),
        };
        if paper_btn(ui, label, false, Vec2::new(76.0, 21.0)).on_hover_text(self.tip).clicked() {
            crate::ui_menu::activate(self.command, state, tool, actions);
            if self.command == Command::Panel(ManagementPanel::Town) {
                state.town_tab = 1;
                state.town_inv_filter = 0;
                state.town_inv_search.clear();
            }
            actions.clicked_ui = true;
        }
    }
}

//清障、送装和砌筑按各自任务组检查分工。
pub(super) fn work_help(world: &GameWorld, site: &ConstructionSite) -> Option<WorkHelp> {
    let alert = WorkHelp { title: lang::tr("ui.build_designer.town_alert"), tip: lang::tr("ui.build_designer.we_de_escalate_town_defense"),
        command: Command::Menu(StartSubMenu::Fight) };
    if site.phase == ConstructionPhase::Clearing && !site.clear_nodes.is_empty()
        && let Some(block) = world.clearing_block(site)
    {
        return match block {
            sh_sim::HarvestBlock::InventoryFull => Some(WorkHelp {
                title: lang::tr("ui.build_designer.we_re_full_we_re"), tip: lang::tr("ui.build_designer.check_stock_capacity_make_room"),
                command: Command::Panel(ManagementPanel::Town),
            }),
            sh_sim::HarvestBlock::Alert => Some(alert),
            sh_sim::HarvestBlock::WorkDisabled => Some(WorkHelp::roster(lang::tr("ui.build_designer.whole_town_collection_suspended"),
                lang::tr("ui.build_designer.please_return_roster_clear_farmers"))),
            sh_sim::HarvestBlock::NoWorkers => Some(WorkHelp::roster(lang::tr("ui.build_designer.workers_available_clear_site"),
                lang::tr("ui.build_designer.please_check_work_porters_farmers"))),
            _ => None,
        };
    }
    let clearing_build = site.phase == ConstructionPhase::Clearing
        && (world.clearance_count(site) > 0
            || (site.clear_nodes.is_empty() && site.excavation.iter().any(|cut| !cut.done)));
    if !clearing_build && !matches!(site.phase, ConstructionPhase::Building | ConstructionPhase::PlacingFixtures) {
        return None;
    }
    let placing = site.phase == ConstructionPhase::PlacingFixtures;
    if world.site_worker_starts(site.owner, placing).next().is_some() { return None; }
    if world.town(site.owner).town_alert {
        return Some(alert);
    }
    if placing {
        return Some(WorkHelp::roster(lang::tr("ui.build_designer.installation_workers_available_time"), lang::tr("ui.build_designer.please_open_list_hearthlings_check")));
    }
    if !world.town(site.owner).work_enabled.build {
        return Some(WorkHelp::roster(lang::tr("ui.build_designer.construction_whole_town_suspended"), lang::tr("ui.build_designer.right_click_construction_column_heading")));
    }
    let mut local = world.citizens.iter().filter(|c| c.owner == site.owner && c.work_options(world).build);
    if local.any(|c| c.work_player() == site.owner && !c.is_incapacitated() && !c.work_orders.build) {
        return Some(WorkHelp::roster(lang::tr("ui.build_designer.construction_work_assigned"), lang::tr("ui.build_designer.quoted_construction_workers_resident_roster")));
    }
    Some(WorkHelp::roster(lang::tr("ui.build_designer.construction_workers_available"), lang::tr("ui.build_designer.check_health_workers_foreign_aid")))
}

//工人由模拟中的当前任务确定，只在选中工地时收集，不额外保存居民下标。
pub(super) struct Team<'a> {
    site: u32,
    members: Vec<&'a Citizen>,
    next: usize,
}

impl<'a> Team<'a> {
    //按上次定位的居民编号轮换，换班或工人离开后从当前名单重新选取。
    pub(super) fn assigned(world: &'a GameWorld, site: &ConstructionSite, last: Option<(u32, u32)>) -> Option<Self> {
        if !matches!(site.phase, ConstructionPhase::Clearing | ConstructionPhase::Building
            | ConstructionPhase::PlacingFixtures | ConstructionPhase::TeardownScaffolding) { return None; }
        let members: Vec<_> = world.citizens.iter().filter(|c| {
            c.construction_site() == Some(site.id) || (site.phase == ConstructionPhase::Clearing
                && c.work_player() == site.owner && matches!(c.task, CitizenTask::Harvest { node_id, .. }
                    if site.clear_nodes.contains(&node_id) && world.harvest_node(node_id).is_some_and(|n| n.reserved_by == Some(c.id))))
        }).collect();
        if members.is_empty() { return None; }
        let next = last.filter(|(id, _)| *id == site.id)
            .and_then(|(_, id)| members.iter().position(|c| c.id == id))
            .map_or(0, |i| (i + 1) % members.len());
        Some(Self { site: site.id, members, next })
    }

    //定位只移动镜头，保持建筑选中，便于连续查看取料和现场施工的工人。
    pub(super) fn draw(&self, ui: &mut egui::Ui, world: &GameWorld, state: &mut UiState, actions: &mut UiActions) {
        let worker = self.members[self.next];
        let label = lang::trf("ui.build_designer.worker", &[format_args!("{}", self.members.len())]);
        let button = paper_btn(ui, &label, false, Vec2::new(76.0, 21.0)).on_hover_ui(|ui| {
            ui.strong(lang::trf("ui.build_designer.click_locate", &[format_args!("{}", worker.name),
                format_args!("{}", self.next + 1),
                format_args!("{}", self.members.len())]));
            ui.label(worker.status_text(&world.resources));
            if self.members.len() > 1 { ui.weak(lang::tr("ui.build_designer.click_again_see_next_worker")); }
        });
        if button.clicked() {
            state.custom_build.last_worker = Some((self.site, worker.id));
            actions.focus_pos = Some(worker.pos);
            actions.sfx.push(crate::audio::SfxKind::BuildSelect);
            actions.clicked_ui = true;
        }
    }
}
