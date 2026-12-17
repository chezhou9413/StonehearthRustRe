use super::*;
use sh_sim::{Citizen, CitizenTask, ConstructionSite};
use crate::ui::{ManagementPanel, StartSubMenu};
use crate::ui_menu::Command;

//仅统计未挖的地基格，有挡路物资时一并显示待搬件数。
pub(crate) fn ground_summary(world: &GameWorld, site: &ConstructionSite) -> String {
    let left = site.excavation.iter().filter(|c| !c.done).count();
    let items = world.clearance_count(site);
    if items > 0 {
        format!("待搬 {items} 件 · 待清障 {} 处 · 待开挖 {left} 格", site.clear_nodes.len())
    } else {
        format!("待清障 {} 处 · 待开挖 {left} 格", site.clear_nodes.len())
    }
}

//暂停后显示待恢复的工序，清障计数随仍在工作的采集者变化。
pub(crate) fn paused_summary(world: &GameWorld, site: &ConstructionSite) -> String {
    if let Some(reason) = &site.missing_reason { return format!("已暂停 · {reason}"); }
    match site.work_phase() {
        ConstructionPhase::Clearing => format!("已暂停 · {}", ground_summary(world, site)),
        ConstructionPhase::Building => format!("砌筑已暂停 · {}/{} 格", site.placed_voxel_count(), site.voxels.len()),
        ConstructionPhase::PlacingFixtures => format!("安装已暂停 · {}/{} 件", site.placed_fixture_count(), site.fixtures.len()),
        ConstructionPhase::TeardownScaffolding => {
            let (scaffolds, ladders) = site.active_support_counts();
            format!("收尾已暂停 · 支架 {scaffolds} 格 · 梯子 {ladders} 节")
        }
        _ => site.phase.label().to_owned(),
    }
}

//说明恢复时哪些工作会重新核对，避免重复订货。
pub(super) fn resume_tip(site: &ConstructionSite) -> &'static str {
    match site.work_phase() {
        ConstructionPhase::Clearing => "复查植株、散货和地形，重新派发清障任务。已有工坊订单保留。",
        ConstructionPhase::Building => "继续砌筑剩余结构，保留已完成的部分和已有工单。",
        ConstructionPhase::PlacingFixtures => "继续安装配件，已送到工地的成品无需再次领取。",
        ConstructionPhase::TeardownScaffolding => "继续安排居民撤离和拆除临时支架。",
        _ => "继续施工。",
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
            Command::Panel(ManagementPanel::Town) => "城镇库存",
            Command::Menu(StartSubMenu::Fight) => "防卫菜单",
            _ => "居民名册",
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
    let alert = WorkHelp { title: "城镇警戒中", tip: "可在防卫菜单中解除城镇警戒，恢复居民工作。",
        command: Command::Menu(StartSubMenu::Fight) };
    if site.phase == ConstructionPhase::Clearing && !site.clear_nodes.is_empty()
        && let Some(block) = world.clearing_block(site)
    {
        return match block {
            sh_sim::HarvestBlock::InventoryFull => Some(WorkHelp {
                title: "库存已满，等待清障", tip: "查看库存和容量，腾出空间后工人才能继续清障。",
                command: Command::Panel(ManagementPanel::Town),
            }),
            sh_sim::HarvestBlock::Alert => Some(alert),
            sh_sim::HarvestBlock::WorkDisabled => Some(WorkHelp::roster("全镇采集已暂停",
                "请在名册中恢复搬运，或让开启本职工作的农夫清障。")),
            sh_sim::HarvestBlock::NoWorkers => Some(WorkHelp::roster("无人可清障",
                "请检查工人的搬运或农夫的本职分工，以及他们能否离开床椅。")),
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
        return Some(WorkHelp::roster("暂无可用的安装工人", "请检查居民名册中的搬运分工，以及可接手配件的居民能否到场。"));
    }
    if !world.town(site.owner).work_enabled.build {
        return Some(WorkHelp::roster("全镇建造已暂停", "在居民名册中右键点击“建造”列标题，恢复全镇建造。"));
    }
    let mut local = world.citizens.iter().filter(|c| c.owner == site.owner && c.work_options(world).build);
    if local.any(|c| c.work_player() == site.owner && !c.is_incapacitated() && !c.work_orders.build) {
        return Some(WorkHelp::roster("未分配建造工作", "在居民名册中为可施工的工人勾选“建造”。"));
    }
    Some(WorkHelp::roster("暂无可用的建造工人", "请检查工人的健康、外援、远征和出路，或让其他居民转职为工人。"))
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
        let label = format!("工人 {}", self.members.len());
        let button = paper_btn(ui, &label, false, Vec2::new(76.0, 21.0)).on_hover_ui(|ui| {
            ui.strong(format!("点击定位{}（{} / {}）", worker.name, self.next + 1, self.members.len()));
            ui.label(worker.status_text(&world.resources));
            if self.members.len() > 1 { ui.weak("再次点击可查看下一名工人"); }
        });
        if button.clicked() {
            state.custom_build.last_worker = Some((self.site, worker.id));
            actions.focus_pos = Some(worker.pos);
            actions.sfx.push(crate::audio::SfxKind::BuildSelect);
            actions.clicked_ui = true;
        }
    }
}
