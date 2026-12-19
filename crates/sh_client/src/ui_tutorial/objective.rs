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
        _ => unreachable!("只有可直接操作的引导步骤能打开工具"),
    }
}

//定位只切换镜头与选中项，居民仍按原任务继续领料或送货。
fn locate(ui: &mut Ui, target: SelectedTarget, pos: glam::Vec3, actions: &mut UiActions) {
    if ui.small_button("定位").clicked() {
        actions.select_target = Some(target);
        actions.focus_pos = Some(pos);
        actions.small_click = true;
    }
}

//展示工作台搬运、工单状态或下单入口，库存离手时也能衔接后续操作。
fn craft_bench(ui: &mut Ui, world: &GameWorld, state: &mut UiState,
               tool: &mut ToolMode, actions: &mut UiActions) {
    if let Some(c) = world.tutorial_bench_carrier() {
        ui.label(format!("{} 正在搬运工作台", c.name));
        locate(ui, SelectedTarget::Citizen(c.id), c.pos, actions);
    } else {
        let button = if let Some(order) = world.tutorial_bench_order() {
            if let Some(op) = super::bench_resume(world, order) {
                let (status, button) = if op == CraftQueueOp::TogglePause {
                    ("木匠工坊已暂停", "恢复木匠工坊")
                } else { ("工作台工单已暂停", "恢复这一单") };
                ui.colored_label(Color32::GOLD, status);
                if ui.small_button(button).clicked() {
                    actions.craft_queue_action = Some((JobId::Carpenter, op));
                    actions.sfx.push(crate::audio::SfxKind::WorkshopResume);
                    actions.clicked_ui = true;
                }
            } else if !world.town(0).work_enabled.job {
                ui.colored_label(Color32::GOLD, "全镇本职工作已暂停");
                if ui.small_button("恢复全镇本职工作").clicked() {
                    let mut flags = world.town(0).work_enabled;
                    flags.job = true;
                    actions.player_commands.push(sh_sim::PlayerCommand::SetTownWorkEnabled { flags });
                    actions.clicked_ui = true;
                    actions.small_click = true;
                }
            } else {
                bench::draw(ui, world, order, state, tool, actions);
            }
            "查看工单"
        } else { "制作木匠工作台" };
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
        Supply::Wood => ("就近采木", base),
        Supply::Ingredient(ing) => ("就近补采", base.with(&ing.legacy_key)),
        Supply::Site(site, mat) => ("就近补采", base.with((site.id, mat))),
    };
    let now = ui.input(|i| i.time);
    if ui.small_button(label).on_hover_text("标记一处可达的资源并移动镜头，可继续框选周围的资源").clicked() {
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
            ui.label(format!("原木　{logs} / {}", world.tutorial_log_target()));
            if *tool == ToolMode::Harvest {
                ui.label("拖框选择树木");
            } else if ui.small_button("采集木材").clicked() {
                activate(Command::Tool(ToolMode::Harvest), state, tool, actions);
            }
            gather(ui, world, state, tool, actions, Supply::Wood);
        }
        Stockpile => {
            if *tool == ToolMode::Stockpile {
                ui.label("在平地上拖出一块堆场");
            } else if ui.small_button("划定堆场").clicked() {
                begin_step(step, world, state, tool, actions);
            }
        }
        Carpenter => {
            if ui.small_button("委任木匠").clicked() {
                begin_step(step, world, state, tool, actions);
            }
        }
        AwaitCarpenter => {
            if let Some(c) = world.tutorial_apprentice() {
                let progress = match c.promotion_stage(JobId::Carpenter) {
                    Some(sh_sim::promotion_pickup::PromotionStage::Waiting) => "正在等候领取木匠锯",
                    Some(sh_sim::promotion_pickup::PromotionStage::Collecting) => "正前往领取木匠锯",
                    _ => "正在就任木匠",
                };
                ui.label(format!("{} {progress}", c.name));
                locate(ui, SelectedTarget::Citizen(c.id), c.pos, actions);
            }
        }
        CraftBench => craft_bench(ui, world, state, tool, actions),
        PlaceBench => {
            if let Some(f) = world.tutorial_pending_bench() {
                ui.label(if f.reserved_by.is_some() { "工人正在安装工作台" } else { "等待勾选“建造”的居民接单" });
                locate(ui, SelectedTarget::Furniture(f.id), f.pos, actions);
            } else if let Some((site, fixture)) = world.tutorial_bench_site() {
                if site.phase == ConstructionPhase::Paused {
                    construction::resume(ui, site, actions);
                } else { ui.label(site.phase.label()); }
                locate(ui, SelectedTarget::Building(site.id), fixture.cell.as_vec3() + glam::Vec3::splat(0.5), actions);
            } else if world.installation_stock(0, bench) > 0 {
                if *tool == ToolMode::PlaceFurniture && state.selected_furniture_uri.as_deref() == Some(bench) {
                    ui.label("点击空地摆放工作台");
                } else if ui.small_button("摆放木匠工作台").clicked() {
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
        ui.label("建成第一栋房屋");
        let label = if state.active_draft.is_empty() { "预览小屋" } else { "继续设计" };
        if ui.small_button(label).clicked() { super::starter_cabin(assets, state, tool, actions); }
    }
    if !world.first_dawn_passed() {
        ui.label(if world.paused { "等到次日天亮" } else { "等到次日天亮，可用速度按钮加速" });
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
                        ui.label(RichText::new("开局引导").size(16.0).color(Color32::WHITE));
                        if world.paused && ui.small_button("继续游戏").clicked() {
                            actions.playback_speed = Some(world.time_scale);
                        }
                        if ui.small_button("跳过引导").clicked() {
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
