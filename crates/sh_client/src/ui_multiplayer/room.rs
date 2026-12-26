use super::*;
use crate::ui_game_skin::checkbox;
use crate::ui_hud::skin::fitted_caption;

//名单只放身份和连接信息，完整名称在悬停时显示。
fn players(ui: &mut Ui, world: &GameWorld, local: PlayerId, state: &mut UiState, actions: &mut UiActions) {
    for player in world.room_players() {
        let id = player.player_id;
        let selected = state.mp_selected_player == Some(id);
        let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 66.0), Sense::click());
        if selected && state.mp_reveal_selected {
            response.scroll_to_me(Some(egui::Align::Center));
            state.mp_reveal_selected = false;
        }
        if !ui.is_rect_visible(row) { continue; }
        let bg = if selected { Color32::from_rgb(105, 83, 48) }
            else if response.hovered() { Color32::from_rgb(75, 65, 53) }
            else { Color32::from_rgb(46, 40, 34) };
        let p = ui.painter();
        p.rect_filled(row, 3.0, bg);
        let [r, g, b] = player.color_rgb;
        p.rect_filled(row.with_max_x(row.left() + 7.0), 2.0, Color32::from_rgb(r, g, b));
        if selected { p.rect_stroke(row, 3.0, Stroke::new(1.5_f32, GOLD), egui::StrokeKind::Inside); }
        let split = row.right() - 160.0;
        let names = row.shrink2(vec2(18.0, 6.0)).with_max_x(split - 8.0);
        let status = row.shrink2(vec2(14.0, 6.0)).with_min_x(split);
        let who = if id == local { format!("{} {}", player.display_name, lang::tr("ui.multiplayer.you")) }
            else { player.display_name.clone() };
        fitted_caption(ui, names.with_max_y(row.center().y), Align2::LEFT_CENTER, &player.town_name, 18.0, 14.0, GOLD);
        fitted_caption(ui, names.with_min_y(row.center().y), Align2::LEFT_CENTER, &who, 15.0, 13.0, CREAM);
        let (label, color) = if player.online { (lang::tr("ui.multiplayer.online"), Color32::from_rgb(156, 228, 150)) }
            else { (lang::tr("ui.multiplayer.offline"), Color32::from_rgb(199, 166, 148)) };
        fitted_caption(ui, status.with_max_y(row.center().y), Align2::RIGHT_CENTER, label, 15.0, 13.0, color);
        let note = if player.is_host { lang::tr("ui.multiplayer.host").to_owned() }
            else if player.online { latency_text(player.rtt_ms) } else { String::new() };
        fitted_caption(ui, status.with_min_y(row.center().y), Align2::RIGHT_CENTER, &note, 14.0, 12.0, CREAM);
        if response.on_hover_text(format!("{} · {}", player.town_name, who)).clicked() {
            state.mp_selected_player = Some(id);
            actions.small_click = true;
        }
        ui.add_space(3.0);
    }
}

//右栏固定展示当前城镇，房主只对其他玩家显示管理按钮。
fn details(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    local: PlayerId, state: &mut UiState, actions: &mut UiActions) {
    let id = state.mp_selected_player.unwrap_or(local);
    let Some(player) = world.room_players().find(|pl| pl.player_id == id) else { return };
    ui.spacing_mut().item_spacing.y = 9.0;
    ui.label(RichText::new(&player.town_name).size(21.0).strong().color(GOLD));
    ui.label(RichText::new(&player.display_name).size(16.0).color(CREAM));
    ui.separator();
    let kingdom = world.kingdom_profile(id).map_or_else(|| player.kingdom().short_label(), |p| p.name.as_str());
    for (key, value) in [
        ("ui.mp.kingdom", kingdom.to_owned()),
        ("ui.mp.population", player.citizen_count.to_string()),
        ("ui.mp.worth", player.net_worth.to_string()),
        ("ui.mp.tier", player.town_tier.to_string()),
    ] {
        ui.horizontal(|ui| {
            ui.label(RichText::new(lang::tr(key)).color(CREAM));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(&value).size(16.0)).truncate()).on_hover_text(&value);
            });
        });
    }
    if id == local {
        ui.separator();
        ui.label(RichText::new(lang::tr("ui.mp.pick_player")).color(CREAM));
        return;
    }
    ui.add_space(6.0);
    let size = vec2(ui.available_width(), 43.0);
    if skin_button_variant(ui, tex, assets, lang::tr("ui.mp.trade_btn"), size, SkinButtonStyle::Green).clicked() {
        state.open_trade(id, None);
        state.show_mp_menu = false;
        actions.opened_menu = true;
    }
    if local != 0 { return; }
    let commands = if player.online {
        &[("ui.mp.kick_btn", HostPlayerAction::Disconnect, SkinButtonStyle::Warn)][..]
    } else {
        &[
            ("ui.mp.transfer_btn", HostPlayerAction::TransferCitizens, SkinButtonStyle::Metal),
            ("ui.mp.erase_btn", HostPlayerAction::EraseTown, SkinButtonStyle::Red),
        ][..]
    };
    for &(key, action, style) in commands {
        if skin_button_variant(ui, tex, assets, lang::tr(key), size, style).clicked() {
            actions.player_commands.push(PlayerCommand::HostManagePlayer { target_player: id, action });
            if !player.online { state.mp_selected_player = None; }
            actions.clicked_ui = true;
        }
    }
}

//联机设置单独占用弹窗，关闭后恢复之前选中的城镇。
fn settings(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, state: &mut UiState, actions: &mut UiActions) {
    let size = vec2(536.0, 358.0);
    let mut close = false;
    let dismissed = fitted_modal(ctx, "sh_mp_settings", size, |ui, _| {
        close = window_content(ui, tex, assets, lang::tr("ui.multiplayer.multiplayer_settings"), size, true, |ui, tex| {
            ui.spacing_mut().item_spacing.y = 16.0;
            let mut cfg = world.mp_settings.clone();
            checkbox(ui, tex, assets, lang::tr("ui.multiplayer.allow_remote_players_join"), &mut cfg.allow_remote_connections);
            ui.horizontal(|ui| {
                ui.label(lang::tr("ui.multiplayer.player_limit"));
                ui.spacing_mut().slider_width = 200.0;
                ui.add(egui::Slider::new(&mut cfg.max_players, 2..=sh_sim::MAX_MULTIPLAYER_PLAYERS));
            });
            checkbox(ui, tex, assets, lang::tr("ui.multiplayer.allow_all_players_change_speed"), &mut cfg.game_speed_anarchy);
            if cfg != world.mp_settings {
                actions.player_commands.push(PlayerCommand::UpdateMpSettings(cfg));
            }
            ui.add_space(14.0);
            ui.vertical_centered(|ui| {
                if skin_button_variant(ui, tex, assets, lang::tr("ui.multiplayer.done"), vec2(208.0, 46.0), SkinButtonStyle::Green).clicked() {
                    state.show_mp_settings = false;
                    actions.small_click = true;
                }
            });
        });
    });
    if dismissed || close {
        state.show_mp_settings = false;
        actions.closed_menu = true;
    }
}

//房间信息、可滚动名单和当前城镇操作分区显示。
#[allow(clippy::too_many_arguments)]
pub fn draw_original_multiplayer_menu(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
    world: &GameWorld, state: &mut UiState, local: PlayerId, port: Option<u16>, actions: &mut UiActions) {
    if !state.show_mp_menu { return; }
    if state.show_mp_settings && local == 0 {
        settings(ctx, tex, assets, world, state, actions);
        return;
    }
    if !world.room_players().any(|p| state.mp_selected_player == Some(p.player_id)) {
        state.mp_selected_player = Some(local);
    }
    let screen = ctx.screen_rect();
    let size = vec2((screen.width() - 36.0).clamp(872.0, 1020.0), (screen.height() - 48.0).clamp(552.0, 690.0));
    let title = format!("{} · {}", lang::tr("ui.mp.menu_title"), world.mp_settings.room_name);
    let mut close = false;
    let dismissed = fitted_modal(ctx, "sh_multiplayer_menu", size, |ui, _| {
        close = window_content(ui, tex, assets, &title, size, true, |ui, tex| {
            let body = ui.available_rect_before_wrap();
            let top = body.with_max_y(body.top() + 50.0);
            let info = top.with_max_x(if local == 0 { top.right() - 390.0 } else { top.right() });
            let speed = if world.mp_settings.game_speed_anarchy { lang::tr("ui.multiplayer.anyone_change_speed") }
                else { lang::tr("ui.multiplayer.host_controls_speed") };
            let online = lang::trf("ui.multiplayer.online_speed_control", &[format_args!("{}", world.online_player_count()),
                format_args!("{}", world.mp_settings.player_limit_label()), format_args!("{speed}")]);
            let count = lang::trf("ui.roster.party", &[format_args!("{}", world.mp_settings.starting_population)]);
            fitted_caption(ui, info.with_max_y(info.center().y), Align2::LEFT_CENTER, &online, 17.0, 13.0, GOLD);
            fitted_caption(ui, info.with_min_y(info.center().y), Align2::LEFT_CENTER,
                &format!("{}  ·  {count}", world.game_mode.label()), 15.0, 12.0, CREAM);
            if local == 0 {
                region(ui, top.with_min_x(top.right() - 380.0), |ui| {
                    ui.horizontal(|ui| {
                        let label = port.map_or_else(|| lang::tr("ui.multiplayer.open_direct_connection").to_owned(),
                            |p| lang::trf("ui.multiplayer.room_open_port", &[format_args!("{p}")]));
                        let style = if port.is_some() { SkinButtonStyle::Blue } else { SkinButtonStyle::Green };
                        if skin_button_variant(ui, tex, assets, &label, vec2(228.0, 46.0), style).clicked() {
                            actions.toggle_host_server = true;
                            actions.clicked_ui = true;
                        }
                        if skin_button_variant(ui, tex, assets, lang::tr("ui.mp.settings_btn"), vec2(136.0, 46.0), SkinButtonStyle::Metal).clicked() {
                            state.show_mp_settings = true;
                            actions.small_click = true;
                        }
                    });
                });
            }
            let mut main = body.with_min_y(top.bottom() + 12.0);
            if local == 0 && port.is_none() && let Some(error) = &state.mp_status_error {
                region(ui, main.with_max_y(main.top() + 44.0), |ui| {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                });
                main.min.y += 48.0;
            }
            let split = main.right() - 330.0;
            let list = main.with_max_x(split - 14.0);
            let town = main.with_min_x(split);
            paint_gui_well(ui.painter(), ctx, tex, assets, list);
            paint_gui_well(ui.painter(), ctx, tex, assets, town);
            sh_scrolling_child(ui, list.shrink(12.0), |ui| players(ui, world, local, state, actions));
            sh_scrolling_child(ui, town.shrink(18.0), |ui| details(ui, tex, assets, world, local, state, actions));
        });
    });
    if dismissed || close {
        state.show_mp_menu = false;
        actions.closed_menu = true;
    }
    if !state.show_mp_menu { state.show_mp_settings = false; }
}
