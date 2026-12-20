use sh_assets::i18n::{self as lang, ExpectText as _};
use egui::{Color32, Context, Id, Ui};
use sh_sim::work_supplies::{CraftReadiness, PickupTarget};
use sh_sim::{CraftOrder, GameWorld, JobId, ResolvedRecipe};

use crate::ui::{ManagementPanel, SelectedTarget, ToolMode, UiActions, UiState};
use crate::ui_menu::{Command, activate};

//工单诊断缓存键，世界状态、备料、成品或暂停变化时立即重算。
#[derive(Clone, Copy, PartialEq, Eq)]
struct ProgressStamp {
    seed: u32,
    tick: u64,
    rev: u64,
    order_id: u32,
    assigned_to: Option<u32>,
    supplies: usize,
    products: usize,
    queue_paused: bool,
    order_paused: bool,
}

//只在工坊能确认原因时提供操作，缺料保留配方行号，点击时再找最近的资源。
#[derive(Clone, Copy)]
enum Help {
    Pickup(PickupTarget, glam::IVec3),
    Gather(usize),
    Roster(u32),
}

//显示工单状态时一起保留可执行的操作，避免按渲染帧重查仓库。
#[derive(Clone)]
struct Progress {
    text: String,
    issue: bool,
    help: Option<Help>,
}

//用工坊的实际领料规则区分缺货、断路和分工暂停。
fn diagnose(world: &GameWorld, order: &CraftOrder, recipe: &ResolvedRecipe) -> Progress {
    let stock = world.workshop_stock(0);
    let (text, issue) = world.order_status(order, recipe, &stock);
    let mut progress = Progress { text, issue, help: None };
    if !issue || order.has_expired_items(world.tick_count) { return progress; }
    if let Some(problem) = world.workshop_pickup_issue(recipe, Some(order), &stock) {
        progress.help = Some(Help::Pickup(problem.target, problem.cell));
    } else if order.products.is_empty() && !order.fulfilled() {
        let mut pending = stock.totals.clone();
        world.add_pending_products(0, Some(order.id), &mut pending);
        let missing = |units: &[u32]| world.ingredient_shortages(0, &recipe.ingredients, Some(order), units);
        let shortages = missing(&pending);
        if let Some(row) = shortages.iter().position(|&n| n > 0) {
            let ing = &recipe.ingredients[row];
            if ing.exact_res.is_some() || ing.candidates.is_some() { progress.help = Some(Help::Gather(row)); }
        } else if missing(&stock.totals).iter().any(|&n| n > 0) {
            progress.text = lang::tr("ui.tutorial.deliveries_queued_orders_cover_materials").to_owned();
            progress.issue = false;
        }
    }
    if progress.issue && progress.help.is_none() && order.assigned_to.is_none()
        && let Some(&(c, CraftReadiness::Disabled)) = stock.craft_workers(world, recipe).first() {
        progress.text = lang::trf("ui.tutorial.job_duties_turned_off", &[format_args!("{}", c.name)]);
        progress.help = Some(Help::Roster(c.id));
    }
    progress
}

//暂停期间撤单、重排或库存变化时也刷新诊断。
fn progress(ctx: &Context, world: &GameWorld, order: &CraftOrder, recipe: &ResolvedRecipe) -> Progress {
    let key = Id::new("intro_bench_progress");
    let stamp = ProgressStamp {
        seed: world.world_seed,
        tick: world.tick_count / 5,
        rev: world.rev_world_state,
        order_id: order.id,
        assigned_to: order.assigned_to,
        supplies: order.supplies.len() + order.reserve_supplies.len(),
        products: order.products.len(),
        queue_paused: world.workshops[JobId::Carpenter.index()].paused(0),
        order_paused: order.paused,
    };
    if let Some((previous, result)) = ctx.data(|d| d.get_temp::<(ProgressStamp, Progress)>(key))
        && previous == stamp { return result; }
    let result = diagnose(world, order, recipe);
    ctx.data_mut(|d| d.insert_temp(key, (stamp, result.clone())));
    result
}

//只定位实际受阻的物品或箱柜，分工仍由玩家在居民名册中调整。
pub(super) fn draw(ui: &mut Ui, world: &GameWorld, order: &CraftOrder, state: &mut UiState,
                   tool: &mut ToolMode, actions: &mut UiActions) {
    let recipe = world.workshop_recipe(0, JobId::Carpenter, &order.recipe_id).expect_text("ui.tutorial.tutorial_order_recipe_verified");
    let result = progress(ui.ctx(), world, order, recipe);
    ui.colored_label(if result.issue { Color32::GOLD } else { Color32::WHITE }, result.text);
    match result.help {
        Some(Help::Gather(row)) => super::gather(ui, world, state, tool, actions, super::Supply::Ingredient(&recipe.ingredients[row])),
        Some(Help::Pickup(target, cell)) if ui.small_button(lang::tr("ui.tutorial.locate_source")).clicked() => {
            state.activate_tool(tool, ToolMode::Select);
            actions.select_target = match target {
                PickupTarget::Ground(id) => Some(SelectedTarget::DroppedItem(id)),
                PickupTarget::Container(id) => Some(SelectedTarget::Furniture(id)),
                PickupTarget::Camp => None,
            };
            actions.clear_selection = actions.select_target.is_none();
            actions.focus_pos = Some(cell.as_vec3() + glam::Vec3::splat(0.5));
            actions.clicked_ui = true;
            actions.small_click = true;
        }
        Some(Help::Roster(id)) if ui.small_button(lang::tr("ui.tutorial.view_assignments")).clicked() => {
            activate(Command::Panel(ManagementPanel::Citizens), state, tool, actions);
            actions.select_target = Some(SelectedTarget::Citizen(id));
            actions.clicked_ui = true;
        }
        _ => {}
    }
}
