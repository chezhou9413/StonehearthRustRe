use sh_assets::i18n as lang;
use egui::{Area, Color32, Context, Frame, Id, Order, RichText, Stroke, Ui, vec2};
use sh_sim::{ConstructionPhase, GameWorld, JobId, tutorial::IntroTutorial};

use crate::ui::{CraftQueueOp, ManagementPanel, SelectedTarget, ToolMode, UiActions, UiState};
use crate::ui_menu::{Command, activate};
use crate::ui_workshop::WorkshopTarget;

mod bench;
mod construction;

//打开实际下单的批次，未下单时定位当前城镇解锁的配方，仍由玩家决定是否制作。
fn workshop(world: &GameWorld, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) {
    let job = JobId::Carpenter;
    activate(Command::Panel(ManagementPanel::Workshop(job)), state, tool, actions);
    if let Some(order) = world.tutorial_bench_order() {
        state.inspect_cost(WorkshopTarget::order(job, order));
    } else if let Some(rec) = world.workshop_recipes(0, job)
        .find(|r| r.placeable_uri.as_deref() == Some(world.tutorial_bench())) {
        state.open_workshop(job, Some(rec.id.clone()));
    }
}

//说明窗和进度卡共用操作入口，关闭说明或提前达标时不替玩家下单。
pub(super) fn begin_step(step: IntroTutorial, world: &GameWorld, state: &mut UiState,
                         tool: &mut ToolMode, actions: &mut UiActions) {
    state.activate_tool(tool, ToolMode::Select);
    actions.clicked_ui = true;
    actions.clear_selection = true;
    match step {
        IntroTutorial::Stockpile => activate(Command::Tool(ToolMode::Stockpile), state, tool, actions),
        IntroTutorial::Carpenter => activate(Command::Panel(ManagementPanel::Citizens), state, tool, actions),
        IntroTutorial::CraftBench => workshop(world, state, tool, actions),
        IntroTutorial::PlaceBench => {
            //选择落点后再按实际通路找工作台，避免沿用上一件家具的品质或货位。
            state.selected_furniture_uri = Some(world.tutorial_bench().to_owned());
            state.selected_furniture_source = None;
            state.placement_rot_steps = 0;
            *tool = ToolMode::PlaceFurniture;
            actions.sfx.push(crate::audio::SfxKind::BulletinPopup);
        }
        _ => unreachable!("{}", lang::tr("ui.tutorial.only_interactive_tutorial_steps_open")),
    }
}

//定位只切换镜头与选中项，居民仍按原任务继续领料或送货。
fn locate(ui: &mut Ui, target: SelectedTarget, pos: glam::Vec3, actions: &mut UiActions) {
    if ui.small_button(lang::tr("ui.tutorial.locate")).clicked() {
        actions.select_target = Some(target);
        actions.focus_pos = Some(pos);
        actions.small_click = true;
    }
}

//展示工作台搬运、工单状态或下单入口，库存离手时也能衔接后续操作。
fn craft_bench(ui: &mut Ui, world: &GameWorld, state: &mut UiState,
               tool: &mut ToolMode, actions: &mut UiActions) {
    if let Some(c) = world.tutorial_bench_carrier() {
        ui.label(lang::trf("ui.tutorial.carrying_workbench", &[format_args!("{}", c.name)]));
        locate(ui, SelectedTarget::Citizen(c.id), c.pos, actions);
    } else {
        let button = if let Some(order) = world.tutorial_bench_order() {
            if let Some(op) = super::bench_resume(world, order) {
                let (status, button) = if op == CraftQueueOp::TogglePause {
                    (lang::tr("ui.tutorial.carpenter_workshop_paused"), lang::tr("ui.tutorial.resume_carpenter_workshop"))
                } else { (lang::tr("ui.tutorial.workbench_order_paused"), lang::tr("ui.tutorial.resume_order")) };
                ui.colored_label(Color32::GOLD, status);
                if ui.small_button(button).clicked() {
                    actions.craft_queue_action = Some((JobId::Carpenter, op));
                    actions.sfx.push(crate::audio::SfxKind::WorkshopResume);
                    actions.clicked_ui = true;
                }
            } else if !world.town(0).work_enabled.job {
                ui.colored_label(Color32::GOLD, lang::tr("ui.tutorial.job_duties_paused_town_wide"));
                if ui.small_button(lang::tr("ui.tutorial.resume_job_duties_all")).clicked() {
                    let mut flags = world.town(0).work_enabled;
                    flags.job = true;
                    actions.player_commands.push(sh_sim::PlayerCommand::SetTownWorkEnabled { flags });
                    actions.clicked_ui = true;
                    actions.small_click = true;
                }
            } else {
                bench::draw(ui, world, order, state, tool, actions);
            }
            lang::tr("ui.tutorial.view_orders")
        } else { lang::tr("ui.tutorial.craft_carpenter_workbench") };
        if ui.small_button(button).clicked() { begin_step(IntroTutorial::CraftBench, world, state, tool, actions); }
    }
}

//工作台按实际配方匹配原料，施工按建筑材质找货。
enum Supply<'a> {
    Wood,
    Ingredient(&'a sh_sim::ResolvedIngredient),
    Site(&'a sh_sim::ConstructionSite, sh_assets::building_template::BuildMaterial),
}

//点击时才查找货源，已有采集任务和农田只定位。
fn gather(ui: &mut Ui, world: &GameWorld, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions,
          supply: Supply<'_>) {
    use sh_sim::farming::IngredientSource;
    let base = ui.id().with(("intro_harvest", world.world_seed));
    let (label, key) = match supply {
        Supply::Wood => (lang::tr("ui.tutorial.chop_nearby_trees"), base),
        Supply::Ingredient(ing) => (lang::tr("ui.tutorial.gather_nearby"), base.with(&ing.legacy_key)),
        Supply::Site(site, mat) => (lang::tr("ui.tutorial.gather_nearby"), base.with((site.id, mat))),
    };
    let now = ui.input(|i| i.time);
    if ui.small_button(label).on_hover_text(lang::tr("ui.tutorial.mark_reachable_resource_move_camera")).clicked() {
        let result = match supply {
            Supply::Wood => world.tutorial_wood_source().map(|node| IngredientSource::Harvest(node.id)),
            Supply::Site(site, mat) => world.nearest_building_harvest(site, mat).map(|node| IngredientSource::Harvest(node.id)),
            Supply::Ingredient(ing) => world.ingredient_source(0, ing.candidates.as_deref().unwrap_or(ing.exact_res.as_slice())),
        };
        actions.clicked_ui = true;
        match result {
            Ok(source) => {
                if let IngredientSource::Harvest(id) = source
                    && world.harvest_node(id).is_some_and(|node| node.harvest_owner.is_none()) {
                    actions.request_harvest_node = Some(id);
                }
                state.focus_ingredient(world, source, tool, actions);
                ui.data_mut(|d| d.remove::<(f64, sh_sim::HarvestBlock)>(key));
            }
            Err(reason) => ui.data_mut(|d| d.insert_temp(key, (now, reason))),
        }
    }
    if let Some((at, reason)) = ui.data(|d| d.get_temp::<(f64, sh_sim::HarvestBlock)>(key))
        && (0.0..4.0).contains(&(now - at)) {
        ui.colored_label(Color32::GOLD, crate::ui_hud::harvest_issue(reason));
    }
}

//工位上的成品仍需领走。与工坊共用订单诊断，缺料、停工和无法到达都有对应操作入口。
fn progress(ui: &mut Ui, step: IntroTutorial, world: &GameWorld, state: &mut UiState,
            tool: &mut ToolMode, actions: &mut UiActions) {
    use IntroTutorial::*;
    let bench = world.tutorial_bench();
    match step {
        Harvest { logs } => {
            ui.label(lang::trf("ui.tutorial.logs", &[format_args!("{logs}"), format_args!("{}", world.tutorial_log_target())]));
            if *tool == ToolMode::Harvest {
                ui.label(lang::tr("ui.tutorial.drag_box_around_trees"));
            } else if ui.small_button(lang::tr("ui.tutorial.gather_wood")).clicked() {
                activate(Command::Tool(ToolMode::Harvest), state, tool, actions);
            }
            gather(ui, world, state, tool, actions, Supply::Wood);
        }
        Stockpile => {
            if *tool == ToolMode::Stockpile {
                ui.label(lang::tr("ui.tutorial.drag_rectangle_flat_ground_make"));
            } else if ui.small_button(lang::tr("ui.tutorial.create_stockpile")).clicked() {
                begin_step(step, world, state, tool, actions);
            }
        }
        Carpenter => {
            if ui.small_button(lang::tr("ui.tutorial.appoint_carpenter")).clicked() {
                begin_step(step, world, state, tool, actions);
            }
        }
        AwaitCarpenter => {
            if let Some(c) = world.tutorial_apprentice() {
                let progress = match c.promotion_stage(JobId::Carpenter) {
                    Some(sh_sim::promotion_pickup::PromotionStage::Waiting) => lang::tr("ui.tutorial.waiting_carpenter_saw"),
                    Some(sh_sim::promotion_pickup::PromotionStage::Collecting) => lang::tr("ui.tutorial.picking_up_carpenter_saw"),
                    _ => lang::tr("ui.tutorial.becoming_carpenter"),
                };
                ui.label(format!("{} {progress}", c.name));
                locate(ui, SelectedTarget::Citizen(c.id), c.pos, actions);
            }
        }
        CraftBench => craft_bench(ui, world, state, tool, actions),
        PlaceBench => {
            if let Some(f) = world.tutorial_pending_bench() {
                ui.label(if f.reserved_by.is_some() { lang::tr("ui.tutorial.worker_installing_workbench") } else { lang::tr("ui.tutorial.waiting_hearthling_build_enabled") });
                locate(ui, SelectedTarget::Furniture(f.id), f.pos, actions);
            } else if let Some((site, fixture)) = world.tutorial_bench_site() {
                if site.phase == ConstructionPhase::Paused {
                    construction::resume(ui, site, actions);
                } else { ui.label(site.phase.label()); }
                locate(ui, SelectedTarget::Building(site.id), fixture.cell.as_vec3() + glam::Vec3::splat(0.5), actions);
            } else if world.installation_stock(0, bench) > 0 {
                if *tool == ToolMode::PlaceFurniture && state.selected_furniture_uri.as_deref() == Some(bench) {
                    ui.label(lang::tr("ui.tutorial.click_open_ground_place_workbench"));
                } else if ui.small_button(lang::tr("ui.tutorial.place_carpenter_workbench")).clicked() {
                    begin_step(step, world, state, tool, actions);
                }
            } else if !world.furniture.iter().any(|f| f.owner == 0 && f.built && f.uri == bench) {
                craft_bench(ui, world, state, tool, actions);
            }
        }
        _ => {}
    }
}

//施工被打断时提供准确的工地定位。拆掉蓝图后可以重新选用起步模板。
fn settle(ui: &mut Ui, assets: &sh_assets::AssetDatabase, world: &GameWorld, state: &mut UiState,
          tool: &mut ToolMode, actions: &mut UiActions) {
    if let Some(site) = world.tutorial_site() {
        construction::draw(ui, world, site, state, tool, actions);
        locate(ui, SelectedTarget::Building(site.id), site.center_world(), actions);
    } else {
        ui.label(lang::tr("ui.tutorial.build_first_house"));
        let label = if state.active_draft.is_empty() { lang::tr("ui.tutorial.preview_cabin") } else { lang::tr("ui.tutorial.continue_designing") };
        if ui.small_button(label).clicked() { super::starter_cabin(assets, state, tool, actions); }
    }
    if !world.first_dawn_passed() {
        ui.label(if world.paused { lang::tr("ui.tutorial.wait_dawn") } else { lang::tr("ui.tutorial.wait_dawn_use_speed_controls") });
    }
}

//引导卡可拖动，窄窗口内按可用宽度换行。恢复时间也走游戏速度按钮的命令路径。
pub(super) fn draw(ctx: &Context, assets: &sh_assets::AssetDatabase, step: IntroTutorial, world: &mut GameWorld, state: &mut UiState,
                   tool: &mut ToolMode, actions: &mut UiActions) {
    let screen = ctx.screen_rect();
    Area::new(Id::new("sh_intro_tutorial")).order(Order::Middle)
        .default_pos(screen.left_top() + vec2(16.0, 174.0)).movable(true).constrain(true).show(ctx, |ui| {
            Frame::NONE.fill(Color32::from_rgba_unmultiplied(80, 70, 52, 238))
                .stroke(Stroke::new(2.0_f32, Color32::BLACK)).inner_margin(8).show(ui, |ui| {
                    ui.set_max_width((screen.width() - 48.0).clamp(120.0, 316.0));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(lang::tr("ui.tutorial.getting_started")).size(16.0).color(Color32::WHITE));
                        if world.paused && ui.small_button(lang::tr("ui.tutorial.resume_game")).clicked() {
                            actions.playback_speed = Some(world.time_scale);
                        }
                        if ui.small_button(lang::tr("ui.tutorial.skip_tutorial")).clicked() {
                            world.tutorial = IntroTutorial::Inactive;
                            actions.small_click = true;
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if step == IntroTutorial::Homestead {
                            settle(ui, assets, world, state, tool, actions);
                        } else {
                            progress(ui, step, world, state, tool, actions);
                        }
                    });
                });
        });
}
