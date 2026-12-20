use super::{Context, GameWorld, Need, RequirementProgress, SfxKind, UiActions, UiState};
use crate::ui::{ManagementPanel, SelectedTarget, ToolMode};
use crate::ui_menu::{Command, activate};
use crate::ui_workshop::WorkshopTarget;
use sh_sim::{CitizenRace, ResourceId};

//已达标的纪念碑仍允许定位，其他达标项只显示说明。
pub(super) fn hint(kind: &Need, met: bool) -> Option<&'static str> {
    Some(match kind {
        Need::Monument { .. } if met => "点击定位本城纪念碑",
        _ if met => return None,
        Need::Wood(_) | Need::Stone(_) | Need::Clay(_) | Need::Fiber(_) | Need::Food(_) | Need::Vegetables(_) =>
            "点击查找可采集的原料",
        Need::Monument { .. } => "点击查看纪念碑的位置、库存或制作方式",
        Need::CraftedItem { .. } => "点击查看库存、已有工单或制作配方",
        Need::HappyCitizens { .. } | Need::TownMorale(_) => "点击查看幸福值最低的居民",
        Need::JobLevel(_, _) | Need::CombatJobLevel { .. } | Need::Citizens(_) => "点击查看本城居民与职业",
        Need::FineItems(_) | Need::PreparedFood(_) | Need::StockGroup { .. } | Need::OneOf(_) | Need::Gold(_) => "点击查看城镇库存",
        Need::CompletedBuildings(_) => "点击打开建筑设计器",
        Need::PlacedFurniture { .. } => "点击打开家具库存",
        Need::NetWorth(_) | Need::TradeEarned(_) | Need::TradeSpent(_) => "点击查看城镇概览",
    })
}

//优先查看本城已有工单，避免把进行中的制作当作新需求。
fn production(world: &GameWorld, owner: u8, id: ResourceId, missing: u32) -> Option<WorkshopTarget> {
    if let Some(target) = WorkshopTarget::existing(world, owner, |r| r.building_product(&world.resources) == Some(id)) {
        return Some(target);
    }
    world.blueprint_recipe(owner, id, None).map(|recipe| WorkshopTarget::product(recipe, id, missing))
}

//先确认跳转目标再切换工具。没有可用原料或配方时保留任务窗口和地图操作。
pub(super) fn follow(ctx: &Context, world: &GameWorld, owner: u8, kind: &Need, p: &RequirementProgress,
    trial: bool, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) -> Result<(), &'static str> {
    let panel = |state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions, which| {
        state.activate_tool(tool, ToolMode::Select);
        activate(Command::Panel(which), state, tool, actions);
    };
    match kind {
        Need::Wood(_) | Need::Stone(_) | Need::Clay(_) | Need::Fiber(_) | Need::Food(_) | Need::Vegetables(_) => {
            let node = world.quest_harvest(owner, kind).map_err(crate::ui_hud::harvest_issue)?;
            state.focus_harvest(node, tool, actions);
        }
        Need::CraftedItem { key, .. } | Need::Monument { uri: key, .. } => {
            let monument = matches!(kind, Need::Monument { .. });
            if monument && let Some(f) = world.trial_monument(owner, key).or_else(|| {
                world.furniture.iter().find(|f| f.owner == owner && f.uri == *key && !f.built)
            }) {
                state.activate_tool(tool, ToolMode::Select);
                actions.focus_pos = Some(f.pos);
                actions.select_target = Some(SelectedTarget::Furniture(f.id));
                actions.extra_sfx.push(SfxKind::UiFocus);
                return Ok(());
            }
            let id = world.resources.find(key).ok_or("当前内容包中没有对应的物品定义")?;
            let def = world.resources.get(id);
            if monument && world.installation_stock(owner, &def.uri) > 0 {
                panel(state, tool, actions, ManagementPanel::Furniture);
                crate::ui_build::show_stock(ctx);
                state.furniture_search.clone_from(&def.display_name);
            } else if trial && !monument && world.physical_stock(owner)[id.0 as usize] >= p.target {
                //货物已经做够，查看存放处，公共仓储才计入试炼。
                panel(state, tool, actions, ManagementPanel::Town);
                state.town_tab = 1;
                state.town_inv_filter = 0;
                state.town_inv_search.clone_from(&def.display_name);
            } else {
                let target = production(world, owner, id, p.target.saturating_sub(p.current))
                    .ok_or("本城没有对应的工单或已解锁配方，可查看商店和交易机会")?;
                state.activate_tool(tool, ToolMode::Select);
                state.inspect_cost(target);
                actions.sfx.push(SfxKind::WorkshopHighlight);
            }
        }
        Need::HappyCitizens { .. } | Need::TownMorale(_) | Need::JobLevel(_, _) | Need::CombatJobLevel { .. }
        | Need::Citizens(_) => {
            let residents = world.citizens.iter().filter(|c| c.owner == owner);
            let focus = match kind {
                Need::JobLevel(job, _) => residents.filter(|c| c.job == *job).max_by_key(|c| c.job_level),
                Need::CombatJobLevel { min_level, .. } => residents.filter(|c| c.job.is_combat() && c.job_level < *min_level)
                    .max_by_key(|c| c.job_level),
                Need::HappyCitizens { .. } | Need::TownMorale(_) => residents.filter(|c| c.race != CitizenRace::Construct)
                    .min_by(|a, b| a.happiness.total_cmp(&b.happiness)),
                _ => None,
            };
            panel(state, tool, actions, ManagementPanel::Citizens);
            if let Some(c) = focus { actions.focus_citizen(world, c.id); }
        }
        Need::PreparedFood(_) | Need::StockGroup { .. } | Need::OneOf(_) | Need::FineItems(_) | Need::Gold(_) => {
            panel(state, tool, actions, ManagementPanel::Town);
            state.town_tab = 1;
            state.town_inv_filter = if matches!(kind, Need::PreparedFood(_)) { 3 } else { 0 };
            state.town_inv_search.clear();
        }
        Need::NetWorth(_) | Need::TradeSpent(_) | Need::TradeEarned(_) => {
            panel(state, tool, actions, ManagementPanel::Town);
            state.town_tab = 0;
        }
        Need::CompletedBuildings(_) => panel(state, tool, actions, ManagementPanel::Build),
        Need::PlacedFurniture { .. } => {
            panel(state, tool, actions, ManagementPanel::Furniture);
            crate::ui_build::show_stock(ctx);
        }
    }
    Ok(())
}
