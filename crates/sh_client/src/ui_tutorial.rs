use sh_assets::i18n::{self as lang, ExpectText as _};
mod hint;
mod objective;

use egui::{Color32, Context, RichText, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, JobId, tutorial::IntroTutorial};

use crate::ui::{CraftQueueOp, SelectedTarget, ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{self as skin, SkinButtonStyle, WindowPosition};
pub use hint::highlight;

//房主和访客共用选址时的鼠标旋转操作，和家具快捷键写入同一个角度。
pub(super) fn camp_rotation(ui: &mut egui::Ui, steps: &mut i32, actions: &mut UiActions) {
    for (label, step) in [(lang::tr("ui.tutorial.turn_left"), 1), (lang::tr("ui.tutorial.turn_right"), -1)] {
        if ui.button(label).clicked() {
            *steps = (*steps + step).rem_euclid(4);
            actions.small_click = true;
            actions.clicked_ui = true;
        }
    }
}

//保留手动选址，也可让营旗直接落在附近合适的空地。两种方式提交相同的落营命令。
pub(super) fn landing(ctx: &Context, assets: &AssetDatabase, world: &GameWorld, steps: &mut i32, actions: &mut UiActions) {
    egui::Area::new(egui::Id::new("camp_guide")).movable(false)
        .anchor(egui::Align2::CENTER_TOP, vec2(0.0, 16.0)).show(ctx, |ui| {
            egui::Frame::NONE.fill(Color32::from_black_alpha(207)).inner_margin(10).show(ui, |ui| {
                ui.set_max_width((ctx.screen_rect().width() - 40.0).clamp(120.0, 480.0));
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(lang::trf("ui.tutorial.choose_campsite", &[format_args!("{}", world.game_mode.label())])).strong().size(18.0).color(Color32::WHITE));
                    ui.colored_label(Color32::from_rgb(122, 213, 255), lang::tr("ui.tutorial.blue_marks_flag"));
                    ui.colored_label(Color32::GOLD, lang::tr("ui.tutorial.gold_marks_hearth"));
                    ui.label(lang::tr("ui.tutorial.left_click_pitch_camp"));
                    camp_rotation(ui, steps, actions);
                    let notice = ui.id().with(("camp_notice", world.world_seed));
                    if ui.button(lang::tr("ui.tutorial.camp_suggested_site")).on_hover_text(lang::tr("ui.tutorial.find_flat_land_near_center")).clicked() {
                        actions.clicked_ui = true;
                        let turns = steps.rem_euclid(4) as u8;
                        if let Some(cell) = world.recommended_camp(&assets.building.starter_cabin, turns) {
                            actions.player_commands.push(sh_sim::PlayerCommand::PlaceCampBanner {
                                cell: cell.to_array(),
                                turns,
                                banner_style: world.pending_embark.as_ref().map_or(0, |p| p.banner_buff_idx),
                            });
                            actions.focus_pos = Some(cell.as_vec3());
                            ui.data_mut(|d| d.remove::<bool>(notice));
                        } else {
                            ui.data_mut(|d| d.insert_temp(notice, true));
                        }
                    }
                    if ui.data(|d| d.get_temp::<bool>(notice)).is_some() {
                        ui.colored_label(Color32::GOLD, lang::tr("ui.tutorial.suitable_flat_land_near_center"));
                    }
                });
            });
        });
}

//教程只属于开局主城，客户机不显示其他城镇的目标提示。
pub fn step(world: &GameWorld) -> IntroTutorial {
    if world.viewer == 0 && world.is_camp_placed { world.tutorial } else { IntroTutorial::Inactive }
}

//提交过工作台配方后引导玩家关窗等待，避免连续下单。
pub fn bench_queued(world: &GameWorld) -> bool {
    world.tutorial_bench_order().is_some() || world.tutorial_bench_carrier().is_some()
}

//在制批次可由其他木匠接手。没有人在做时，先检查整个队列，再检查单张工单。
fn bench_resume(world: &GameWorld, order: &sh_sim::CraftOrder) -> Option<CraftQueueOp> {
    let queue = &world.workshops[JobId::Carpenter.index()];
    let mut started = false;
    for batch in queue.family(order.id) {
        if batch.assigned_to.is_some() { return None; }
        started |= batch.on_bench();
    }
    if queue.paused(0) { return Some(CraftQueueOp::TogglePause); }
    let maintain = order.mode.is_maintain();
    if !started && queue.paused_for(0, maintain) {
        return Some(CraftQueueOp::SetGroupPaused { maintain, paused: false });
    }
    (order.paused && !started && !order.awaiting_final_pickup())
        .then_some(CraftQueueOp::SetPaused { order: order.id, paused: false })
}

//只在整个工坊停工时突出队列挂牌，单张工单由引导卡单独恢复。
pub fn bench_paused(world: &GameWorld) -> bool {
    world.tutorial_bench_order().is_some_and(|o| bench_resume(world, o) == Some(CraftQueueOp::TogglePause))
        && world.tutorial_bench_carrier().is_none()
}

//如有未提交草图，回到原设计。新图直接选用核心包里的敞口小屋。
fn starter_cabin(assets: &AssetDatabase, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) {
    use crate::ui_build_templates::{choose_template, template_key};
    crate::ui_menu::activate(crate::ui_menu::Command::Panel(crate::ui::ManagementPanel::Build), state, tool, actions);
    actions.clear_selection = true;
    if !state.active_draft.is_empty() { return; }
    let (index, plan) = assets.building_templates.iter().enumerate()
        .find(|(_, bp)| bp.id == sh_assets::building_template::STARTER_CABIN).expect_text("ui.tutorial.starter_cabin_generated_during_loading");
    state.placement_rot_steps = 0;
    choose_template(state, tool, actions, assets, Some(index), plan.id.clone(), template_key(plan));
}

//确认工作台后衔接第一栋建筑，已完成的目标直接计入。
fn message(step: IntroTutorial, target: u8) -> Option<(&'static str, std::borrow::Cow<'static, str>)> {
    use IntroTutorial::*;
    let (title, text) = match step {
        Invitation => return Some((lang::tr("ui.tutorial.starting_supplies"), lang::trf("ui.tutorial.start_having_hearthlings_chop_down", &[format_args!("{target}")]).into())),
        HarvestComplete => (lang::tr("ui.tutorial.wood_gathered"), lang::tr("ui.tutorial.logs_other_natural_resources_build")),
        ExplainStockpile => (lang::tr("ui.tutorial.place_wood"), lang::tr("ui.tutorial.have_gathered_enough_wood_make")),
        ExplainCarpenter => (lang::tr("ui.tutorial.carpenter_appointed"), lang::tr("ui.tutorial.have_wood_stockpile_town_still")),
        TownCrafters => (lang::tr("ui.tutorial.town_crafters"), lang::tr("ui.tutorial.carpenters_other_crafters_make_beds")),
        ExplainBench => (lang::tr("ui.tutorial.make_workbench"), lang::tr("ui.tutorial.carpenter_needs_workbench_craft_more")),
        ExplainPlacement => (lang::tr("ui.tutorial.place_carpenter_workbench"), lang::tr("ui.tutorial.workbench_ready_find_open_spot")),
        Complete => (lang::tr("ui.tutorial.carpenter_gets_work"), lang::tr("ui.tutorial.build_house_make_through_first")),
        Settled => (lang::tr("ui.tutorial.home_last"), lang::tr("ui.tutorial.first_building_complete_hearthlings_have")),
        _ => return None,
    };
    Some((title, text.into()))
}

//木材收齐、划地和转职后的说明要等前一扇窗口关闭，延时使用界面时间。
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &mut GameWorld,
    state: &mut UiState,
    tool: &mut ToolMode,
    selected: Option<SelectedTarget>,
    actions: &mut UiActions,
) {
    use IntroTutorial::*;
    let hint = hint::Hint::take(ctx);
    let current = step(world);
    //设计期间让出造价单和配件栏，离开后继续当前引导步骤。
    if state.designing(*tool) {
        state.tutorial_delay = None;
        return;
    }
    if current == Inactive || state.show_esc_menu || state.show_settings_panel || state.show_save_panel
        || state.show_mp_menu || state.active_bulletin_id.is_some() || state.town_tier_success_tier.is_some()
        || state.character_sheet_citizen_id.is_some() || state.build_confirmation.is_some() {
        state.tutorial_delay = None;
        return;
    }
    let editing_zone = matches!(selected, Some(SelectedTarget::StockpileZone(id))
        if state.open_submenu.is_none() && world.stockpile_zones.iter().any(|z| z.owner == 0 && z.id == id));
    if state.promotion_citizen_id.is_some() || (current == ExplainCarpenter && editing_zone)
        || (current == ExplainPlacement && state.show_workshop_panel) {
        state.tutorial_delay = None;
        if let Some(hint) = hint { hint.draw(ctx); }
        return;
    }
    if let Some((title, description)) = message(current, world.tutorial_log_target()) {
        let delay = match current {
            ExplainStockpile => 0.5,
            ExplainCarpenter => 1.0,
            _ => 0.0,
        };
        let now = ctx.input(|i| i.time);
        if state.tutorial_delay.is_none_or(|(prior, _)| prior != current) {
            state.tutorial_delay = Some((current, now + delay));
        }
        if state.tutorial_delay.is_some_and(|(_, until)| now < until) { return; }
        let mut open = true;
        let mut accepted = false;
        let mut skip = false;
        let mut start_building = false;
        let mut save = false;
        let has_site = current == Complete && world.tutorial_site().is_some();
        let height = if matches!(current, Complete | Settled) { 264.0 } else { 230.0 };
        skin::game_modal(ctx, tex, assets, "intro_message", title, vec2(552.0, height),
            WindowPosition::Centered, &mut open, |ui, tex| {
                ui.vertical_centered(|ui| {
                    ui.add_space(5.0);
                    ui.label(RichText::new(description).size(18.0).color(Color32::WHITE));
                    ui.add_space(16.0);
                    let button = match current {
                        Invitation => lang::tr("ui.tutorial.start_tutorial"),
                        ExplainStockpile => lang::tr("ui.tutorial.create_stockpile"),
                        ExplainCarpenter => lang::tr("ui.tutorial.appoint_carpenter"),
                        ExplainBench => lang::tr("ui.tutorial.view_workbench_recipe"),
                        ExplainPlacement => lang::tr("ui.tutorial.choose_location"),
                        Complete if !has_site && state.active_draft.is_empty() => lang::tr("ui.tutorial.preview_cabin"),
                        Complete if !has_site => lang::tr("ui.tutorial.continue_designing"),
                        Complete => lang::tr("ui.tutorial.check_progress"),
                        Settled => lang::tr("ui.tutorial.keep_playing"),
                        _ => lang::tr("ui.tutorial.ok"),
                    };
                    let width = 308.0;
                    ui.allocate_ui(vec2(width, 42.0), |ui| {
                        ui.horizontal(|ui| {
                            accepted = skin::skin_button_variant(ui, tex, assets, button,
                                vec2(148.0, 40.0), SkinButtonStyle::Green).clicked();
                            if current == Settled {
                                save = skin::skin_button(ui, tex, assets, lang::tr("ui.tutorial.new_save"), vec2(146.0, 40.0), false).clicked();
                            } else if current == Complete {
                                start_building = skin::skin_button(ui, tex, assets, lang::tr("ui.tutorial.design_own"), vec2(146.0, 40.0), false).clicked();
                            } else {
                                skip = skin::skin_button(ui, tex, assets, lang::tr("ui.tutorial.skip_tutorial"), vec2(146.0, 40.0), false).clicked();
                            }
                        });
                    });
                });
            });
        if skip || accepted || start_building || save || !open {
            state.tutorial_delay = None;
            if skip || (!open && current == Invitation) {
                world.tutorial = Inactive;
            } else {
                if current == ExplainCarpenter { state.tutorial_stats_seen = false; }
                world.acknowledge_tutorial();
            }
            if save {
                state.show_save_panel = true;
                state.new_save_name.clear();
                actions.save_new_slot = true;
                actions.opened_menu = true;
            } else if accepted && matches!((current, world.tutorial),
                (ExplainStockpile, Stockpile) | (ExplainCarpenter, Carpenter) | (ExplainBench, CraftBench)
                | (ExplainPlacement, PlaceBench)) {
                objective::begin_step(world.tutorial, world, state, tool, actions);
            } else if accepted && current == Complete && !has_site {
                starter_cabin(assets, state, tool, actions);
            } else if start_building {
                crate::ui_menu::activate(crate::ui_menu::Command::Panel(crate::ui::ManagementPanel::Build), state, tool, actions);
                if state.active_draft.is_empty() {
                    state.custom_build.open_drawer(crate::ui_build::BuildDrawer::Templates);
                }
                actions.clear_selection = true;
            } else {
                actions.small_click = true;
            }
        }
        return;
    }
    state.tutorial_delay = None;
    if let Some(hint) = hint { hint.draw(ctx); }
    if state.show_workshop_panel || state.show_citizens_panel || state.show_furniture_panel || editing_zone {
        return;
    }
    objective::draw(ctx, assets, current, world, state, tool, actions);
}
