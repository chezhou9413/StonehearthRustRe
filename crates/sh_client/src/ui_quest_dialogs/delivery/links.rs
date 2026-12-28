use sh_assets::i18n as lang;
use super::{Context, GameWorld, Need, RequirementProgress, SfxKind, UiActions, UiState};
use crate::ui::{ManagementPanel, SelectedTarget, ToolMode};
use crate::ui_menu::{Command, activate};
use crate::ui_workshop::WorkshopTarget;
use sh_sim::{CitizenRace, ResourceId};

//达标的试炼物品可以核对库存，纪念碑仍允许定位。
pub(super) fn hint(kind: &Need, met: bool, trial: bool) -> Option<&'static str> {
    Some(match kind {
        Need::Monument { .. } if met => lang::tr("ui.quest_dialogs.click_locate_city_monument"),
        Need::CraftedItem { .. } if trial && met => lang::tr("ui.quest_dialogs.click_view_town_inventory"),
        _ if met => return None,
        Need::Wood(_) | Need::Stone(_) | Need::Clay(_) | Need::Fiber(_) | Need::Food(_) | Need::Vegetables(_) =>
            lang::tr("ui.quest_dialogs.click_find_available_raw_materials"),
        Need::Monument { .. } => lang::tr("ui.quest_dialogs.click_see_location_inventory_production"),
        Need::CraftedItem { .. } => lang::tr("ui.quest_dialogs.click_see_inventory_existing_worksheets"),
        Need::HappyCitizens { .. } | Need::TownMorale(_) => lang::tr("ui.quest_dialogs.click_see_least_happy_inhabitants"),
        Need::JobLevel(_, _) | Need::CombatJobLevel { .. } | Need::Citizens(_) => lang::tr("ui.quest_dialogs.click_see_hearthlings_occupations_city"),
        Need::FineItems(_) | Need::PreparedFood(_) | Need::StockGroup { .. } | Need::OneOf(_) | Need::Gold(_) => lang::tr("ui.quest_dialogs.click_view_town_inventory"),
        Need::CompletedBuildings(_) => lang::tr("ui.quest_dialogs.click_open_architecture_designer"),
        Need::PlacedFurniture { .. } => lang::tr("ui.quest_dialogs.click_open_furniture_inventory"),
        Need::NetWorth(_) | Need::TradeEarned(_) | Need::TradeSpent(_) => lang::tr("ui.quest_dialogs.click_see_town_overview"),
    })
}

//优先查看本城已有工单，避免把进行中的制作当作新需求。
fn production(world: &GameWorld, owner: u8, id: ResourceId, missing: u32) -> Option<WorkshopTarget> {
    if let Some(target) = WorkshopTarget::existing(world, owner, |r| r.primary_item() == id) {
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
            let id = world.resources.find(key).ok_or(lang::tr("ui.quest_dialogs.corresponding_definition_item_current_package"))?;
            let def = world.resources.get(id);
            if monument && world.installation_stock(owner, &def.uri) > 0 {
                panel(state, tool, actions, ManagementPanel::Furniture);
                crate::ui_build::show_stock(ctx);
                state.furniture_search.clone_from(&def.display_name);
            } else if trial && !monument && p.met {
                //跳转与提交共用试炼进度，避免为已备齐的物品重复开单。
                panel(state, tool, actions, ManagementPanel::Town);
                state.town_tab = 1;
                state.town_inv_filter = 0;
                state.town_inv_search.clone_from(&def.display_name);
            } else {
                let target = production(world, owner, id, p.target.saturating_sub(p.current))
                    .ok_or(lang::tr("ui.quest_dialogs.corresponding_work_orders_unlocked_formulas"))?;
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
