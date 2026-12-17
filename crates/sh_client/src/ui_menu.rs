mod command_button;
mod items;
mod widgets;

use command_button::{command_button, icon_size};
use egui::{Align2, Area, Color32, Context, Frame, Id, Order, Pos2, Rect, Sense, Vec2};
pub(crate) use items::Command;
use items::{Item, ROOT, submenu};
use sh_assets::AssetDatabase;
use sh_mods::ModRuntime;
use sh_sim::GameWorld;

use crate::ui::{ManagementPanel, StartSubMenu, ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use crate::ui_shell_kit::paint_outlined_text;
use widgets::draw_speed_controls;

//信息框、命令栏和速度条共用一排。优先使用原版居中位置，窄屏先平移，再等比缩放。
pub(crate) fn dock_geometry(screen: Rect) -> (f32, f32, f32) {
    let root = row_width(ROOT);
    let reserve = 500.0 + 8.0;
    let scale = (screen.width() / (reserve + root + 160.0)).min(1.0);
    let speed_left = screen.right() - 156.0 * scale;
    let left = (screen.center().x + (26.5 - root * 0.5) * scale)
        .max(screen.left() + reserve * scale)
        .min(speed_left - (root + 4.0) * scale);
    (left, speed_left, scale)
}

//底纹独占底部 38 点，菜单和速度按钮分别以自己的实际位置接收点击。
#[allow(clippy::too_many_arguments)]
pub fn draw_command_bar(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    scripts: &ModRuntime,
    world: &GameWorld,
    owner: u8,
    state: &mut UiState,
    tool: &mut ToolMode,
    actions: &mut UiActions,
) {
    let tutorial = tutorial_command(world, state, *tool);
    egui::TopBottomPanel::bottom("game_dock")
        .resizable(false)
        .exact_height(38.0)
        .frame(Frame::NONE)
        .show(ctx, |ui| {
            let rect = ui.max_rect();
            if let Some(tile) = tex.get_or_load_repeat_icon(
                ctx,
                assets,
                "stonehearth/ui/game/start_menu/images/dock.png",
            ) {
                let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(rect.width() / 27.0, 1.0));
                ui.painter().image(tile.id(), rect, uv, Color32::WHITE);
            }
        });

    let screen = ctx.screen_rect();
    let (left, speed_left, scale) = dock_geometry(screen);
    let bottom = screen.bottom() - scale;
    let toasts = scripts.toasts_snapshot();
    let bulletin_total = toasts.len() + world.bulletins.iter().filter(|b| b.visible_for(owner)).count();
    let mut x = left + 2.0 * scale;
    for item in ROOT {
        let active = root_active(item.command, state, *tool, world);
        let lift = if active { 8.0 * scale } else { 0.0 };
        let size = icon_size(item) * scale;
        let origin = egui::pos2(x, bottom - size.y - lift);
        let arrow = active
            && matches!(
                item.command,
                Command::Panel(ManagementPanel::Build)
                    | Command::Menu(
                        StartSubMenu::Place
                            | StartSubMenu::Zone
                            | StartSubMenu::Harvest
                            | StartSubMenu::Crafter
                            | StartSubMenu::Fight
                    )
            );
        let badge = match item.command {
            Command::Panel(ManagementPanel::Citizens) => Some(world.citizens.iter().filter(|c| c.owner == owner).count()),
            Command::Panel(ManagementPanel::Multiplayer) if world.players.len() > 1 => Some(world.players.iter().filter(|p| p.online).count()),
            Command::Menu(StartSubMenu::Bulletins) if bulletin_total > 0 => Some(bulletin_total),
            _ => None,
        };
        area(("root", item.image), origin).show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let response = command_button(ui, tex, assets, world, item, rect, arrow, badge, true);
            if tutorial == Some(item.command) { tutorial_hint(ui, rect, item.command); }
            if response.clicked() {
                activate(item.command, state, tool, actions);
            }
            if item.command == Command::Menu(StartSubMenu::Place) {
                response.context_menu(|ui| {
                    if crate::ui_game_skin::skin_button(ui,tex,assets,"放置石块  [K]",egui::vec2(149.0,36.0),false).clicked() {
                        activate(Command::Tool(ToolMode::Place), state, tool, actions);
                        ui.close_menu();
                    }
                });
            }
        });
        x += size.x + 4.0 * scale;
    }
    for menu in [
        StartSubMenu::Place,
        StartSubMenu::Harvest,
        StartSubMenu::Zone,
        StartSubMenu::Crafter,
        StartSubMenu::Fight,
    ] {
        let open = state.open_submenu == Some(menu);
        let progress = ctx.animate_bool_with_time(Id::new(("menu_slide", menu as u8)), open, 0.2);
        if progress > 0.0 {
            let raised_bottom = bottom + (120.0 - 206.0 * progress) * scale;
            draw_submenu(
                ctx,
                tex,
                assets,
                world,
                state,
                tool,
                actions,
                menu,
                left,
                raised_bottom,
                scale,
                open,
            );
        }
    }
    crate::terrain_vision::draw(ctx, tex, assets, &mut state.vision, world.terrain.size_y(), x, speed_left, scale);
    draw_speed_controls(ctx, tex, assets, world, actions, scale);
    if state.open_submenu == Some(StartSubMenu::Bulletins) {
        crate::ui_bulletins::draw_list(ctx, tex, assets, world, owner, toasts, state, actions);
    }
}

//固定位置的控件独占自己的矩形，允许贴齐窗口边缘。
fn area(id: impl std::hash::Hash, pos: Pos2) -> Area {
    Area::new(Id::new(id))
        .order(Order::Background)
        .fixed_pos(pos)
        .movable(false)
        .constrain(false)
        .fade_in(false)
}

//每个按钮水平各留两点外边距。
fn row_width(items: &[Item]) -> f32 {
    items.iter().map(|item| icon_size(item).x + 4.0).sum()
}

//提示位置按原版教程各子步骤的上下边距绘制。
fn tutorial_hint(ui: &egui::Ui, rect: Rect, command: Command) {
    let (title, description, margin) = match command {
        Command::Menu(StartSubMenu::Harvest) => ("打开“采集与挖掘”", "从附近的树木和植物中采集资源。", -250.0),
        Command::Tool(ToolMode::Harvest) => ("点击“采集资源”", "拖框选中几棵树，让居民前去砍伐。", -250.0),
        Command::Menu(StartSubMenu::Zone) => ("打开“分区”", "划分区域来安排镇上各块土地的用途。", -250.0),
        Command::Tool(ToolMode::Stockpile) => ("选择“仓储堆场”", "在平地上拖出一个矩形，居民会把物品存到这里。", -250.0),
        Command::Panel(ManagementPanel::Citizens) => ("打开“居民”", "在这里查看居民的属性并安排工作。", -250.0),
        Command::Menu(StartSubMenu::Crafter) => ("打开“工坊”", "在这里为各个职业的工匠安排制作订单。", -250.0),
        Command::Panel(ManagementPanel::Workshop(_)) => ("打开木匠工坊", "", -300.0),
        Command::Menu(StartSubMenu::Place) => ("打开“放置”", "把做好的物品摆放到镇上。", -300.0),
        Command::Panel(ManagementPanel::Furniture) => ("点击“放置家具”", "", -250.0),
        _ => return,
    };
    crate::ui_tutorial::highlight(ui, rect, title, description, margin);
}

//高亮随父菜单展开而移到子项，选中工具后直接让出地图。
fn tutorial_command(world: &GameWorld, state: &UiState, tool: ToolMode) -> Option<Command> {
    use sh_sim::tutorial::IntroTutorial::*;
    if state.show_esc_menu || state.show_settings_panel || state.active_bulletin_id.is_some()
        || state.promotion_citizen_id.is_some() { return None; }
    let (menu, command) = match crate::ui_tutorial::step(world) {
        Harvest { .. } if tool != ToolMode::Harvest => (StartSubMenu::Harvest, Command::Tool(ToolMode::Harvest)),
        Stockpile if tool != ToolMode::Stockpile => (StartSubMenu::Zone, Command::Tool(ToolMode::Stockpile)),
        Carpenter if !state.show_citizens_panel => return Some(Command::Panel(ManagementPanel::Citizens)),
        CraftBench if (!state.show_workshop_panel || state.workshop_job != sh_sim::JobId::Carpenter)
            && (!crate::ui_tutorial::bench_queued(world) || crate::ui_tutorial::bench_paused(world)) => {
            (StartSubMenu::Crafter, Command::Panel(ManagementPanel::Workshop(sh_sim::JobId::Carpenter)))
        }
        PlaceBench if (tool != ToolMode::PlaceFurniture || state.selected_furniture_uri.as_deref() != Some(world.tutorial_bench()))
            && !state.show_furniture_panel && !state.show_workshop_panel
            && !world.tutorial_bench_blueprint() && world.installation_stock(0, world.tutorial_bench()) > 0 => {
            (StartSubMenu::Place, Command::Panel(ManagementPanel::Furniture))
        }
        _ => return None,
    };
    Some(if state.open_submenu == Some(menu) { command } else { Command::Menu(menu) })
}

//面板和地图工具共用当前展开分类的高亮状态。
fn root_active(command: Command, state: &UiState, tool: ToolMode, world: &GameWorld) -> bool {
    match command {
        Command::Panel(ManagementPanel::Town) => state.show_town_panel,
        Command::Panel(ManagementPanel::Citizens) => state.show_citizens_panel,
        Command::Panel(ManagementPanel::Multiplayer) => state.show_mp_menu,
        Command::Panel(ManagementPanel::Party(i)) => state.show_party_editor && state.selected_party_idx == i,
        Command::Panel(ManagementPanel::Build) => {
            state.show_build_panel || tool.is_building_draft_tool() || tool == ToolMode::PlaceTemplate
        }
        Command::Menu(menu) => {
            state.open_submenu == Some(menu)
                || match menu {
                    StartSubMenu::Place => {
                        state.show_furniture_panel
                            || matches!(
                                tool,
                                ToolMode::Place | ToolMode::PlaceFurniture | ToolMode::BuildLadder
                            )
                    }
                    StartSubMenu::Harvest => matches!(
                        tool,
                        ToolMode::Harvest
                            | ToolMode::MineTunnel
                            | ToolMode::MineCustom
                            | ToolMode::ClearItem
                            | ToolMode::LootItem
                            | ToolMode::Cancel
                    ),
                    StartSubMenu::Zone => matches!(
                        tool,
                        ToolMode::Farm | ToolMode::Stockpile | ToolMode::ZoneTrapping | ToolMode::ZonePasture
                    ),
                    StartSubMenu::Crafter => state.show_workshop_panel,
                    StartSubMenu::Fight => {
                        world.town(world.viewer).town_alert
                            || state.show_party_editor
                            || matches!(tool, ToolMode::PartyDefend | ToolMode::PartyAttack | ToolMode::PartyMove)
                    }
                    StartSubMenu::Bulletins => state.open_submenu == Some(StartSubMenu::Bulletins),
                }
        }
        _ => false,
    }
}

//按钮与键盘共用管理面板和地图工具的状态切换。
pub(crate) fn activate(command: Command, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) {
    match command {
        Command::Panel(ManagementPanel::Party(idx)) => {
            // 对齐原版防卫底栏：点击小队徽章直接选中该战斗小队并唤出左下角战术战旗控制条
            state.activate_tool(tool, ToolMode::Select);
            state.selected_party_idx = idx;
            actions.select_target = Some(crate::ui::SelectedTarget::Party(idx));
            actions.submenu_select = true;
        }
        Command::Panel(panel) => {
            let opened = state.toggle_management(panel, tool);
            match panel {
                ManagementPanel::Citizens if opened => actions.play_jobs_open = true,
                ManagementPanel::Citizens => actions.play_jobs_close = true,
                ManagementPanel::Town if opened => actions.play_banner_grab = true,
                ManagementPanel::Furniture if opened => actions.submenu_select = true,
                ManagementPanel::Build if opened => {
                    if state.active_draft.is_empty() {
                        actions.refresh_saved_templates = true;
                    }
                    actions.opened_menu = true;
                }
                _ if opened => actions.opened_menu = true,
                _ => actions.closed_menu = true,
            }
        }
        Command::Menu(menu) => {
            let opened = state.toggle_command_menu(menu, tool);
            match (menu, opened) {
                (StartSubMenu::Bulletins, true) => actions.extra_sfx.push(crate::audio::SfxKind::BulletinPopup),
                (StartSubMenu::Bulletins, false) => actions.extra_sfx.push(crate::audio::SfxKind::BulletinPageUp),
                (StartSubMenu::Fight, true) => actions.extra_sfx.push(crate::audio::SfxKind::DefendOpen),
                (StartSubMenu::Fight, false) => actions.extra_sfx.push(crate::audio::SfxKind::DefendClose),
                (_, true) => actions.opened_menu = true,
                (_, false) => actions.closed_menu = true,
            }
        }
        Command::Tool(mode) => {
            state.activate_tool(tool, mode);
            actions.submenu_select = true;
        }
        Command::Alert => {
            actions.toggle_town_alert = true;
            state.open_submenu = None;
        }
    }
}

//展开的分类沿底栏左边缘升起，只有可见的菜单接收指令。
#[allow(clippy::too_many_arguments)]
fn draw_submenu(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    state: &mut UiState,
    tool: &mut ToolMode,
    actions: &mut UiActions,
    menu: StartSubMenu,
    left: f32,
    bottom: f32,
    scale: f32,
    open: bool,
) {
    let tutorial = if open { tutorial_command(world, state, *tool) } else { None };
    //工坊超过单行时使用按屏宽分列的滚动目录，保留原有工匠顺序与打开命令。
    if menu == StartSubMenu::Crafter && !assets.vanilla.jobs.extra_crafters.is_empty() {
        if open {
            let screen = ctx.screen_rect();
            let width = (screen.width() - 24.0).clamp(150.0, 768.0);
            let cols = (width / 174.0).floor().max(1.0) as usize;
            let jobs: Vec<_> = sh_sim::JobId::crafters(&world.resources)
                .filter_map(|job| Some((job, world.job_definition(world.viewer, job)?))).collect();
            let row_height = 44.0;
            let height = (jobs.len().div_ceil(cols) as f32 * row_height).min(screen.height() * 0.48);
            let x = left.min(screen.right() - width - 8.0).max(screen.left() + 6.0);
            area("workshop_catalog", egui::pos2(x, bottom - height - 46.0)).show(ctx, |ui| {
                Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(width - 20.0);
                    ui.strong(format!("工坊  ·  {}", jobs.len()));
                    let cell = ((width - 36.0) / cols as f32 - 8.0).max(90.0);
                    egui::ScrollArea::vertical().max_height(height).show_rows(ui, row_height - ui.spacing().item_spacing.y,
                        jobs.len().div_ceil(cols), |ui, rows| {
                        for row in rows {
                            ui.horizontal(|ui| {
                                for &(job, def) in jobs.iter().skip(row * cols).take(cols) {
                                    let icon = def.icon_path.as_deref().and_then(|p| tex.get_or_load_icon(ctx, assets, p));
                                    let button = if let Some(icon) = icon {
                                        egui::Button::image_and_text((icon.id(), Vec2::splat(28.0)), &def.display_name)
                                    } else { egui::Button::new(&def.display_name) };
                                    if ui.add_sized([cell, 39.0], button.truncate()).on_hover_text(&def.display_name).clicked() {
                                        activate(Command::Panel(ManagementPanel::Workshop(job)), state, tool, actions);
                                        actions.small_click = true;
                                        actions.clicked_ui = true;
                                    }
                                }
                            });
                        }
                    });
                });
            });
        }
        return;
    }
    let (title, items) = submenu(menu);
    let width = (row_width(items) + 6.0) * scale;
    let top = bottom - 98.0 * scale;
    let left = left
        .min(ctx.screen_rect().right() - width)
        .max(ctx.screen_rect().left());
    area(("submenu", menu as u8), egui::pos2(left, top))
        .interactable(open)
        .show(ctx, |ui| {
            let (all, _) = ui.allocate_exact_size(Vec2::new(width, bottom - top), Sense::hover());
            let body = Rect::from_min_max(all.min + Vec2::new(0.0, 18.0 * scale), all.max);
            ui.painter()
                .rect_filled(body, 0.0, Color32::from_black_alpha(102));
            paint_outlined_text(
                ui.painter(),
                all.min + Vec2::new(6.0 * scale, 0.0),
                Align2::LEFT_TOP,
                title,
                control_font(22.0 * scale),
                Color32::from_rgb(230, 196, 74),
                2.0 * scale,
            );
            let mut x = all.left() + 5.0 * scale;
            let has_shepherd = state.dev_god_mode
                || world.citizens.iter().any(|c| c.job == sh_sim::JobId::Shepherd);
            for item in items {
                let size = icon_size(item) * scale;
                let rect = Rect::from_min_size(egui::pos2(x, body.bottom() - size.y), size);
                let blocked_pasture = item.command == Command::Tool(ToolMode::ZonePasture) && !has_shepherd;
                let sub_active = match item.command {
                    Command::Alert => world.town(world.viewer).town_alert,
                    Command::Panel(ManagementPanel::Party(idx)) => {
                        state.show_party_editor && state.selected_party_idx == idx
                    }
                    _ => false,
                };
                let response =
                    command_button(ui, tex, assets, world, item, rect, sub_active, None, false);
                if tutorial == Some(item.command) { tutorial_hint(ui, rect, item.command); }
                if let Command::Panel(ManagementPanel::Party(idx)) = item.command {
                    let count = world.citizens.iter().filter(|c| c.owner == world.viewer && c.party == Some(idx)).count();
                    let has_flag = world
                        .town(world.viewer).parties
                        .get(idx as usize)
                        .is_some_and(|p| p.order != sh_sim::PartyOrder::None);
                    let badge = Rect::from_min_size(
                        egui::pos2(rect.right() - 22.0 * scale, rect.top() + 2.0 * scale),
                        Vec2::new(20.0 * scale, 18.0 * scale),
                    );
                    let col = world
                        .town(world.viewer).parties
                        .get(idx as usize)
                        .map_or(Color32::from_rgb(180, 60, 60), |p| {
                            Color32::from_rgb(p.color_rgb[0], p.color_rgb[1], p.color_rgb[2])
                        });
                    ui.painter().rect_filled(badge, 4.0, Color32::from_rgba_unmultiplied(18, 18, 22, 225));
                    ui.painter().rect_stroke(
                        badge,
                        4.0,
                        egui::Stroke::new(1.2_f32, if has_flag { Color32::from_rgb(255, 214, 72) } else { col }),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        badge.center(),
                        Align2::CENTER_CENTER,
                        count.to_string(),
                        egui::FontId::proportional(11.5 * scale),
                        Color32::WHITE,
                    );
                }
                if blocked_pasture {
                    ui.painter().rect_filled(rect, 4.0, Color32::from_black_alpha(135));
                    response.on_hover_text("需先任命至少 1 名牧羊人才能划定牧场");
                } else {
                    if open && response.clicked() {
                        activate(item.command, state, tool, actions);
                    }
                    if open && item.command == Command::Tool(ToolMode::MineCustom) {
                        response.context_menu(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut state.mine_custom_depth)
                                    .range(1..=8)
                                    .prefix("矿深 ")
                                    .suffix(" 层"),
                            );
                        });
                    }
                }
                x += size.x + 4.0 * scale;
            }
        });
}
