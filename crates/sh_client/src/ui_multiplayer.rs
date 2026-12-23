use sh_assets::i18n as lang;
mod exchange;
mod lobby;
mod room;
pub use lobby::draw_title_multiplayer_modal;
pub use room::draw_original_multiplayer_menu;
pub(crate) use exchange::{TradeUi, draw_player_trade_window};

use egui::{Align2, Color32, Context, FontId, Order, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, vec2};
use sh_assets::AssetDatabase;
use sh_assets::palette::Season;
use sh_sim::{
    ConnectionState, EmbarkConfig, GameModeKind, GameWorld, HostPlayerAction, KingdomKind,
    LoadoutKind, PlayerCommand, PlayerId,
};

use crate::ui::{ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, WindowPosition, fitted_area, fitted_modal, skin_button_variant, window_content};
use crate::ui_hud::skin::region;
use crate::ui_shell_kit::{
    paint_gui_title, paint_gui_well, paint_gui_window, paint_outlined_text, sh_clipped_child,
    sh_close_button, sh_scrolling_child,
};

const GOLD: Color32 = Color32::from_rgb(255, 220, 136);
const CREAM: Color32 = Color32::from_rgb(231, 220, 198);

//房间列表和客机状态栏共用房主测得的往返时间。
fn latency_text(ms: u16) -> String {
    if ms == 0 { lang::tr("ui.multiplayer.measuring_latency").into() } else { lang::trf("ui.multiplayer.ping_ms", &[format_args!("{ms}")]) }
}

//客城选址时地图保持活动，物资包和名册由服务端核定。
pub fn draw_guest_landing(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
                          owner: PlayerId, party: &mut EmbarkConfig, steps: &mut i32, actions: &mut UiActions) {
    let Some(player) = world.players.iter().find(|p| p.player_id == owner) else { return };
    let packs = assets.vanilla.loadouts(player.kingdom_idx, player.kingdom_profile);
    fitted_area(ctx, "guest_landing", Vec2::new(422.0, 550.0),
        WindowPosition::TitleDrag(Pos2::new(18.0, 68.0)), |ui, rect| {
            paint_gui_window(ui.painter(), ctx, tex, assets, rect, 1.0);
            let head = Rect::from_min_size(rect.min + Vec2::new(12.0, 8.0), Vec2::new(rect.width() - 24.0, 40.0));
            paint_gui_title(ui.painter(), ctx, tex, assets, head, &lang::trf("ui.multiplayer.choose_site", &[format_args!("{}", player.town_name)]), 18.0, 1.0);
            let area = Rect::from_min_max(rect.min + Vec2::new(20.0, 60.0), rect.max - Vec2::splat(20.0));
            sh_scrolling_child(ui, area, |ui| {
                ui.label(RichText::new(lang::tr("ui.multiplayer.left_click_blue_tile_settle")).size(15.0));
                ui.horizontal(|ui| crate::ui_tutorial::camp_rotation(ui, steps, actions));
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.strong(party.kingdom_name(&assets.vanilla));
                    ui.label(lang::trf("ui.roster.party", &[format_args!("{}", party.roster.len())]));
                    ui.label(world.game_mode.label());
                    if ui.small_button(lang::tr("ui.multiplayer.edit_party")).clicked() {
                        actions.goto_roster = true;
                        actions.small_click = true;
                    }
                });
                egui::ScrollArea::vertical().id_salt("guest_list").max_height(152.0).show(ui, |ui| {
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
        let online = world.online_player_count();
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
    let size = vec2((screen.width() * 0.34).clamp(428.0, 548.0), (screen.height() * 0.37).clamp(282.0, 390.0));
    let position = WindowPosition::Fixed(screen.right_bottom() - size - vec2(16.0, 104.0));
    fitted_area(ctx, "sh_chat_window", size, position, |ui, win_r| {
            paint_gui_window(ui.painter(), ctx, tex, assets, win_r, 0.92);
            let contents = win_r.shrink(16.0);
            if sh_close_button(ui, tex, Rect::from_min_size(contents.right_top() - vec2(28.0, 0.0), Vec2::splat(28.0))) {
                ui_state.show_chat_window = false;
            }
            sh_clipped_child(ui, contents, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(lang::tr("ui.multiplayer.multiplayer_chat_signals")).size(16.0).strong().color(Color32::from_rgb(252, 224, 134)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(34.0);
                        if ui.small_button(lang::tr("ui.multiplayer.signal_ping")).on_hover_text(lang::tr("ui.multiplayer.click_point_map_send_colored")).clicked() {
                            ui_state.activate_tool(tool, ToolMode::SignalPing);
                            actions.small_click = true;
                        }
                    });
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("sh_chat_scroll")
                    .max_height(contents.height() - 90.0)
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for m in &world.chat_log {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(format!("[{}]", m.timestamp)).size(13.0).color(Color32::from_rgb(176, 170, 156)));
                                ui.label(
                                    RichText::new(format!("{}:", m.sender_name))
                                        .size(14.5)
                                        .strong()
                                        .color(Color32::from_rgb(m.color_rgb[0], m.color_rgb[1], m.color_rgb[2])),
                                );
                                ui.label(RichText::new(&m.text).size(14.5).color(Color32::WHITE));
                            });
                        }
                    });
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut ui_state.chat_input)
                            .desired_width((ui.available_width() - 108.0).max(100.0))
                            .min_size(vec2(0.0, 34.0))
                            .hint_text(lang::tr("ui.multiplayer.type_message_press_enter")),
                    );
                    let send = skin_button_variant(ui, tex, assets, lang::tr("ui.multiplayer.send"), vec2(82.0, 36.0), SkinButtonStyle::Green).clicked()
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
