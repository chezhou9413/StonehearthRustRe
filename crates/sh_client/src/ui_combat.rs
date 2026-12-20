use sh_assets::i18n as lang;
use egui::{Color32, Context, Pos2, Rect, RichText, Sense, Vec2};
use sh_assets::AssetDatabase;
use sh_assets::i18n::t;
use sh_sim::{CitizenTask, GameWorld, PARTY_COUNT, PlayerCommand};

use crate::ui::{ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{WindowPosition, fitted_area};
use crate::ui_shell_kit::{
    paint_gui_title, paint_gui_well, paint_gui_window, paint_icon_contain, sh_clipped_child,
    sh_close_button, sh_flat_button, sh_green_button, ui_icon_contain,
};

//展示小队成员、当前队令和独立行动状态。
#[allow(clippy::too_many_arguments)]
pub fn draw_original_party_editor(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    ui_state: &mut UiState,
    tool: &mut ToolMode,
    actions: &mut UiActions,
) {
    if !ui_state.show_party_editor {
        return;
    }
    ui_state.ordering_citizen = None;
    let p_idx = (ui_state.selected_party_idx as usize).min(PARTY_COUNT - 1);
    let party = &world.town(world.viewer).parties[p_idx];

    fitted_area(ctx, "sh_party_editor", Vec2::new(760.0, 520.0), WindowPosition::Centered, |ui, win_r| {
            paint_gui_window(ui.painter(), ctx, tex, assets, win_r, 1.0);
            paint_gui_title(
                ui.painter(),
                ctx,
                tex,
                assets,
                Rect::from_min_size(win_r.min + Vec2::new(14.0, 8.0), Vec2::new(win_r.width() - 28.0, 38.0)),
                &format!("{} · {} ({})", t("ui.party.title"), party.name, party.order_label()),
                17.0,
                1.0,
            );
            let close_r = Rect::from_min_size(Pos2::new(win_r.right() - 42.0, win_r.top() + 12.0), Vec2::splat(26.0));
            if sh_close_button(ui, ctx, tex, assets, close_r) {
                ui_state.show_party_editor = false;
                actions.closed_menu = true;
            }

            //顶部 4 支彩色小队页签（带 party_1..4.png 彩盾图标与成员数/活跃旗帜提示）
            let tab_y = win_r.top() + 54.0;
            for i in 0..PARTY_COUNT {
                let pinfo = &world.town(world.viewer).parties[i];
                let count = world.citizens.iter().filter(|c| c.owner == world.viewer && c.party == Some(i as u8)).count();
                let tr = Rect::from_min_size(Pos2::new(win_r.left() + 18.0 + i as f32 * 182.0, tab_y), Vec2::new(174.0, 36.0));
                let active = i == p_idx;
                let clicked = sh_flat_button(
                    ui,
                    ctx,
                    tex,
                    assets,
                    tr,
                    &format!("     {} ({count})", pinfo.name),
                    13.0,
                    0.85,
                    true,
                )
                .clicked();
                let p_icon_path = format!("stonehearth/ui/game/start_menu/images/party_{}.png", i + 1);
                if let Some(ic) = tex.get_or_load_icon(ctx, assets, &p_icon_path) {
                    paint_icon_contain(
                        ui.painter(),
                        Rect::from_min_size(tr.min + Vec2::new(6.0, 5.0), Vec2::splat(25.0)),
                        &ic,
                        Color32::WHITE,
                    );
                }
                let pcol = Color32::from_rgb(pinfo.color_rgb[0], pinfo.color_rgb[1], pinfo.color_rgb[2]);
                if active {
                    ui.painter().rect_stroke(
                        tr,
                        3.0,
                        egui::Stroke::new(2.0_f32, Color32::from_rgb(255, 214, 72)),
                        egui::StrokeKind::Inside,
                    );
                } else {
                    ui.painter().rect_filled(
                        Rect::from_min_size(Pos2::new(tr.left() + 4.0, tr.bottom() - 3.0), Vec2::new(tr.width() - 8.0, 3.0)),
                        1.0,
                        pcol,
                    );
                }
                if clicked {
                    ui_state.selected_party_idx = i as u8;
                    actions.select_target = Some(crate::ui::SelectedTarget::Party(i as u8));
                    actions.small_click = true;
                }
            }

            //显示小队战旗和撤员指令。
            let cmd_y = tab_y + 44.0;
            let cmd_r = Rect::from_min_size(Pos2::new(win_r.left() + 18.0, cmd_y), Vec2::new(win_r.width() - 36.0, 44.0));
            paint_gui_well(ui.painter(), ctx, tex, assets, cmd_r);
            sh_clipped_child(ui, cmd_r.shrink(6.0), |ui| {
                ui.horizontal(|ui| {
                    if let Some(ic) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/game/unit_frame/images/defend_location.png") {
                        ui_icon_contain(ui, &ic, Vec2::splat(22.0));
                    }
                    if ui.button(t("ui.party.defend")).clicked() {
                        *tool = ToolMode::PartyDefend;
                        ui_state.show_party_editor = false;
                        actions.select_target = Some(crate::ui::SelectedTarget::Party(p_idx as u8));
                        actions.submenu_select = true;
                    }
                    if let Some(ic) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/game/unit_frame/images/attack_entity_or_place.png") {
                        ui_icon_contain(ui, &ic, Vec2::splat(22.0));
                    }
                    if ui.button(t("ui.party.attack")).clicked() {
                        ui_state.selected_party_idx = p_idx as u8;
                        ui_state.ordering_citizen = None;
                        *tool = ToolMode::PartyAttack;
                        ui_state.show_party_editor = false;
                        actions.select_target = Some(crate::ui::SelectedTarget::Party(p_idx as u8));
                        actions.submenu_select = true;
                    }
                    if let Some(ic) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/game/unit_frame/images/move_to_icon.png") {
                        ui_icon_contain(ui, &ic, Vec2::splat(22.0));
                    }
                    if ui.button(lang::tr("ui.combat.flags")).clicked() {
                        *tool = ToolMode::PartyMove;
                        ui_state.show_party_editor = false;
                        actions.select_target = Some(crate::ui::SelectedTarget::Party(p_idx as u8));
                        actions.submenu_select = true;
                    }
                    if let Some(ic) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/game/unit_frame/images/cancel_order.png") {
                        ui_icon_contain(ui, &ic, Vec2::splat(20.0));
                    }
                    if ui.button(t("ui.party.clear_order")).clicked() {
                        actions.player_commands.push(PlayerCommand::SetPartyOrder {
                            party_idx: p_idx as u8,
                            citizen_id: None, target_id: None,
                            order_kind: 0,
                            target_pos: [0.0; 3],
                        });
                        actions.small_click = true;
                    }
                    if ui.button(lang::tr("ui.combat.remove_all")).clicked() {
                        for c in world.citizens.iter().filter(|c| c.owner == world.viewer && c.party == Some(p_idx as u8)) {
                            actions.player_commands.push(PlayerCommand::AssignPartyMember {
                                citizen_id: c.id,
                                party_idx: None,
                            });
                        }
                        actions.small_click = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(t("ui.party.summon_raid")).clicked() {
                            actions.player_commands.push(PlayerCommand::SummonRaidWave);
                            actions.clicked_ui = true;
                        }
                    });
                });
            });

            // 左右双栏：左=本小队成员（含血条/装备/移除），右=待编组战斗或普通居民（点击一键加入）
            let cols_y = cmd_r.bottom() + 10.0;
            let left_r = Rect::from_min_max(Pos2::new(win_r.left() + 18.0, cols_y), Pos2::new(win_r.center().x - 6.0, win_r.bottom() - 18.0));
            let right_r = Rect::from_min_max(Pos2::new(win_r.center().x + 6.0, cols_y), Pos2::new(win_r.right() - 18.0, win_r.bottom() - 18.0));
            paint_gui_well(ui.painter(), ctx, tex, assets, left_r);
            paint_gui_well(ui.painter(), ctx, tex, assets, right_r);

            sh_clipped_child(ui, left_r.shrink(10.0), |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t("ui.party.members")).size(14.5).strong().color(Color32::from_rgb(252, 224, 134)));
                    if party.pending_count() > 0 {
                        ui.label(lang::trf("ui.combat.people_execute_orders", &[format_args!("{}", party.pending_count())]));
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical().id_salt("party_members_scroll").show(ui, |ui| {
                    for c in world.citizens.iter().filter(|c| c.owner == world.viewer && c.party == Some(p_idx as u8)) {
                        ui.horizontal(|ui| {
                            if let Some(ic) = tex.get_or_load_icon(ctx, assets, world.job_icon(c)) {
                                ui_icon_contain(ui, &ic, Vec2::splat(24.0));
                            }
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!("{} · {} Lv.{} (HP {:.0}/{:.0})", c.name, world.job_label(c), c.job_level, c.hp, c.max_hp))
                                        .size(12.5)
                                        .color(Color32::WHITE),
                                );
                                if let Some((order, target)) = world.town(c.owner).orders.personal_order(c.id) {
                                    let label = if matches!(order, sh_sim::PartyOrder::Attack(_)) && target.is_some() {
                                        lang::tr("ui.combat.lock_attack")
                                    } else { order.label() };
                                    ui.label(RichText::new(lang::trf("ui.combat.personal_command", &[format_args!("{label}")])).color(Color32::GOLD));
                                } else if party.has_order_for(c.id) {
                                    ui.label(RichText::new(lang::tr("ui.combat.execute_orders")).color(Color32::LIGHT_BLUE));
                                } else if let CitizenTask::Fight { supporting: Some(id), .. } = c.task {
                                    ui.label(RichText::new(lang::tr("ui.combat.supporting_teammates")).color(Color32::LIGHT_BLUE)).on_hover_ui(|ui| {
                                        if let Some(ally) = world.citizens.iter().find(|ally| ally.id == id) {
                                            ui.label(lang::trf("ui.combat.go_reception", &[format_args!("{}", ally.name)]));
                                        }
                                    });
                                } else if party.patrol_leader == Some(c.id) {
                                    ui.label(RichText::new(lang::tr("ui.combat.chief_patrol")).color(Color32::GOLD));
                                }
                                let wp = c.gear.weapon_name.as_deref().unwrap_or(lang::tr("ui.combat.standard_made_weapons"));
                                let ar = c.gear.armor_name.as_deref().unwrap_or(lang::tr("ui.combat.extra_armor"));
                                ui.label(RichText::new(lang::trf("ui.combat.equipment", &[format_args!("{wp}"), format_args!("{ar}")])).size(11.0).color(Color32::from_rgb(174, 214, 182)));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button(t("ui.party.remove")).clicked() {
                                    actions.player_commands.push(PlayerCommand::AssignPartyMember {
                                        citizen_id: c.id,
                                        party_idx: None,
                                    });
                                    actions.small_click = true;
                                }
                            });
                        });
                        ui.add_space(4.0);
                    }
                });
            });

            sh_clipped_child(ui, right_r.shrink(10.0), |ui| {
                ui.label(RichText::new(t("ui.party.candidates")).size(14.5).strong().color(Color32::from_rgb(142, 218, 250)));
                ui.separator();
                egui::ScrollArea::vertical().id_salt("party_candidates_scroll").show(ui, |ui| {
                    let mut cands: Vec<_> = world.citizens.iter().filter(|c| c.owner == world.viewer
                        && c.party != Some(p_idx as u8) && world.can_join_party(c)).collect();
                    cands.sort_by_key(|c| (!c.job.is_combat(), c.id));
                    for c in cands.into_iter().take(60) {
                        ui.horizontal(|ui| {
                            if let Some(ic) = tex.get_or_load_icon(ctx, assets, world.job_icon(c)) {
                                ui_icon_contain(ui, &ic, Vec2::splat(22.0));
                            }
                            let cur_party = c
                                .party
                                .and_then(|pi| world.town(world.viewer).parties.get(pi as usize))
                                .map(|p| format!(" [{}]", p.name))
                                .unwrap_or_default();
                            ui.label(
                                RichText::new(format!("{} ({} Lv.{}){cur_party}", c.name, world.job_label(c), c.job_level))
                                    .size(12.0)
                                    .color(if c.job.is_combat() { Color32::from_rgb(255, 224, 134) } else { Color32::from_rgb(204, 200, 190) }),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let br = ui.allocate_exact_size(Vec2::new(62.0, 24.0), Sense::hover()).0;
                                if sh_green_button(ui, ctx, tex, assets, br, &t("ui.party.add"), 11.5, 0.72).clicked() {
                                    actions.player_commands.push(PlayerCommand::AssignPartyMember {
                                        citizen_id: c.id,
                                        party_idx: Some(p_idx as u8),
                                    });
                                    actions.small_click = true;
                                }
                            });
                        });
                    }
                });
            });

            // 小队徽章装饰（保持原生纵横比不拉伸）
            if let Some(ban) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/game/party_editor/images/party_banner.png") {
                let pc = party.color_rgb;
                paint_icon_contain(
                    ui.painter(),
                    Rect::from_min_size(win_r.min + Vec2::new(20.0, 11.0), Vec2::new(20.0, 30.0)),
                    &ban,
                    Color32::from_rgb(pc[0], pc[1], pc[2]),
                );
            }
        });
}
