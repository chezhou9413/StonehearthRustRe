use super::*;
use crate::settings::GameSettings;
use crate::ui_game_skin::{checkbox, skin_button};
use egui::{ComboBox, TextEdit};

//标签置于字段上方，长地址和端口各自使用完整的一行。
fn field(ui: &mut Ui, caption: &str, value: &mut String, limit: usize) -> egui::Response {
    ui.label(RichText::new(caption).size(15.0));
    ui.add_sized([ui.available_width(), 34.0], TextEdit::singleline(value).char_limit(limit).font(FontId::proportional(17.0)))
}

//同一页的两个区域分别滚动，始终保留底部操作。
fn column(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect, title: &str,
    body: impl FnOnce(&mut Ui, &mut UiTextures)) {
    paint_gui_well(ui.painter(), ui.ctx(), tex, assets, rect);
    sh_scrolling_child(ui, rect.shrink(16.0), |ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 7.0);
        ui.heading(RichText::new(title).size(19.0).color(GOLD));
        ui.separator();
        ui.spacing_mut().interact_size.y = 30.0;
        body(ui, tex);
    });
}

//填写连接地址和玩家资料，进行中的连接不接受第二次提交。
fn join(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, state: &mut UiState,
    settings: &mut GameSettings, remote: Option<ConnectionState>, actions: &mut UiActions, body: Rect) {
    let pending = state.mp_pending.is_some() || remote.is_some();
    let (left, right, footer) = columns(body, 0.51);
    if pending { ui.disable(); }
    column(ui, tex, assets, left, lang::tr("ui.mp.connection"), |ui, _| {
        if field(ui, lang::tr("ui.mp.server_addr"), &mut state.mp_join_addr, usize::MAX).lost_focus() {
            split_join_address(state);
        }
        field(ui, lang::tr("ui.multiplayer.port"), &mut state.mp_join_port, 5);
        ui.add_space(6.0);
        ui.label(RichText::new(lang::tr("ui.multiplayer.enter_domain_ip_port_paste")).size(14.5).color(CREAM));
        if let Some(err) = &state.mp_status_error {
            ui.colored_label(Color32::LIGHT_RED, err);
        }
    });
    column(ui, tex, assets, right, lang::tr("ui.mp.identity"), |ui, _| {
        actions.save_settings |= field(ui, lang::tr("ui.mp.player_name"), &mut settings.mp_player_name, 24).lost_focus();
        actions.save_settings |= field(ui, lang::tr("ui.mp.town_name"), &mut settings.mp_town_name, 28).lost_focus();
        ui.add_space(4.0);
        ui.label(RichText::new(lang::tr("ui.mp.kingdom")).size(15.0));
        ui.horizontal_wrapped(|ui| {
            for (i, name) in KingdomKind::choices(&assets.vanilla).enumerate() {
                actions.small_click |= ui.selectable_value(&mut state.mp_join_kingdom, i as u8, name).clicked();
            }
        });
    });
    let caption = match remote {
        Some(ConnectionState::Connecting) => lang::tr("ui.multiplayer.waiting_host"),
        Some(ConnectionState::Connected) => lang::tr("ui.multiplayer.receiving_map"),
        _ if pending => lang::tr("ui.multiplayer.connecting"),
        _ => lang::tr("ui.mp.connect_btn"),
    };
    region(ui, footer, |ui| ui.vertical_centered(|ui| {
        if skin_button_variant(ui, tex, assets, caption, vec2(320.0, 48.0), SkinButtonStyle::Green).clicked() {
            split_join_address(state);
            match sh_net::client::PendingConnection::start(&state.mp_join_addr, &state.mp_join_port) {
                Ok(request) => {
                    state.mp_pending = Some(request);
                    state.mp_status_error = None;
                }
                Err(error) => state.mp_status_error = Some(error),
            }
            actions.save_settings = true;
            actions.clicked_ui = true;
        }
    }).inner);
}

//左右分区随窗口宽度调整，按钮区留在滚动内容外。
fn columns(body: Rect, ratio: f32) -> (Rect, Rect, Rect) {
    let footer = body.with_min_y(body.bottom() - 48.0);
    let main = body.with_max_y(footer.top() - 14.0);
    let divider = main.left() + main.width() * ratio;
    (main.with_max_x(divider - 7.0), main.with_min_x(divider + 7.0), footer)
}

//房主选择世界和每城开局人数，队伍页仍可调整。
fn host(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, state: &mut UiState,
    settings: &mut GameSettings, embark: &mut EmbarkConfig, actions: &mut UiActions, body: Rect) {
    let (left, right, footer) = columns(body, 0.395);
    column(ui, tex, assets, left, lang::tr("ui.mp.room"), |ui, tex| {
        actions.save_settings |= field(ui, lang::tr("ui.mp.room_name"), &mut settings.mp_host_room_name, usize::MAX).lost_focus();
        actions.save_settings |= field(ui, lang::tr("ui.multiplayer.host_nickname"), &mut settings.mp_host_name, 24).lost_focus();
        ui.horizontal(|ui| {
            ui.label(lang::tr("ui.mp.port"));
            ui.add(egui::DragValue::new(&mut state.mp_host_port).range(1024..=65535));
        });
        ui.horizontal(|ui| {
            ui.label(lang::tr("ui.mp.max_players"));
            ui.spacing_mut().slider_width = 122.0;
            ui.add(egui::Slider::new(&mut state.mp_host_max_players, 2..=sh_sim::MAX_MULTIPLAYER_PLAYERS));
        });
        checkbox(ui, tex, assets, lang::tr("ui.mp.speed_anarchy"), &mut state.mp_host_anarchy);
        ui.label(RichText::new(lang::tr("ui.mp.per_town")).color(GOLD));
        let width = (ui.available_width() - 20.0) / 3.0;
        ui.horizontal(|ui| {
            for count in EmbarkConfig::SIZES {
                if skin_button(ui, tex, assets, &count.to_string(), vec2(width, 38.0), embark.roster.len() == count).clicked() {
                    embark.set_colony_scale(count, Some(&assets.vanilla));
                    actions.small_click = true;
                }
            }
        });
    });
    let title = lang::trf("ui.multiplayer.difficulty_all_players", &[format_args!("{}", embark.game_mode.label())]);
    column(ui, tex, assets, right, &title, |ui, tex| {
        let width = (ui.available_width() - 20.0) / 3.0;
        ui.horizontal_top(|ui| {
            for mode in GameModeKind::ALL {
                let card = Rect::from_min_size(ui.cursor().min, vec2(width, 176.0));
                let ctx = ui.ctx().clone();
                if crate::ui_shell::draw_story_picker_card(ui, &ctx, tex, assets, card, 1.0,
                    mode.card_image(), mode.label(), mode.description()) {
                    embark.game_mode = mode;
                    actions.small_click = true;
                }
                if mode == embark.game_mode {
                    ui.painter().rect_stroke(card, 3.0, Stroke::new(2.0_f32, GOLD), egui::StrokeKind::Inside);
                }
            }
        });
        ui.add_space(3.0);
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.label(lang::tr("ui.multiplayer.host_kingdom"));
            ComboBox::from_id_salt("mp_host_kingdom").width(ui.available_width()).truncate()
                .selected_text(embark.kingdom_name(&assets.vanilla)).show_ui(ui, |ui| {
                    for (slot, name) in KingdomKind::choices(&assets.vanilla).enumerate() {
                        if ui.selectable_label(embark.kingdom_slot() == slot, name).clicked() && embark.kingdom_slot() != slot {
                            embark.select_kingdom(slot, &assets.vanilla, false);
                            actions.small_click = true;
                        }
                    }
                });
            let ui = &mut cols[1];
            ui.label(lang::tr("ui.multiplayer.biome"));
            ComboBox::from_id_salt("mp_biome").width(ui.available_width()).truncate()
                .selected_text(assets.resources.biome_label(embark.biome)).show_ui(ui, |ui| {
                    for b in assets.resources.biomes.iter().map(|b| b.kind) {
                        if ui.selectable_label(embark.biome == b, assets.resources.biome_label(b)).clicked() {
                            embark.select_biome(b, &assets.vanilla);
                            actions.small_click = true;
                        }
                    }
                });
        });
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.label(lang::tr("ui.multiplayer.starting_season"));
            let biome = assets.vanilla.ecology.biome(embark.biome);
            let label = |s: Season| lang::trf("ui.multiplayer.days", &[format_args!("{}", s.label()), format_args!("{}", biome.season_config(s).duration_days)]);
            ComboBox::from_id_salt("mp_season").width(ui.available_width()).truncate()
                .selected_text(label(embark.starting_season)).show_ui(ui, |ui| {
                    for s in Season::ALL {
                        actions.small_click |= ui.selectable_value(&mut embark.starting_season, s, label(s)).clicked();
                    }
                });
            let ui = &mut cols[1];
            ui.label(lang::tr("ui.multiplayer.starting_supplies"));
            let packs = assets.vanilla.loadouts(embark.kingdom as u8, embark.kingdom_profile);
            let current = packs.iter().find(|p| p.key == embark.loadout_key).map_or_else(|| embark.loadout.label(), |p| p.display_name.as_str());
            ComboBox::from_id_salt("mp_supplies").width(ui.available_width()).truncate().selected_text(current).show_ui(ui, |ui| {
                if packs.is_empty() {
                    for pack in LoadoutKind::ALL {
                        if ui.selectable_label(embark.loadout == pack, pack.label()).clicked() {
                            embark.set_loadout(pack.key());
                            actions.small_click = true;
                        }
                    }
                }
                for pack in packs {
                    if ui.selectable_label(embark.loadout_key == pack.key, &pack.display_name).on_hover_text(&pack.description).clicked() {
                        embark.set_loadout(&pack.key);
                        actions.small_click = true;
                    }
                }
            });
        });
    });
    region(ui, footer, |ui| {
        ui.horizontal(|ui| {
            let size = vec2((footer.width() - ui.spacing().item_spacing.x) * 0.5, 48.0);
            actions.start_host_story = skin_button_variant(ui, tex, assets, lang::tr("ui.multiplayer.customize_host"), size, SkinButtonStyle::Metal).clicked();
            actions.start_host_multiplayer = skin_button_variant(ui, tex, assets, lang::tr("ui.multiplayer.choose_party_host"), size, SkinButtonStyle::Green).clicked();
        });
        if actions.start_host_multiplayer || actions.start_host_story {
            state.show_mp_join_modal = false;
            actions.save_settings = true;
            actions.clicked_ui = true;
        }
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
    let screen = ctx.screen_rect();
    let size = vec2((screen.width() - 32.0).clamp(920.0, 1040.0), (screen.height() - 40.0).clamp(596.0, 670.0));
    let mut close = false;
    let dismiss = fitted_modal(ctx, "sh_title_mp_modal", size, |ui, _| {
        close = window_content(ui, tex, assets, lang::tr("ui.mp.modal_title"), size, true, |ui, tex| {
            let area = ui.available_rect_before_wrap();
            ui.horizontal(|ui| {
                let width = (area.width() - ui.spacing().item_spacing.x) * 0.5;
                for (idx, key) in [(0, "ui.mp.tab_join"), (1, "ui.mp.tab_host")] {
                    let style = if idx == ui_state.mp_modal_tab { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal };
                    if skin_button_variant(ui, tex, assets, lang::tr(key), vec2(width, 42.0), style).clicked() {
                        ui_state.mp_modal_tab = idx;
                        actions.small_click = true;
                    }
                }
            });
            let body = area.with_min_y(area.top() + 54.0);
            ui.push_id(ui_state.mp_modal_tab, |ui| {
                if ui_state.mp_modal_tab == 0 {
                    join(ui, tex, assets, ui_state, settings, remote, actions, body);
                } else {
                    host(ui, tex, assets, ui_state, settings, embark, actions, body);
                }
            });
        });
    });
    if dismiss || close {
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
