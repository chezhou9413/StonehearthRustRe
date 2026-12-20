use sh_assets::i18n as lang;
mod exchange;
pub(crate) use exchange::{TradeUi, draw_player_trade_window};

use egui::{Align2, Color32, Context, FontId, Order, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use sh_assets::AssetDatabase;
use sh_assets::i18n::t;
use sh_assets::palette::Season;
use sh_sim::{
    ConnectionState, EmbarkConfig, GameModeKind, GameWorld, HostPlayerAction, KingdomKind,
    LoadoutKind, PlayerCommand, PlayerId,
};

use crate::ui::{ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{WindowPosition, fitted_area, fitted_modal};
use crate::ui_shell_kit::{
    paint_gui_title, paint_gui_well, paint_gui_window, paint_outlined_text, sh_clipped_child,
    sh_close_button, sh_flat_button, sh_green_button, sh_scrolling_child,
};

//房间列表和客机状态栏共用房主测得的往返时间。
fn latency_text(ms: u16) -> String {
    if ms == 0 { lang::tr("ui.multiplayer.measuring_latency").into() } else { lang::trf("ui.multiplayer.ping_ms", &[format_args!("{ms}")]) }
}

//客城选址时地图保持活动，物资包和名册由服务端核定。
pub fn draw_guest_landing(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
                          owner: PlayerId, party: &mut EmbarkConfig, steps: &mut i32, actions: &mut UiActions) {
    let Some(player) = world.players.iter().find(|p| p.player_id == owner) else { return };
    let packs = assets.resources.vanilla.as_ref()
        .map(|v| v.ecology.loadouts_by_kingdom[player.kingdom_idx as usize].as_slice()).unwrap_or_default();
    fitted_area(ctx, "guest_landing", Vec2::new(372.0, 476.0),
        WindowPosition::TitleDrag(Pos2::new(18.0, 68.0)), |ui, rect| {
            paint_gui_window(ui.painter(), ctx, tex, assets, rect, 1.0);
            let head = Rect::from_min_size(rect.min + Vec2::new(12.0, 8.0), Vec2::new(rect.width() - 24.0, 40.0));
            paint_gui_title(ui.painter(), ctx, tex, assets, head, &lang::trf("ui.multiplayer.choose_site", &[format_args!("{}", player.town_name)]), 18.0, 1.0);
            let area = Rect::from_min_max(rect.min + Vec2::new(20.0, 60.0), rect.max - Vec2::splat(20.0));
            sh_scrolling_child(ui, area, |ui| {
                ui.label(RichText::new(lang::tr("ui.multiplayer.left_click_blue_tile_settle")).size(15.0));
                ui.horizontal(|ui| crate::ui_tutorial::camp_rotation(ui, steps, actions));
                ui.separator();
                ui.horizontal(|ui| {
                    ui.strong(party.kingdom_name(&assets.vanilla));
                    ui.label(world.game_mode.label());
                    if ui.small_button(lang::tr("ui.multiplayer.edit_party")).clicked() {
                        actions.goto_roster = true;
                        actions.small_click = true;
                    }
                });
                egui::Grid::new("guest_settlers").num_columns(4).striped(true).show(ui, |ui| {
                    for title in [lang::tr("ui.multiplayer.settler"), lang::tr("ui.multiplayer.mind"), lang::tr("ui.multiplayer.body"), lang::tr("ui.multiplayer.spirit")] { ui.label(RichText::new(title).size(14.0)); }
                    ui.end_row();
                    for member in &party.roster {
                        let traits = crate::ui_character_sheet::trait_rows(&member.traits, &member.extra_traits, assets)
                            .map(|t| t.0).collect::<Vec<_>>().join(lang::tr("ui.common.list_separator"));
                        ui.add(egui::Label::new(RichText::new(&member.name).size(14.0)).truncate())
                            .on_hover_text(format!("{}\n{traits}", member.name));
                        for stat in [member.mind, member.body, member.spirit] { ui.label(stat.to_string()); }
                        ui.end_row();
                    }
                });
                ui.separator();
                ui.strong(lang::tr("ui.multiplayer.commencement_material"));
                if packs.is_empty() { ui.label(party.loadout.label()); }
                for pack in packs {
                    if ui.selectable_label(party.loadout_key == pack.key, RichText::new(&pack.display_name).size(15.0))
                        .on_hover_text(&pack.description).clicked() {
                        party.set_loadout(&pack.key);
                        actions.small_click = true;
                    }
                }
                ui.separator();
                ui.label(lang::tr("ui.multiplayer.after_settling_letter_will_invite"));
            });
        });
}

//允许直接粘贴穿透地址。裸 IPv6 保留完整地址，带端口的 IPv6 使用方括号。
fn split_join_address(state: &mut UiState) {
    let addr = state.mp_join_addr.trim();
    if let Some((host, port)) = addr.rsplit_once([':', '：'])
        && (!host.contains(':') || host.ends_with(']'))
    {
        state.mp_join_port = port.trim().to_owned();
        state.mp_join_addr = host.trim().to_owned();
    }
}

//标题界面的开房和加入服务器弹窗。
pub fn draw_title_multiplayer_modal(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    ui_state: &mut UiState,
    settings: &mut crate::settings::GameSettings,
    embark: &mut EmbarkConfig,
    remote: Option<ConnectionState>,
    actions: &mut UiActions,
) {
    if !ui_state.show_mp_join_modal {
        return;
    }
    let size = if ui_state.mp_modal_tab == 0 { Vec2::new(660.0, 520.0) } else { Vec2::new(720.0, 692.0) };
    let dismiss = fitted_modal(ctx, "sh_title_mp_modal", size, |ui, win_r| {
            paint_gui_window(ui.painter(), ctx, tex, assets, win_r, 1.0);
            paint_gui_title(
                ui.painter(),
                ctx,
                tex,
                assets,
                Rect::from_min_size(win_r.min + Vec2::new(14.0, 8.0), Vec2::new(win_r.width() - 28.0, 38.0)),
                &t("ui.mp.modal_title"),
                17.0,
                1.0,
            );
            let close_r = Rect::from_min_size(Pos2::new(win_r.right() - 42.0, win_r.top() + 12.0), Vec2::splat(26.0));
            if sh_close_button(ui, ctx, tex, assets, close_r) {
                ui_state.show_mp_join_modal = false;
                actions.closed_menu = true;
            }

            //切换加入和创建房间。
            let tab_y = win_r.top() + 56.0;
            for (idx, key) in [(0u8, "ui.mp.tab_join"), (1u8, "ui.mp.tab_host")] {
                let tr = Rect::from_min_size(Pos2::new(win_r.left() + 20.0 + idx as f32 * 210.0, tab_y), Vec2::new(200.0, 32.0));
                if sh_flat_button(ui, ctx, tex, assets, tr, &t(key), 14.0, 0.85, true).clicked() {
                    ui_state.mp_modal_tab = idx;
                    actions.small_click = true;
                }
            }

            let body_r = Rect::from_min_max(Pos2::new(win_r.left() + 20.0, tab_y + 42.0), Pos2::new(win_r.right() - 20.0, win_r.bottom() - 20.0));
            paint_gui_well(ui.painter(), ctx, tex, assets, body_r);

            sh_scrolling_child(ui, body_r.shrink(14.0), |ui| {
                if ui_state.mp_modal_tab == 0 {
                    let pending = ui_state.mp_pending.is_some() || remote.is_some();
                    if pending { ui.disable(); }
                    ui.label(
                        RichText::new(lang::tr("ui.multiplayer.enter_domain_ip_port_paste"))
                            .size(13.0)
                            .color(Color32::from_rgb(220, 212, 192)),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t("ui.mp.server_addr")).size(14.0).color(Color32::WHITE));
                        if ui.add(egui::TextEdit::singleline(&mut ui_state.mp_join_addr)
                            .hint_text("play.example.com").desired_width(290.0)).lost_focus() {
                            split_join_address(ui_state);
                        }
                        ui.label(RichText::new(lang::tr("ui.multiplayer.port")).size(14.0).color(Color32::WHITE));
                        ui.add(egui::TextEdit::singleline(&mut ui_state.mp_join_port).desired_width(74.0));
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t("ui.mp.player_name")).size(14.0).color(Color32::WHITE));
                        actions.save_settings |= ui.add(egui::TextEdit::singleline(&mut settings.mp_player_name).desired_width(220.0)).lost_focus();
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t("ui.mp.town_name")).size(14.0).color(Color32::WHITE));
                        actions.save_settings |= ui.add(egui::TextEdit::singleline(&mut settings.mp_town_name).desired_width(220.0)).lost_focus();
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(t("ui.mp.kingdom")).size(14.0).color(Color32::WHITE));
                        for (i, name) in KingdomKind::choices(&assets.vanilla).enumerate() {
                            if ui.selectable_label(ui_state.mp_join_kingdom == i as u8, name).clicked() {
                                ui_state.mp_join_kingdom = i as u8;
                                actions.small_click = true;
                            }
                        }
                    });
                    ui.add_space(16.0);
                    let btn_r = ui.allocate_exact_size(Vec2::new(220.0, 42.0), Sense::hover()).0;
                    let caption = match remote {
                        Some(ConnectionState::Connecting) => lang::tr("ui.multiplayer.waiting_host").to_owned(),
                        Some(ConnectionState::Connected) => lang::tr("ui.multiplayer.receiving_map").to_owned(),
                        _ if pending => lang::tr("ui.multiplayer.connecting").to_owned(),
                        _ => t("ui.mp.connect_btn").to_string(),
                    };
                    if sh_green_button(ui, ctx, tex, assets, btn_r, &caption, 15.0, 0.88).clicked() {
                        split_join_address(ui_state);
                        match sh_net::client::PendingConnection::start(&ui_state.mp_join_addr, &ui_state.mp_join_port) {
                            Ok(request) => {
                                ui_state.mp_pending = Some(request);
                                ui_state.mp_status_error = None;
                            }
                            Err(error) => ui_state.mp_status_error = Some(error),
                        }
                        actions.clicked_ui = true;
                    }
                    if let Some(err) = &ui_state.mp_status_error {
                        ui.add_space(10.0);
                        ui.label(RichText::new(err).size(13.0).color(Color32::from_rgb(255, 118, 108)));
                    }
                } else {
                    ui.label(
                        RichText::new(lang::tr("ui.multiplayer.friends_join_domain_ip_address"))
                            .size(13.0)
                            .color(Color32::from_rgb(220, 212, 192)),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t("ui.mp.room_name")).size(14.0).color(Color32::WHITE));
                        actions.save_settings |= ui.add(egui::TextEdit::singleline(&mut settings.mp_host_room_name).desired_width(202.0)).lost_focus();
                        ui.label(lang::tr("ui.multiplayer.host_nickname"));
                        actions.save_settings |= ui.add(egui::TextEdit::singleline(&mut settings.mp_host_name).desired_width(172.0).char_limit(24)).lost_focus();
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(t("ui.mp.port")).size(14.0).color(Color32::WHITE));
                        ui.add(egui::DragValue::new(&mut ui_state.mp_host_port).range(1024..=65535));
                        ui.add_space(14.0);
                        ui.label(RichText::new(t("ui.mp.max_players")).size(14.0).color(Color32::WHITE));
                        ui.add(egui::Slider::new(&mut ui_state.mp_host_max_players, 2..=8));
                    });
                    ui.add_space(6.0);
                    ui.checkbox(&mut ui_state.mp_host_anarchy, t("ui.mp.speed_anarchy"));
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);
                    ui.label(RichText::new(lang::trf("ui.multiplayer.difficulty_all_players", &[format_args!("{}", embark.game_mode.label())]))
                        .size(15.0).color(Color32::from_rgb(255, 222, 148)));
                    let width = (ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0;
                    ui.horizontal_top(|ui| {
                        for mode in GameModeKind::ALL {
                            let card = Rect::from_min_size(ui.cursor().min, Vec2::new(width, 168.0));
                            if crate::ui_shell::draw_story_picker_card(ui, ctx, tex, assets, card, 1.0,
                                mode.card_image(), mode.label(), mode.description()) {
                                embark.game_mode = mode;
                                actions.small_click = true;
                            }
                            if mode == embark.game_mode {
                                ui.painter().rect_stroke(card, 3.0, Stroke::new(2.0_f32, Color32::from_rgb(255, 192, 0)),
                                    egui::StrokeKind::Inside);
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(lang::tr("ui.multiplayer.host_kingdom")).size(14.0).color(Color32::WHITE));
                        for (slot, name) in KingdomKind::choices(&assets.vanilla).enumerate() {
                            if ui.selectable_label(embark.kingdom_slot() == slot, name).clicked()
                                && embark.kingdom_slot() != slot {
                                embark.select_kingdom(slot, &assets.vanilla, false);
                                actions.small_click = true;
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(lang::tr("ui.multiplayer.biome")).size(14.0).color(Color32::WHITE));
                        for b in assets.resources.biomes.iter().map(|b| b.kind) {
                            if ui.selectable_label(embark.biome == b, assets.resources.biome_label(b)).clicked() {
                                embark.select_biome(b);
                                embark.starting_season = assets
                                    .resources
                                    .vanilla
                                    .as_ref()
                                    .map(|v| v.ecology.biome(b).default_starting_season)
                                    .unwrap_or_else(|| b.default_season());
                                actions.small_click = true;
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(lang::tr("ui.multiplayer.starting_season")).size(14.0).color(Color32::WHITE));
                        for seas in Season::ALL {
                            let lbl = lang::trf("ui.multiplayer.days", &[format_args!("{}", seas.label()),
                                format_args!("{}", assets.vanilla.ecology.biome(embark.biome).season_config(seas).duration_days)]);
                            if ui.selectable_label(embark.starting_season == seas, lbl).clicked() {
                                embark.starting_season = seas;
                                actions.small_click = true;
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(lang::tr("ui.multiplayer.starting_supplies")).size(14.0).color(Color32::WHITE));
                        let kidx = KingdomKind::ALL.iter().position(|&k| k == embark.kingdom).unwrap_or(0);
                        let packs = assets
                            .resources
                            .vanilla
                            .as_ref()
                            .map(|v| v.ecology.loadouts_by_kingdom[kidx].as_slice())
                            .unwrap_or(&[]);
                        if !packs.is_empty() {
                            for pk in packs {
                                if ui.selectable_label(embark.loadout_key == pk.key, &pk.display_name).clicked() {
                                    embark.set_loadout(&pk.key);
                                    actions.small_click = true;
                                }
                            }
                        } else {
                            for lo in LoadoutKind::ALL {
                                if ui.selectable_label(embark.loadout == lo, lo.label()).clicked() {
                                    embark.set_loadout(lo.key());
                                    actions.small_click = true;
                                }
                            }
                        }
                    });
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let btn_r = ui.allocate_exact_size(Vec2::new(220.0, 42.0), Sense::hover()).0;
                        if sh_green_button(ui, ctx, tex, assets, btn_r, lang::tr("ui.multiplayer.choose_party_host"), 15.0, 0.88).clicked() {
                            actions.start_host_multiplayer = true;
                            ui_state.show_mp_join_modal = false;
                            actions.clicked_ui = true;
                        }
                        ui.add_space(12.0);
                        let story_r = ui.allocate_exact_size(Vec2::new(240.0, 42.0), Sense::hover()).0;
                        if sh_flat_button(ui, ctx, tex, assets, story_r, lang::tr("ui.multiplayer.customize_host"), 15.0, 0.88, true).clicked() {
                            actions.start_host_story = true;
                            ui_state.show_mp_join_modal = false;
                            actions.clicked_ui = true;
                        }
                    });
                }
            });
        });
    if dismiss {
        ui_state.show_mp_join_modal = false;
        actions.closed_menu = true;
    }
    if !ui_state.show_mp_join_modal || ui_state.mp_modal_tab != 0 {
        ui_state.mp_pending = None;
    } else if ui_state.mp_pending.as_ref().is_some_and(|request| request.ready()) {
        actions.connect_remote_server = Some((
            ui_state.mp_pending.take().unwrap(),
            settings.mp_player_name.trim().to_owned(),
            settings.mp_town_name.trim().to_owned(),
            ui_state.mp_join_kingdom,
        ));
    }
}

//绘制联机状态和聊天入口，返回其余顶部控件可以使用的起始高度。
pub fn draw_multiplayer_hud_badges(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    ui_state: &mut UiState,
    host_listening_port: Option<u16>,
    remote_state: Option<(ConnectionState, &str, u16)>,
    mut top: f32,
    actions: &mut UiActions,
) -> f32 {
    let screen = ctx.screen_rect();

    //房主和客机共用一行，避开开发者栏和时钟。
    let status_text = if let Some(port) = host_listening_port {
        let online = world.players.iter().filter(|p| p.online).count();
        Some(lang::trf("ui.multiplayer.hosting_port_online_click_manage", &[format_args!("{port}"),
                format_args!("{online}"),
                format_args!("{}", world.mp_settings.max_players)]))
    } else if let Some((st, addr, rtt)) = remote_state {
        match st {
            ConnectionState::Connected => Some(lang::trf("ui.multiplayer.connected", &[format_args!("{addr}"), format_args!("{}", latency_text(rtt))])),
            ConnectionState::Connecting => Some(lang::trf("ui.multiplayer.connecting_online_server", &[format_args!("{addr}")])),
            ConnectionState::Disconnected => Some(lang::tr("ui.multiplayer.disconnected").to_string()),
        }
    } else {
        None
    };

    if let Some(txt) = status_text {
        let width = (screen.width() - 144.0).clamp(1.0, 430.0);
        let x = (screen.center().x - width * 0.5).min(screen.right() - 136.0 - width);
        let bar_r = Rect::from_min_size(Pos2::new(x, screen.top() + top + 6.0), Vec2::new(width, 28.0));
        top = bar_r.bottom() - screen.top() + 4.0;
        egui::Area::new(egui::Id::new("sh_mp_status_text"))
            .order(Order::Background)
            .fixed_pos(bar_r.min).constrain(false).fade_in(false)
            .show(ctx, |ui| {
                let resp = ui.allocate_rect(bar_r, Sense::click()).on_hover_text(&txt);
                paint_gui_window(ui.painter(), ctx, tex, assets, bar_r, 0.72);
                paint_outlined_text(
                    &ui.painter().with_clip_rect(bar_r.shrink(3.0)),
                    bar_r.center(),
                    Align2::CENTER_CENTER,
                    &txt,
                    FontId::proportional(12.5),
                    Color32::from_rgb(168, 240, 178),
                    1.0,
                );
                if resp.clicked() {
                    ui_state.show_mp_menu = !ui_state.show_mp_menu;
                    actions.small_click = true;
                }
            });
    }

    //聊天按钮和未读标记固定在速度栏上方。
    let chat_btn_r = Rect::from_min_size(Pos2::new(screen.right() - 60.0, screen.bottom() - 96.0), Vec2::splat(44.0));
    egui::Area::new(egui::Id::new("sh_chat_dock_btn"))
        .order(Order::Background)
        .fixed_pos(chat_btn_r.min)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(chat_btn_r, Sense::click());
            let p = ui.painter();
            p.rect_filled(chat_btn_r, 6.0, Color32::from_rgba_unmultiplied(36, 32, 28, 224));
            p.rect_stroke(
                chat_btn_r,
                6.0,
                Stroke::new(1.5_f32, if ui_state.show_chat_window { Color32::from_rgb(255, 212, 92) } else { Color32::from_rgb(138, 120, 86) }),
                egui::StrokeKind::Inside,
            );
            if let Some(ic) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/game/chat/images/chat.png") {
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                let sz = ic.size_vec2();
                let inner = chat_btn_r.shrink(5.0);
                let sc = (inner.width() / sz.x).min(inner.height() / sz.y);
                p.image(ic.id(), Rect::from_center_size(inner.center(), sz * sc), uv, Color32::WHITE);
            }
            let unread = world.chat_log.len().saturating_sub(ui_state.chat_read_count);
            if unread > 0 && !ui_state.show_chat_window {
                let badge = Rect::from_center_size(Pos2::new(chat_btn_r.right() - 6.0, chat_btn_r.top() + 6.0), Vec2::splat(18.0));
                p.circle_filled(badge.center(), 9.0, Color32::from_rgb(216, 48, 42));
                p.text(badge.center(), Align2::CENTER_CENTER, format!("{}", unread.min(99)), FontId::proportional(10.5), Color32::WHITE);
            }
            if resp.clicked() {
                ui_state.show_chat_window = !ui_state.show_chat_window;
                if ui_state.show_chat_window {
                    ui_state.chat_read_count = world.chat_log.len();
                }
                actions.small_click = true;
            }
            resp.on_hover_text(lang::tr("ui.multiplayer.toggle_chat_map_signals_enter"));
        });
    top
}

//显示房间成员、城镇及可用的管理操作。
#[allow(clippy::too_many_arguments)]
pub fn draw_original_multiplayer_menu(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    ui_state: &mut UiState,
    local_player_id: PlayerId,
    host_listening_port: Option<u16>,
    actions: &mut UiActions,
) {
    if !ui_state.show_mp_menu {
        return;
    }
    let is_host = local_player_id == 0;

    let dismiss = fitted_modal(ctx, "sh_multiplayer_menu", Vec2::new(660.0, 490.0), |ui, win_r| {
            paint_gui_window(ui.painter(), ctx, tex, assets, win_r, 1.0);
            paint_gui_title(
                ui.painter(),
                ctx,
                tex,
                assets,
                Rect::from_min_size(win_r.min + Vec2::new(14.0, 8.0), Vec2::new(win_r.width() - 28.0, 38.0)),
                &format!("{} · {}", t("ui.mp.menu_title"), world.mp_settings.room_name),
                17.0,
                1.0,
            );
            let close_r = Rect::from_min_size(Pos2::new(win_r.right() - 42.0, win_r.top() + 12.0), Vec2::splat(26.0));
            if sh_close_button(ui, ctx, tex, assets, close_r) {
                ui_state.show_mp_menu = false;
                actions.closed_menu = true;
            }

            //房间采用已生成世界的难度，开关监听不改变玩法。
            let bar_r = Rect::from_min_size(Pos2::new(win_r.left() + 18.0, win_r.top() + 54.0), Vec2::new(win_r.width() - 36.0, 46.0));
            paint_gui_well(ui.painter(), ctx, tex, assets, bar_r);
            let p = ui.painter();
            p.text(Pos2::new(bar_r.left() + 336.0, bar_r.center().y), Align2::CENTER_CENTER,
                world.game_mode.label(), FontId::proportional(16.0), Color32::from_rgb(255, 222, 148));
            for (i, pl) in world.players.iter().enumerate() {
                let col = Color32::from_rgb(pl.color_rgb[0], pl.color_rgb[1], pl.color_rgb[2]);
                let cx = bar_r.left() + 24.0 + i as f32 * 30.0;
                p.circle_filled(Pos2::new(cx, bar_r.top() + 14.0), 6.0, col);
                p.rect_filled(Rect::from_center_size(Pos2::new(cx, bar_r.top() + 30.0), Vec2::new(14.0, 14.0)), 3.0, col);
            }
            if is_host {
                let host_btn_r = Rect::from_min_size(Pos2::new(bar_r.right() - 188.0, bar_r.top() + 6.0), Vec2::new(180.0, 34.0));
                let lbl = if let Some(port) = host_listening_port {
                    lang::trf("ui.multiplayer.room_open_port", &[format_args!("{port}")])
                } else {
                    lang::tr("ui.multiplayer.open_direct_connection").to_string()
                };
                if sh_green_button(ui, ctx, tex, assets, host_btn_r, &lbl, 13.0, 0.78).clicked() {
                    actions.toggle_host_server = true;
                    actions.clicked_ui = true;
                }
            }

            // 中部玩家列表（#list downSection）
            let list_r = Rect::from_min_max(Pos2::new(win_r.left() + 18.0, bar_r.bottom() + 10.0), Pos2::new(win_r.right() - 18.0, win_r.bottom() - 94.0));
            paint_gui_well(ui.painter(), ctx, tex, assets, list_r);
            sh_clipped_child(ui, list_r.shrink(8.0), |ui| {
                egui::ScrollArea::vertical().id_salt("mp_player_rows").show(ui, |ui| {
                    for pl in &world.players {
                        let sel = ui_state.mp_selected_player == Some(pl.player_id);
                        let row_r = ui.allocate_exact_size(Vec2::new(list_r.width() - 24.0, 56.0), Sense::click()).0;
                        let resp = ui.interact(row_r, ui.id().with(("mp_row", pl.player_id)), Sense::click());
                        if sel && ui_state.mp_reveal_selected {
                            resp.scroll_to_me(Some(egui::Align::Center));
                            ui_state.mp_reveal_selected = false;
                        }
                        let bg = if sel {
                            Color32::from_rgba_unmultiplied(112, 92, 54, 210)
                        } else {
                            Color32::from_rgba_unmultiplied(44, 38, 32, 180)
                        };
                        ui.painter().rect_filled(row_r, 4.0, bg);
                        let cswatch = Color32::from_rgb(pl.color_rgb[0], pl.color_rgb[1], pl.color_rgb[2]);
                        ui.painter().rect_filled(
                            Rect::from_min_size(row_r.min + Vec2::new(10.0, 14.0), Vec2::splat(26.0)),
                            4.0,
                            cswatch,
                        );
                        ui.painter().text(
                            row_r.min + Vec2::new(46.0, 12.0),
                            Align2::LEFT_TOP,
                            format!(
                                "{} ({}) {}",
                                pl.town_name,
                                pl.display_name,
                                if pl.is_host { lang::tr("ui.multiplayer.host") } else { "" }
                            ),
                            FontId::proportional(14.5),
                            Color32::from_rgb(255, 236, 168),
                        );
                        ui.painter().text(
                            row_r.min + Vec2::new(46.0, 34.0),
                            Align2::LEFT_TOP,
                            lang::trf("ui.multiplayer.hearthlings_net_worth_tier", &[format_args!("{}", if pl.online { lang::tr("ui.multiplayer.online") } else { lang::tr("ui.multiplayer.offline") }),
                                    format_args!("{}", world.kingdom_profile(pl.player_id).map_or_else(|| pl.kingdom().short_label(), |p| p.name.as_str())),
                                    format_args!("{}", pl.citizen_count),
                                    format_args!("{}", pl.net_worth),
                                    format_args!("{}", pl.town_tier),
                                    format_args!("{}", if pl.online && !pl.is_host { format!(" · {}", latency_text(pl.rtt_ms)) } else { String::new() })]),
                            FontId::proportional(12.0),
                            if pl.online { Color32::from_rgb(162, 236, 168) } else { Color32::from_rgb(186, 154, 142) },
                        );
                        if resp.clicked() {
                            ui_state.mp_selected_player = Some(pl.player_id);
                            actions.small_click = true;
                        }
                        ui.add_space(4.0);
                    }
                });
            });

            // 底部人数统计 + 工具栏（贸易 / 踢出 / 清除 / 接收流民 / 联机设置）
            let online_cnt = world.players.iter().filter(|p| p.online).count();
            let info_y = list_r.bottom() + 14.0;
            paint_outlined_text(
                ui.painter(),
                Pos2::new(win_r.left() + 24.0, info_y),
                Align2::LEFT_CENTER,
                &lang::trf("ui.multiplayer.online_speed_control", &[format_args!("{online_cnt}"),
                        format_args!("{}", world.mp_settings.max_players),
                        format_args!("{}", if world.mp_settings.game_speed_anarchy { lang::tr("ui.multiplayer.anyone_change_speed") } else { lang::tr("ui.multiplayer.host_controls_speed") })]),
                FontId::proportional(13.0),
                Color32::from_rgb(236, 226, 198),
                1.0,
            );

            let btn_y = win_r.bottom() - 52.0;
            let mut bx = win_r.left() + 20.0;
            if let Some(sel_pid) = ui_state.mp_selected_player
                && sel_pid != local_player_id
            {
                let tr = Rect::from_min_size(Pos2::new(bx, btn_y), Vec2::new(112.0, 34.0));
                if sh_flat_button(ui, ctx, tex, assets, tr, &t("ui.mp.trade_btn"), 13.5, 0.85, true).clicked() {
                    ui_state.open_trade(sel_pid, None);
                    ui_state.show_mp_menu = false;
                    actions.opened_menu = true;
                }
                bx += 120.0;

                if is_host {
                    let is_online = world.players.iter().any(|p| p.player_id == sel_pid && p.online);
                    if is_online {
                        let kr = Rect::from_min_size(Pos2::new(bx, btn_y), Vec2::new(108.0, 34.0));
                        if sh_flat_button(ui, ctx, tex, assets, kr, &t("ui.mp.kick_btn"), 13.0, 0.85, true).clicked() {
                            actions.player_commands.push(PlayerCommand::HostManagePlayer {
                                target_player: sel_pid,
                                action: HostPlayerAction::Disconnect,
                            });
                            actions.clicked_ui = true;
                        }
                    } else {
                        let er = Rect::from_min_size(Pos2::new(bx, btn_y), Vec2::new(104.0, 34.0));
                        if sh_flat_button(ui, ctx, tex, assets, er, &t("ui.mp.erase_btn"), 13.0, 0.85, true).clicked() {
                            actions.player_commands.push(PlayerCommand::HostManagePlayer {
                                target_player: sel_pid,
                                action: HostPlayerAction::EraseTown,
                            });
                            ui_state.mp_selected_player = None;
                        }
                        bx += 112.0;
                        let tf = Rect::from_min_size(Pos2::new(bx, btn_y), Vec2::new(108.0, 34.0));
                        if sh_flat_button(ui, ctx, tex, assets, tf, &t("ui.mp.transfer_btn"), 13.0, 0.85, true).clicked() {
                            actions.player_commands.push(PlayerCommand::HostManagePlayer {
                                target_player: sel_pid,
                                action: HostPlayerAction::TransferCitizens,
                            });
                            ui_state.mp_selected_player = None;
                        }
                    }
                }
            }

            if is_host {
                let sr = Rect::from_min_size(Pos2::new(win_r.right() - 134.0, btn_y), Vec2::new(114.0, 34.0));
                if sh_flat_button(ui, ctx, tex, assets, sr, &t("ui.mp.settings_btn"), 13.5, 0.85, true).clicked() {
                    ui_state.show_mp_settings = !ui_state.show_mp_settings;
                    actions.small_click = true;
                }
            }
        });

    if dismiss {
        ui_state.show_mp_menu = false;
        actions.closed_menu = true;
    }
    if !ui_state.show_mp_menu {
        ui_state.show_mp_settings = false;
    }
    if ui_state.show_mp_settings && is_host {
        let dismiss = fitted_modal(ctx, "sh_mp_settings", Vec2::new(430.0, 270.0), |ui, set_r| {
                paint_gui_window(ui.painter(), ctx, tex, assets, set_r, 1.0);
                paint_gui_title(
                    ui.painter(),
                    ctx,
                    tex,
                    assets,
                    Rect::from_min_size(set_r.min + Vec2::new(12.0, 8.0), Vec2::new(set_r.width() - 24.0, 34.0)),
                    lang::tr("ui.multiplayer.multiplayer_settings"),
                    15.5,
                    1.0,
                );
                sh_clipped_child(ui, Rect::from_min_max(set_r.min + Vec2::new(18.0, 52.0), set_r.max - Vec2::splat(16.0)), |ui| {
                    let mut cfg = world.mp_settings.clone();
                    let mut dirty = false;
                    dirty |= ui.checkbox(&mut cfg.allow_remote_connections, lang::tr("ui.multiplayer.allow_remote_players_join")).changed();
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(lang::tr("ui.multiplayer.player_limit"));
                        dirty |= ui.add(egui::Slider::new(&mut cfg.max_players, 2..=8)).changed();
                    });
                    ui.add_space(6.0);
                    dirty |= ui.checkbox(&mut cfg.game_speed_anarchy, lang::tr("ui.multiplayer.allow_all_players_change_speed")).changed();
                    ui.add_space(14.0);
                    if dirty {
                        actions.player_commands.push(PlayerCommand::UpdateMpSettings(cfg));
                    }
                    let ok_r = ui.allocate_exact_size(Vec2::new(110.0, 34.0), Sense::hover()).0;
                    if sh_green_button(ui, ctx, tex, assets, ok_r, lang::tr("ui.multiplayer.done"), 14.0, 0.8).clicked() {
                        ui_state.show_mp_settings = false;
                        actions.small_click = true;
                    }
                });
            });
        if dismiss {
            ui_state.show_mp_settings = false;
            actions.closed_menu = true;
        }
    }
}

//显示联机消息并按玩家颜色绘制昵称。
pub fn draw_original_chat_window(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    ui_state: &mut UiState,
    tool: &mut ToolMode,
    actions: &mut UiActions,
) {
    if !ui_state.show_chat_window {
        return;
    }
    ui_state.chat_read_count = world.chat_log.len();
    let screen = ctx.screen_rect();
    let position = WindowPosition::Fixed(Pos2::new(screen.right() - 400.0, screen.bottom() - 340.0));
    fitted_area(ctx, "sh_chat_window", Vec2::new(386.0, 236.0), position, |ui, win_r| {
            paint_gui_window(ui.painter(), ctx, tex, assets, win_r, 0.92);
            sh_clipped_child(ui, win_r.shrink(12.0), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(lang::tr("ui.multiplayer.multiplayer_chat_signals")).size(13.5).strong().color(Color32::from_rgb(252, 224, 134)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").clicked() {
                            ui_state.show_chat_window = false;
                        }
                        if ui.small_button(lang::tr("ui.multiplayer.signal_ping")).on_hover_text(lang::tr("ui.multiplayer.click_point_map_send_colored")).clicked() {
                            ui_state.activate_tool(tool, ToolMode::SignalPing);
                            actions.small_click = true;
                        }
                    });
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("sh_chat_scroll")
                    .max_height(142.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for m in &world.chat_log {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(format!("[{}]", m.timestamp)).size(11.5).color(Color32::from_rgb(176, 170, 156)));
                                ui.label(
                                    RichText::new(format!("{}:", m.sender_name))
                                        .size(12.0)
                                        .strong()
                                        .color(Color32::from_rgb(m.color_rgb[0], m.color_rgb[1], m.color_rgb[2])),
                                );
                                ui.label(RichText::new(&m.text).size(12.0).color(Color32::WHITE));
                            });
                        }
                    });
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut ui_state.chat_input)
                            .desired_width(276.0)
                            .hint_text(lang::tr("ui.multiplayer.type_message_press_enter")),
                    );
                    let send = ui.button(lang::tr("ui.multiplayer.send")).clicked()
                        || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                    if send && !ui_state.chat_input.trim().is_empty() {
                        let text = std::mem::take(&mut ui_state.chat_input);
                        actions.player_commands.push(PlayerCommand::SendChat { text });
                        actions.small_click = true;
                    }
                });
            });
        });
}
