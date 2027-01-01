use sh_assets::i18n as lang;
mod command_button;
mod items;
mod widgets;

use command_button::{command_button, icon_size};
use egui::{Align2, Area, Color32, Context, Frame, Id, Order, Pos2, Rect, Sense, Vec2};
pub(crate) use items::Command;
use items::{Item, submenu};
use sh_assets::{AssetDatabase, ui::Panel};
use crate::ui_mods::panels;
use sh_mods::ModRuntime;
use sh_sim::GameWorld;

use crate::ui::{ManagementPanel, StartSubMenu, ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use crate::ui_shell_kit::paint_outlined_text;
use widgets::{SPEED_WIDTH, draw_speed_controls};

//展开子菜单和管理窗口都避开当前抬起的底栏按钮。
pub(crate) const DOCK_HEIGHT: f32 = 72.0;

//底栏为视图按钮和速度条留出独立位置，窄屏整排等比缩放，聊天入口仍在速度条上方。
fn measure_dock(screen: Rect, menu: &Panel) -> (f32, f32, f32) {
    let root = menu.widgets.iter().map(|w| w.menu_width() + menu.gap()).sum::<f32>();
    let reserve = 500.0 + 8.0;
    let gap = 12.0;
    let right = crate::terrain_vision::DOCK_WIDTH + 2.0 * gap + SPEED_WIDTH;
    let scale = (screen.width() / (reserve + root + right)).min(1.0);
    let left = (screen.center().x + (26.5 - root * 0.5) * scale)
        .max(screen.left() + reserve * scale)
        .min(screen.right() - (root + right) * scale);
    let vision_left = (screen.right() - (300.0 + crate::terrain_vision::DOCK_WIDTH) * scale)
        .max(left + (root + gap) * scale);
    (left, vision_left, scale)
}

//底栏每帧只计算一次，其他窗口共享同一组坐标。未进入城镇时没有底栏。
pub(crate) fn dock_geometry(ctx: &Context) -> (f32, f32, f32) {
    ctx.data(|d| d.get_temp(Id::new("town_dock_geometry"))).unwrap_or_default()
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
    settings: &crate::settings::GameSettings,
    phase_ms: [f32; 4],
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
            //选中单位时，详情面板下方仍有 13 点留白。
            ui.painter().text(
                rect.left_bottom() + egui::vec2(10.0, -1.0), Align2::LEFT_BOTTOM,
                concat!("v", env!("CARGO_PKG_VERSION")), crate::ui_game_skin::drawing_font(11.0),
                Color32::from_rgb(206, 195, 172),
            );
        });

    let screen = ctx.screen_rect();
    let root = &assets.ui.panels["stonehearth:ui:menu:root"];
    panels::visible(assets, root, 0, actions);
    let (left, vision_left, scale) = measure_dock(screen, root);
    ctx.data_mut(|d| d.insert_temp(Id::new("town_dock_geometry"), (left, vision_left, scale)));
    let bottom = screen.bottom() - scale;
    let toasts = scripts.toasts_snapshot();
    let mut bulletin_total = toasts.len();
    let mut assignments = 0;
    for b in world.bulletins.iter().filter(|b| b.visible_for(owner)) {
        if b.is_assignment() { assignments += 1; } else { bulletin_total += 1; }
    }
    let mut x = left + 0.5 * root.gap() * scale;
    for widget in &root.widgets {
        let mut item = Item::from_widget(widget);
        item.key = menu_key(settings, item.command);
        let item = &item;
        let active = root_active(item.command, state, *tool, world) || state.mod_windows.contains(&widget.open);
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
            Command::Panel(ManagementPanel::Citizens) => Some(world.immigration_capacity(owner).0),
            Command::Panel(ManagementPanel::Multiplayer) if world.players.len() > 1 => Some(world.online_player_count()),
            Command::Menu(StartSubMenu::Bulletins) if bulletin_total > 0 => Some(bulletin_total),
            Command::Menu(StartSubMenu::Assignments) if assignments > 0 => Some(assignments),
            _ => None,
        };
        area(("root", &widget.id), origin).show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let response = command_button(ui, tex, assets, world, item, rect, arrow, badge, true);
            if tutorial == Some(item.command) { tutorial_hint(ui, rect, item.command); }
            if response.clicked() {
                panels::click(assets, world, root, widget, 0, actions);
                activate(item.command, state, tool, actions);
            }
        });
        x += size.x + root.gap() * scale;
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
            draw_submenu(
                ctx,
                tex,
                assets,
                settings,
                world,
                state,
                tool,
                actions,
                menu,
                left,
                bottom,
                scale,
                progress,
                open,
            );
        }
    }
    let keys = settings.binding_text(crate::settings::hotkeys::WALK);
    let tip = lang::trf("client.walk.tip", &[format_args!("{}", keys.as_deref().unwrap_or(lang::tr("client.settings.unbound")))]);
    actions.enter_walk = crate::terrain_vision::draw(ctx, tex, assets, &mut state.vision, world.terrain.size_y(), vision_left, scale, &tip, settings);
    draw_speed_controls(ctx, tex, assets, world, actions, scale, settings, phase_ms);
    if matches!(state.open_submenu, Some(StartSubMenu::Bulletins | StartSubMenu::Assignments)) {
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

//底栏和二级菜单都显示当前键位，清空后不再显示旧键帽。
fn menu_key(settings: &crate::settings::GameSettings, command: Command) -> &str {
    use crate::settings::hotkeys::{Command as Key, GLOBAL, MAP};
    let key = match command {
        Command::Panel(panel) => Key::Panel(panel),
        Command::Tool(ToolMode::PackFurniture) => Key::PackSelected,
        Command::Tool(tool) => Key::Map(tool),
        Command::Menu(menu) => Key::Menu(menu),
        Command::Extension | Command::Fence => return "",
        Command::Alert => Key::Alert,
    };
    GLOBAL.iter().chain(MAP).find(|r| r.3 == key).map_or("", |&r| settings.key_label(r))
}

//提示位置按教程各子步骤的上下边距绘制。
fn tutorial_hint(ui: &egui::Ui, rect: Rect, command: Command) {
    let (title, description, margin) = match command {
        Command::Menu(StartSubMenu::Harvest) => (lang::tr("ui.menu.open_harvest_mine"), lang::tr("ui.menu.gather_resources_nearby_trees_plants"), -250.0),
        Command::Tool(ToolMode::Harvest) => (lang::tr("ui.menu.click_harvest_resources"), lang::tr("ui.menu.drag_box_around_few_trees"), -250.0),
        Command::Menu(StartSubMenu::Zone) => (lang::tr("ui.menu.open_zones"), lang::tr("ui.menu.mark_out_zones_give_each"), -250.0),
        Command::Tool(ToolMode::Stockpile) => (lang::tr("ui.menu.choose_stockpile"), lang::tr("ui.menu.drag_rectangle_flat_ground_hearthlings"), -250.0),
        Command::Panel(ManagementPanel::Citizens) => (lang::tr("ui.menu.open_hearthlings"), lang::tr("ui.menu.check_hearthlings_attributes_assign_work"), -250.0),
        Command::Menu(StartSubMenu::Crafter) => (lang::tr("ui.menu.open_workshops"), lang::tr("ui.menu.queue_crafting_orders_each_profession"), -250.0),
        Command::Panel(ManagementPanel::Workshop(_)) => (lang::tr("ui.menu.open_carpenter_workshop"), "", -300.0),
        Command::Menu(StartSubMenu::Place) => (lang::tr("ui.menu.open_place"), lang::tr("ui.menu.put_crafted_items_town"), -300.0),
        Command::Panel(ManagementPanel::Furniture) => (lang::tr("ui.menu.click_place_furniture"), "", -250.0),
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
        Command::Panel(ManagementPanel::Compendium) => state.compendium.open,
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
                                ToolMode::PlaceFurniture | ToolMode::PackFurniture | ToolMode::BuildLadder
                            )
                    }
                    StartSubMenu::Harvest => matches!(
                        tool,
                        ToolMode::Harvest
                            | ToolMode::Uproot
                            | ToolMode::Forage
                            | ToolMode::Hunt
                            | ToolMode::MineTunnel
                            | ToolMode::MineCustom
                            | ToolMode::ClearItem
                            | ToolMode::LootItem
                            | ToolMode::Cancel
                    ),
                    StartSubMenu::Zone => matches!(
                        tool,
                        ToolMode::Farm | ToolMode::Stockpile | ToolMode::ZoneTrapping | ToolMode::ZonePasture | ToolMode::LayGrass
                    ),
                    StartSubMenu::Crafter => state.show_workshop_panel,
                    StartSubMenu::Fight => {
                        world.town(world.viewer).town_alert
                            || state.show_party_editor
                            || matches!(tool, ToolMode::PartyDefend | ToolMode::PartyAttack | ToolMode::PartyMove)
                    }
                    StartSubMenu::Bulletins | StartSubMenu::Assignments => false,
                }
        }
        _ => false,
    }
}

//按钮与键盘共用管理面板和地图工具的状态切换。
pub(crate) fn activate(command: Command, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) {
    match command {
        Command::Extension => state.open_submenu = None,
        Command::Fence => {
            state.activate_tool(tool, ToolMode::Select);
            state.show_furniture_panel = true;
            state.editing_fence = true;
            state.furniture_search.clear();
            actions.clear_selection = true;
            actions.submenu_select = true;
        }
        Command::Panel(ManagementPanel::Party(idx)) => {
            //点击徽章选中小队，并在左下角显示战旗指令。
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
    settings: &crate::settings::GameSettings,
    world: &GameWorld,
    state: &mut UiState,
    tool: &mut ToolMode,
    actions: &mut UiActions,
    menu: StartSubMenu,
    left: f32,
    bottom: f32,
    scale: f32,
    progress: f32,
    open: bool,
) {
    let tutorial = if open { tutorial_command(world, state, *tool) } else { None };
    let (id, title) = submenu(menu);
    let panel = &assets.ui.panels[id];
    if open { panels::visible(assets, panel, 0, actions); }
    let gathering = world.resources.activities.gathering.as_ref();
    let items = panel.widgets.iter().map(Item::from_widget)
        .filter(|item| gathering.is_some() || item.command != Command::Tool(ToolMode::Forage))
        .filter(|item| item.command != Command::Tool(ToolMode::Hunt) || world.can_mark_hunts(world.viewer));
    //保留底排按钮顺序，兼任工匠和扩展职业从底栏左侧向上续排。
    let workshops = (menu == StartSubMenu::Crafter).then(|| tex.extra_workshops.clone());
    let extra = workshops.iter().flat_map(|entries| entries.iter()).filter_map(|(job, icon)| {
        let def = world.job_definition(world.viewer, *job)?;
        Some(Item {
            image: icon.as_deref().or(def.icon_path.as_deref()).unwrap_or_else(|| job.icon_path()),
            widget: None,
            key: "",
            command: Command::Panel(ManagementPanel::Workshop(*job)),
            job: Some(*job),
        })
    });
    let columns = items.clone().count();
    if columns == 0 { return; }
    let spacing = panel.gap();
    let row_step = (60.0 + spacing) * scale;
    let extra_height = extra.clone().count().div_ceil(columns) as f32 * row_step;
    let row_width = items.clone().map(|item| icon_size(&item).x + spacing).sum::<f32>();
    let extra_width = extra.clone().count().min(columns) as f32 * (60.0 + spacing);
    let logical_width = row_width.max(extra_width) + 6.0;
    let width = (logical_width * scale).min(ctx.screen_rect().width());
    let scale = width / logical_width;
    //收起时整组滑出屏幕，最下面一排展开后始终贴着主栏。
    let bottom = bottom + (120.0 * scale + extra_height) * (1.0 - progress) - DOCK_HEIGHT * scale * progress;
    let top = bottom - 84.0 * scale - extra_height;
    let left = left
        .min(ctx.screen_rect().right() - width)
        .max(ctx.screen_rect().left());
    area(("submenu", menu as u8), egui::pos2(left, top))
        .interactable(open)
        .show(ctx, |ui| {
            let (all, _) = ui.allocate_exact_size(Vec2::new(width, bottom - top), Sense::hover());
            let body = Rect::from_min_max(all.min + Vec2::new(0.0, 18.0 * scale), all.max);
            ui.painter()
                .rect_filled(body, 0.0, panel.style.background.map_or(Color32::from_black_alpha(102), panels::color));
            if let Some(rgb) = panel.style.border {
                ui.painter().rect_stroke(body, 0.0, (2.0, panels::color(rgb)), egui::StrokeKind::Inside);
            }
            paint_outlined_text(
                ui.painter(),
                all.min + Vec2::new(6.0 * scale, 0.0),
                Align2::LEFT_TOP,
                title,
                control_font((panel.style.font_size.unwrap_or(18.0) * scale).max(12.0)),
                panel.style.text_color.map_or(Color32::from_rgb(230, 196, 74), panels::color),
                2.0 * scale,
            );
            let mut x = all.left() + 5.0 * scale;
            let has_shepherd = state.dev_god_mode
                || world.citizens.iter().any(|c| c.job == sh_sim::JobId::Shepherd);
            let mut row_bottom = body.bottom();
            for (i, mut item) in items.chain(extra).enumerate() {
                item.key = menu_key(settings, item.command);
                if item.command == Command::Tool(ToolMode::Forage) && item.image.is_empty() {
                    item.image = &gathering.unwrap().icon;
                } else if item.command == Command::Tool(ToolMode::Hunt) && item.image.is_empty() {
                    item.image = "stonehearth_ace/ui/game/start_menu/images/box_hunt_cmd.png";
                }
                if i > 0 && i % columns == 0 {
                    x = all.left() + 5.0 * scale;
                    row_bottom -= row_step;
                }
                let size = icon_size(&item) * scale;
                let rect = Rect::from_min_size(egui::pos2(x, row_bottom - size.y), size);
                let blocked_pasture = item.command == Command::Tool(ToolMode::ZonePasture) && !has_shepherd;
                let sub_active = match item.command {
                    Command::Alert => world.town(world.viewer).town_alert,
                    Command::Panel(ManagementPanel::Party(idx)) => {
                        state.show_party_editor && state.selected_party_idx == idx
                    }
                    _ => false,
                };
                let response =
                    command_button(ui, tex, assets, world, &item, rect, sub_active, None, false);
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
                    response.on_hover_text(lang::tr("ui.menu.appoint_shepherd_before_designating_pasture"));
                } else {
                    if open && response.clicked() {
                        if let Some(w) = item.widget { panels::click(assets, world, panel, w, 0, actions); }
                        activate(item.command, state, tool, actions);
                    }
                    if open && item.command == Command::Tool(ToolMode::Hunt) {
                        response.clone().on_hover_text(lang::tr("ui.menu.hunt_hint"));
                    }
                    if open && item.command == Command::Tool(ToolMode::MineCustom) {
                        response.context_menu(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut state.mine_custom_depth)
                                    .range(1..=8)
                                    .prefix(lang::tr("ui.menu.depth"))
                                    .suffix(lang::tr("ui.menu.layers")),
                            );
                        });
                    }
                }
                x += size.x + spacing * scale;
            }
        });
}
