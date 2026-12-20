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
    for (label, step) in [("左转", 1), ("右转", -1)] {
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
                    ui.label(RichText::new(format!("选择营地 · {}", world.game_mode.label())).strong().size(18.0).color(Color32::WHITE));
                    ui.colored_label(Color32::from_rgb(122, 213, 255), "蓝色为营旗");
                    ui.colored_label(Color32::GOLD, "金色为炉火");
                    ui.label("左键确认落营");
                    camp_rotation(ui, steps, actions);
                    let notice = ui.id().with(("camp_notice", world.world_seed));
                    if ui.button("推荐位置扎营").on_hover_text("在地图中心附近寻找能通往木材、能摆下小屋的平地并立即落营").clicked() {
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
                        ui.colored_label(Color32::GOLD, "中心附近没有合适的连片平地，请在地图上手动选址。");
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
        .find(|(_, bp)| bp.id == sh_assets::building_template::STARTER_CABIN).expect("核心小屋在加载时生成");
    state.placement_rot_steps = 0;
    choose_template(state, tool, actions, assets, Some(index), plan.id.clone(), template_key(plan));
}

//确认工作台后衔接第一栋建筑，已完成的目标直接计入。
fn message(step: IntroTutorial, target: u8) -> Option<(&'static str, std::borrow::Cow<'static, str>)> {
    use IntroTutorial::*;
    let (title, text) = match step {
        Invitation => return Some(("起步物资", format!("先让居民砍伐附近的树木，收集 {target} 份原木。").into())),
        HarvestComplete => ("原木备齐了", "有了木材和其他天然资源，就能建造房屋、制作物品。小镇可以开始发展了！"),
        ExplainStockpile => ("给木材找个地方", "木材已经收集好了。划一块堆场，让居民把木材和其他物资送去保管。"),
        ExplainCarpenter => ("委任一名木匠", "木材和堆场都有了，镇子里却还空荡荡的。好在出发时带了一把锯子，让一位居民当木匠吧！"),
        TownCrafters => ("镇上的工匠", "木匠和其他工匠能为小镇制作床铺、建材和装备。居民领到锯子后，就能正式成为木匠。"),
        ExplainBench => ("制作一张工作台", "木匠需要工作台才能制作更多物品。现在去工坊安排第一张工作台的制作。"),
        ExplainPlacement => ("摆放木匠工作台", "工作台做好了。选一块空地把它摆好，木匠才能在这里工作。"),
        Complete => ("木匠开工了", "最后一步，建好一栋房屋并度过第一个夜晚。可以预览敞口小屋，也可以自己设计。选好位置放下蓝图后，点击“开始建造”。"),
        Settled => ("小镇安家了", "第一栋建筑已经竣工，居民也度过了首夜。你可以继续经营，或新建存档，下次从主菜单继续。"),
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
                        Invitation => "开始引导",
                        ExplainStockpile => "划定堆场",
                        ExplainCarpenter => "委任木匠",
                        ExplainBench => "查看工作台配方",
                        ExplainPlacement => "选择摆放位置",
                        Complete if !has_site && state.active_draft.is_empty() => "预览小屋",
                        Complete if !has_site => "继续设计",
                        Complete => "查看进度",
                        Settled => "继续经营",
                        _ => "确定",
                    };
                    let width = 308.0;
                    ui.allocate_ui(vec2(width, 42.0), |ui| {
                        ui.horizontal(|ui| {
                            accepted = skin::skin_button_variant(ui, tex, assets, button,
                                vec2(148.0, 40.0), SkinButtonStyle::Green).clicked();
                            if current == Settled {
                                save = skin::skin_button(ui, tex, assets, "新建存档", vec2(146.0, 40.0), false).clicked();
                            } else if current == Complete {
                                start_building = skin::skin_button(ui, tex, assets, "自行设计", vec2(146.0, 40.0), false).clicked();
                            } else {
                                skip = skin::skin_button(ui, tex, assets, "跳过引导", vec2(146.0, 40.0), false).clicked();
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
