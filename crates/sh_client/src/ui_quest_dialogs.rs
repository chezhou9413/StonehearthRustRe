use sh_assets::i18n as lang;
use egui::{Align2, Area, Color32, Context, FontId, Id, Order, Pos2, Rect, RichText, Sense, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, PlayerCommand, QuestObjective};

mod choice;
mod delivery;
mod dispatch;
pub(crate) use choice::TownChoice;
mod proclamation;

pub(crate) const DELIVERY_SIZE: Vec2 = egui::vec2(603.0, 602.0);

use crate::audio::SfxKind;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{
    VanillaBarStyle, WindowPosition, border_image, control_font, fitted_area,
    skin_button, vanilla_progress_bar,
};
use crate::ui_shell_kit::{
    paint_gui_title, paint_gui_well, paint_gui_window, paint_icon_contain, paint_outlined_text,
    sh_clipped_child, sh_close_button, sh_scrolling_child, ui_icon_contain,
};

//任务窗口和公告定位同一个目标，移动或消失的目标优先使用当前世界状态。
pub(crate) fn quest_focus(world: &GameWorld, quest: &sh_sim::ActiveQuest) -> Option<[f32; 3]> {
    match quest.objective {
        QuestObjective::DefeatCamp { camp_id, .. } => world.known_enemy_camps().find(|c| c.id == camp_id)
            .map(|c| world.camp_objective(c).map_or(c.center, |part| c.prop_world_pos(&world.terrain, part).to_array())),
        QuestObjective::EndGoblinWar => world.expedition_focus(quest.owner),
        QuestObjective::KhanChallenge => world.khan_leader(quest.owner).and_then(|m| {
            if world.hostile_in_view(m) { return Some(m.pos); }
            world.known_enemy_camps().find(|c| Some(c.id) == m.camp_id).map(|c| c.center)
        }),
        _ => None,
    }.or(quest.focus_pos)
}

//任务横幅在建筑模式中使用紧凑行，保留定位和淡入淡出。
pub fn draw_quest_feedback_banner(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    ui_state: &mut UiState,
    notices: Option<&mut crate::ui_build_designer::Notices>,
    actions: &mut UiActions,
) {
    let Some(banner) = ui_state.quest_banner.clone() else {
        return;
    };
    let screen = ctx.screen_rect();
    let enter = (banner.age / 0.25).clamp(0.0, 1.0);
    let ease_in = 1.0 - (1.0 - enter).powi(3);
    let exit = ((banner.duration - banner.age) / 0.45).clamp(0.0, 1.0);
    let alpha = (ease_in * exit).clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return;
    }
    if screen.width() < 120.0 {
        return;
    }
    let bar_w = (screen.width() - 24.0).clamp(120.0, 500.0).min(screen.width());
    let bar_h = 64.0_f32;
    let icon_protrude = 18.0;
    let target_y = screen.top() + 68.0;
    let pos = Pos2::new(
        screen.center().x - bar_w * 0.5,
        target_y - (1.0 - ease_in) * 28.0,
    );
    let is_warn = banner.accent_rgb[0] > 200 && banner.accent_rgb[1] < 130;
    let bg_path = if is_warn {
        "stonehearth/ui/game/bulletin/bulletin_notification/images/alert_bg_red.png"
    } else {
        "stonehearth/ui/game/bulletin/bulletin_notification/images/alert_bg.png"
    };
    let icon_path = if is_warn {
        "stonehearth/ui/game/bulletin/bulletin_notification/images/alert_icon.png"
    } else if banner.accent_rgb[1] > 220 {
        "stonehearth/ui/game/bulletin/bulletin_notification/images/lvlup_icon.png"
    } else {
        "stonehearth/ui/game/bulletin/bulletin_notification/images/quest_icon.png"
    };
    if let Some(rows) = notices {
        let response = rows.row(ctx, tex, assets, Id::new("sh_quest_feedback_banner"), icon_path,
            &lang::resolve_text(&banner.title), &lang::resolve_text(&banner.subtitle), is_warn, alpha, 1.0);
        if let Some(pos) = banner.focus_pos && response.on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(lang::tr("ui.quest_dialogs.click_location_lens")).clicked() {
            actions.focus_pos = Some(pos);
            actions.extra_sfx.push(SfxKind::UiFocus);
        }
        return;
    }
    let tint = Color32::from_rgba_unmultiplied(255, 255, 255, (255.0 * alpha) as u8);
    let fill = if is_warn {
        Color32::from_rgba_unmultiplied(0x51, 0x2a, 0x25, (242.0 * alpha) as u8)
    } else {
        Color32::from_rgba_unmultiplied(0x31, 0x2f, 0x2f, (242.0 * alpha) as u8)
    };
    let tx_a = (255.0 * alpha) as u8;

    Area::new(Id::new("sh_quest_feedback_banner"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .movable(false)
        .constrain(false)
        .fade_in(false)
        .show(ctx, |ui| {
            let (area_r, _) = ui.allocate_exact_size(Vec2::new(bar_w, bar_h + icon_protrude), Sense::hover());
            let box_r = Rect::from_min_max(Pos2::new(area_r.left(), area_r.top() + icon_protrude), area_r.max);
            ui.painter().rect_filled(box_r.shrink(4.0), 0.0, fill);
            if let Some(bg) = tex.get_or_load_icon(ctx, assets, bg_path) {
                let cuts = [10.0, 10.0, 10.0, 14.0];
                border_image(ui.painter(), box_r, &bg, cuts, cuts, 6.0, tint);
            }
            if let Some(ic) = tex.get_or_load_icon(ctx, assets, icon_path) {
                let ic_r = Rect::from_center_size(Pos2::new(box_r.center().x, box_r.top() + 3.0), Vec2::splat(42.0));
                paint_icon_contain(ui.painter(), ic_r, &ic, tint);
            }
            let title_col = if is_warn {
                Color32::from_rgba_unmultiplied(0xff, 0xc0, 0x00, tx_a)
            } else {
                Color32::from_rgba_unmultiplied(0xff, 0xd0, 0x41, tx_a)
            };
            let text_right = if banner.focus_pos.is_some() {
                (box_r.right() - 94.0).max(box_r.left() + 30.0)
            } else {
                (box_r.right() - 14.0).max(box_r.left() + 30.0)
            };
            let text_clip = Rect::from_min_max(
                Pos2::new(box_r.left() + 14.0, box_r.top() + 14.0),
                Pos2::new(text_right, box_r.bottom() - 6.0),
            );
            let tp = ui.painter().with_clip_rect(text_clip);
            let avail_w = text_clip.width().max(1.0);
            let title_w = tp.layout_no_wrap(lang::resolve_text(&banner.title), control_font(16.0), title_col).size().x;
            let title_size = if title_w > avail_w { (16.0 * (avail_w / title_w)).clamp(11.0, 16.0) } else { 16.0 };
            let sub_col = Color32::from_rgba_unmultiplied(0xe8, 0xe0, 0xce, tx_a);
            let sub_w = tp.layout_no_wrap(banner.subtitle.clone(), FontId::proportional(11.8), sub_col).size().x;
            let sub_size = if sub_w > avail_w { (11.8 * (avail_w / sub_w)).clamp(9.5, 11.8) } else { 11.8 };
            paint_outlined_text(
                &tp,
                Pos2::new(text_clip.center().x, box_r.top() + 26.0),
                Align2::CENTER_CENTER,
                &lang::resolve_text(&banner.title),
                control_font(title_size),
                title_col,
                1.1,
            );
            paint_outlined_text(
                &tp,
                Pos2::new(text_clip.center().x, box_r.top() + 47.0),
                Align2::CENTER_CENTER,
                &lang::resolve_text(&banner.subtitle),
                FontId::proportional(sub_size),
                sub_col,
                1.0,
            );
            if let Some(fpos) = banner.focus_pos {
                let btn_r = Rect::from_min_size(Pos2::new(box_r.right() - 86.0, box_r.top() + 20.0), Vec2::new(72.0, 26.0));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(btn_r));
                if skin_button(&mut child, tex, assets, lang::tr("ui.quest_dialogs.positioning_camera"), btn_r.size(), false).clicked() {
                    actions.focus_pos = Some(fpos);
                    actions.extra_sfx.push(SfxKind::UiFocus);
                }
            }
        });
}

mod immigration;
pub use immigration::draw_immigration_report_dialog;

//定居宣言和晋升诏书各自使用独立窗口，试炼与普通交付共用任务窗口。
pub fn draw_town_upgrade_and_success_dialogs(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    ui_state: &mut UiState,
    owner: u8,
    actions: &mut UiActions,
) {
    if ui_state.show_city_tier_dialog {
        choice::draw(ctx, tex, assets, world, ui_state, owner, actions);
    }
    if let Some(tier) = ui_state.town_tier_success_tier {
        proclamation::draw(ctx, tex, assets, world, ui_state, owner, tier, actions);
    }
}

//按任务类型进入交付、派遣或实时进度窗口。
pub fn draw_active_quest_dialog(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    ui_state: &mut UiState,
    owner: u8,
    tool: &mut crate::ui::ToolMode,
    actions: &mut UiActions,
) {
    let Some(qid) = ui_state.active_quest_id else {
        return;
    };
    let Some(quest) = world.campaigns.active_quests.iter().find(|q| q.id == qid && q.owner == owner) else {
        ui_state.active_quest_id = None;
        return;
    };
    let full_uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    if let QuestObjective::DispatchSelection { mission } = quest.objective {
        dispatch::draw(ctx, tex, assets, world, ui_state, quest, mission, actions);
        return;
    }
    if matches!(quest.objective, QuestObjective::Deliver { .. } | QuestObjective::TownUpgradeTrial { .. }) {
        delivery::draw(ctx, tex, assets, world, ui_state, owner, quest, tool, actions);
        return;
    }
    let bg_path = if matches!(quest.objective, QuestObjective::DispatchTimer { .. }) {
        "stonehearth/ui/game/bulletin/bulletin_dialog/dispatch_quest_dialog/images/requirementBg.png"
    } else {
        "stonehearth/ui/game/bulletin/bulletin_dialog/delivery_quest_dialog/images/requirementBg.png"
    };

    let submit_key = Id::new(("quest_submit", owner, quest.id));
    let pending = submit_pending(ctx, submit_key, world);
    fitted_area(ctx, "sh_active_quest_dialog", Vec2::new(600.0, 480.0), WindowPosition::Centered, |ui, win_r| {
        paint_gui_window(ui.painter(), ctx, tex, assets, win_r, 1.0);
        let close_r = Rect::from_min_size(Pos2::new(win_r.right() - 42.0, win_r.top() + 12.0), Vec2::splat(26.0));
        paint_quest_title(
            ui.painter(),
            ctx,
            tex,
            assets,
            Rect::from_min_size(win_r.min + Vec2::new(14.0, 8.0), Vec2::new(win_r.width() - 28.0, 38.0)),
            close_r.left(),
            &lang::resolve_text(&quest.title),
            16.5,
        );
        if sh_close_button(ui, tex, close_r) {
            ui_state.active_quest_id = None;
            actions.extra_sfx.push(SfxKind::BulletinPageUp);
            return;
        }

        let content_frame = Rect::from_min_max(win_r.min + Vec2::new(20.0, 56.0), win_r.max - Vec2::new(20.0, 60.0));
        if let Some(bg) = tex.get_or_load_icon(ctx, assets, bg_path) {
            ui.painter().image(bg.id(), content_frame, full_uv, Color32::WHITE);
        } else {
            paint_gui_well(ui.painter(), ctx, tex, assets, content_frame);
        }

        ui.push_id(quest.id, |ui| sh_scrolling_child(ui, content_frame.shrink2(Vec2::new(30.0, 22.0)), |ui| {
            ui.horizontal_top(|ui| {
                if !quest.portrait_path.is_empty()
                    && let Some(ic) = tex.get_or_load_icon(ctx, assets, &quest.portrait_path)
                {
                    ui_icon_contain(ui, &ic, Vec2::splat(78.0));
                    ui.add_space(10.0);
                }
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(&lang::resolve_text(&quest.speaker_name))
                            .font(control_font(16.0))
                            .color(Color32::from_rgb(0xff, 0xc0, 0x00)),
                    );
                    ui.label(
                        RichText::new(&lang::resolve_text(&quest.description))
                            .size(13.5)
                            .color(Color32::from_rgb(236, 228, 210)),
                    );
                });
            });
            ui.add_space(12.0);

            match &quest.objective {
                QuestObjective::EndGoblinWar | QuestObjective::KhanChallenge => {
                    let khan = matches!(quest.objective, QuestObjective::KhanChallenge);
                    let progress = if khan { world.khan_status(quest.owner) } else { world.expedition_progress(quest.owner) };
                    ui.label(RichText::new(progress).font(control_font(15.0)).color(Color32::from_rgb(255, 204, 93)));
                    let data = world.resources.vanilla.as_ref().unwrap();
                    let item = if khan {
                        if let Some(leader) = world.khan_leader(quest.owner) && world.hostile_in_view(leader) && !world.hostile_at_truce(leader) {
                            ui.label(lang::trf("ui.quest_dialogs.chief_s_life_value", &[format_args!("{:.0}", leader.hp), format_args!("{:.0}", leader.max_hp)]));
                            quest_parties(ui, tex, assets, world, ui_state, owner, actions, leader.pos,
                                lang::tr("ui.quest_dialogs.attack_chief"), |party_idx| PlayerCommand::SetPartyOrder {
                                    party_idx, citizen_id: None, order_kind: 2, target_pos: leader.pos, target_id: Some(leader.id),
                                });
                        }
                        let gong = world.challenge_gong(quest.owner);
                        if let Some(id) = gong.and_then(|c| c.recipes[world.player_kingdom(quest.owner) as usize]) {
                            let recipe = data.recipes.get(id);
                            let parts = recipe.ingredients.iter().map(|i| format!("{} × {}", i.display_label, i.count))
                                .collect::<Vec<_>>().join(lang::tr("ui.common.list_separator"));
                            ui.label(lang::trf("ui.quest_dialogs.blacksmith_levels_yes", &[format_args!("{}", recipe.level_requirement),
                                format_args!("{}", recipe.recipe_name),
                                format_args!("{parts}")]));
                            if let Some(bench) = recipe.workshop_uri.as_deref().and_then(|uri| world.resources.find(uri)) {
                                ui.label(format!("{} · {}", lang::tr("ui.compendium.workbench"), world.resources.get(bench).display_name));
                            }
                            ui.label(lang::tr("ui.quest_dialogs.we_get_hats_doghead_archers"));
                        }
                        gong.map(|c| c.item)
                    } else {
                        let spec = &data.tribute.aftermath.invasion;
                        ui.label(lang::trf("ui.quest_dialogs.mountain_s_vision_grid_let", &[format_args!("{:.0}", spec.sight)]));
                        world.resources.find(&spec.chime)
                    };
                    if let Some(rid) = item && owner == 0 && world.installation_stock(owner, &world.resources.get(rid).uri) > 0
                        && skin_button(ui, tex, assets, if khan { lang::tr("ui.quest_dialogs.turn_war_around") } else { lang::tr("ui.quest_dialogs.put_mountain_wind_bells") },
                            Vec2::new(154.0, 36.0), false).clicked()
                    {
                        let counts = world.available_fixture_counts(owner);
                        if let Some(i) = counts[rid.0 as usize].iter().position(|&n| n > 0) {
                            let quality = sh_sim::storage::ItemQuality::from_u8(i as u8 + 1);
                            actions.place_stored_item = Some((rid, sh_sim::installation::StockSelection::Quality(quality)));
                            ui_state.active_quest_id = None;
                            actions.clicked_ui = true;
                        }
                    }
                }
                QuestObjective::EndTitanstorm => {
                    ui.label(RichText::new(world.titan_progress()).font(control_font(15.0)).color(Color32::from_rgb(236, 156, 255)));
                    ui.label(lang::tr("ui.quest_dialogs.collecting_evil_roots_killing_tentacles"));
                }
                QuestObjective::DefeatCamp { camp_id, .. } => {
                    let g = world.visible_camp_guards(*camp_id);
                    if let Some(camp) = world.known_enemy_camps().find(|c| c.id == *camp_id) {
                        if let Some(part) = world.camp_objective(camp) {
                            let prop = &camp.props[part];
                            let (label, task) = if let Some((_, minutes)) = world.scout_cage(*camp_id) {
                                (lang::trf("ui.quest_dialogs.wolves_will_hours_then_wake",
                                    &[format_args!("{}", minutes / 60), format_args!("{:02}", minutes % 60)]),
                                    lang::tr("ui.quest_dialogs.broken_cage"))
                            } else {
                                (lang::trf("ui.quest_dialogs.tomb_health",
                                    &[format_args!("{:.0}", prop.hp.ceil()), format_args!("{:.0}", prop.max_hp), format_args!("{g}")]),
                                    lang::tr("ui.quest_dialogs.attack_tomb"))
                            };
                            ui.label(RichText::new(label).font(control_font(16.0)).color(Color32::from_rgb(255, 204, 93)));
                            if prop.hp > 0.0 {
                                let pos = camp.prop_world_pos(&world.terrain, part).to_array();
                                quest_parties(ui, tex, assets, world, ui_state, owner, actions, pos, task,
                                    |party_idx| PlayerCommand::AttackCamp { party_idx, citizen_id: None, camp_id: *camp_id, part: Some(part) });
                            }
                        }
                        if camp.kind == sh_sim::CampKind::UndeadCrypt {
                            ui.label(lang::tr("ui.quest_dialogs.tomb_hint"));
                        } else {
                            let p = camp.alive_props();
                            ui.label(RichText::new(lang::trf("ui.quest_dialogs.clear_target_visible_guard_hearthlings",
                                &[format_args!("{g}"), format_args!("{p}")])).font(control_font(15.0)).color(Color32::from_rgb(255, 168, 92)));
                            ui.add_space(6.0);
                            ui.label(RichText::new(lang::tr("ui.quest_dialogs.after_defeating_all_guards_destroying"))
                                .size(13.0).color(Color32::from_rgb(228, 220, 204)));
                        }
                    }
                }
                QuestObjective::DispatchSelection { .. } | QuestObjective::Deliver { .. }
                | QuestObjective::TownUpgradeTrial { .. } => unreachable!(),
                QuestObjective::DispatchTimer { remaining_hours, total_hours, .. } => {
                    let frac = (1.0 - *remaining_hours / total_hours.max(1.0)).clamp(0.0, 1.0);
                    ui.label(
                        RichText::new(lang::trf("ui.quest_dialogs.work_progress_field_collaboration_remaining", &[format_args!("{remaining_hours:.1}"), format_args!("{total_hours:.0}")]))
                            .font(control_font(15.0))
                            .color(Color32::from_rgb(0xff, 0xd0, 0x41)),
                    );
                    ui.add_space(8.0);
                    vanilla_progress_bar(
                        ui,
                        tex,
                        assets,
                        Vec2::new(ui.available_width().min(460.0), 22.0),
                        frac,
                        VanillaBarStyle::Meter,
                        Some(&format!("{:.0}%", frac * 100.0)),
                    );
                }
                QuestObjective::HuntHerd { remaining_hours, .. } => {
                    ui.label(
                        RichText::new(lang::trf("ui.quest_dialogs.diaspora_remains_active_near_camp", &[format_args!("{remaining_hours:.1}")]))
                            .font(control_font(15.0))
                            .color(Color32::from_rgb(0xff, 0xd0, 0x41)),
                    );
                }
            }
        }));

        let foot_r = Rect::from_min_max(Pos2::new(win_r.left() + 20.0, win_r.bottom() - 52.0), win_r.max - Vec2::new(20.0, 12.0));
        sh_clipped_child(ui, foot_r, |ui| {
            ui.horizontal(|ui| {
                if let Some(fp) = quest_focus(world, quest)
                    && skin_button(ui, tex, assets, lang::tr("ui.quest_dialogs.positioning_camera"), Vec2::new(108.0, 36.0), false).clicked()
                {
                    actions.focus_pos = Some(glam::Vec3::from_array(fp));
                    actions.extra_sfx.push(SfxKind::UiFocus);
                }
                if quest.can_abandon {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let abort = ui.add_enabled_ui(!pending, |ui| icon_skin_button(
                            ui,
                            tex,
                            assets,
                            "stonehearth/ui/common/images/cross.png",
                            lang::tr("ui.quest_dialogs.give_up_commission"),
                            Vec2::new(124.0, 36.0),
                            false,
                        )).inner;
                        if abort.clicked() {
                            mark_submitted(ctx, submit_key, world);
                            actions.player_commands.push(PlayerCommand::AbandonQuest { quest_id: quest.id });
                            ui_state.active_quest_id = None;
                            actions.clicked_ui = true;
                        }
                    });
                }
            });
        });
    });
}

//从任务窗口下达小队命令，移动中的首领按编号追踪，固定目标按营地和部件编号锁定。
fn quest_parties(ui: &mut egui::Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    ui_state: &mut UiState, owner: u8, actions: &mut UiActions, pos: [f32; 3], task: &str,
    order: impl Fn(u8) -> PlayerCommand) {
    ui.horizontal_wrapped(|ui| {
        let mut available = false;
        for (i, party) in world.town(owner).parties.iter().enumerate() {
            let idx = i as u8;
            if !world.citizens.iter().any(|c| c.owner == owner && c.party == Some(idx)
                && c.job.is_combat() && !c.is_incapacitated()) { continue; }
            available = true;
            let label = lang::trf("ui.quest_dialogs.pie", &[format_args!("{}", party.name), format_args!("{task}")]);
            if skin_button(ui, tex, assets, &label, Vec2::new(150.0, 36.0), false).clicked() {
                actions.player_commands.push(order(idx));
                ui_state.selected_party_idx = idx;
                ui_state.active_quest_id = None;
                actions.focus_pos = Some(glam::Vec3::from_array(pos));
                actions.extra_sfx.push(SfxKind::BannerGrab);
                actions.clicked_ui = true;
            }
        }
        if !available { ui.label(lang::tr("ui.quest_dialogs.let_s_start_battle_panel")); }
    });
}

//按当前世界快照生成提交标记，避免同一模拟帧内重复提交任务命令。
type WorldStamp = (u32, u64, u64);

fn world_stamp(world: &GameWorld) -> WorldStamp {
    (world.world_seed, world.rev_world_state, world.tick_count)
}

//检查当前任务或宣言是否已在同一快照提交过命令。
fn submit_pending(ctx: &Context, key: Id, world: &GameWorld) -> bool {
    ctx.data(|d| d.get_temp::<WorldStamp>(key)) == Some(world_stamp(world))
}

//记录当前任务或宣言的提交快照，世界状态推进后自动失效。
fn mark_submitted(ctx: &Context, key: Id, world: &GameWorld) {
    ctx.data_mut(|d| d.insert_temp(key, world_stamp(world)));
}

//标题文字按关闭按钮左侧可用宽度缩放并裁切，避免遮挡关闭按钮。
#[allow(clippy::too_many_arguments)]
fn paint_quest_title(
    painter: &egui::Painter,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    rect: Rect,
    close_left: f32,
    title: &str,
    max_font: f32,
) {
    paint_gui_title(painter, ctx, tex, assets, rect, "", max_font, 1.0);
    let clip_right = (close_left - 8.0).min(rect.right() - 8.0).max(rect.left() + 16.0);
    let clip = Rect::from_min_max(Pos2::new(rect.left() + 10.0, rect.top()), Pos2::new(clip_right, rect.bottom()));
    let max_w = (clip_right - (rect.left() + 14.0)).max(20.0);
    let measured = painter
        .layout_no_wrap(title.to_owned(), control_font(max_font), Color32::from_rgb(0xff, 0xc0, 0x00))
        .size()
        .x;
    let font_size = if measured > max_w {
        (max_font * (max_w / measured.max(1.0))).clamp(12.0, max_font)
    } else {
        max_font
    };
    let clipped = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
    paint_outlined_text(
        &clipped,
        Pos2::new(rect.left() + 14.0, rect.center().y - 1.5),
        Align2::LEFT_CENTER,
        title,
        control_font(font_size),
        Color32::from_rgb(0xff, 0xc0, 0x00),
        1.5,
    );
}

//带左侧小图标（checkmark.png / cross.png）的石质按钮。
fn icon_skin_button(
    ui: &mut egui::Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    icon_path: &str,
    label: &str,
    size: Vec2,
    selected: bool,
) -> egui::Response {
    let resp = skin_button(ui, tex, assets, &format!("     {label}"), size, selected);
    if let Some(ic) = tex.get_or_load_icon(ui.ctx(), assets, icon_path) {
        let ir = Rect::from_center_size(Pos2::new(resp.rect.left() + 20.0, resp.rect.center().y), Vec2::splat(28.0));
        paint_icon_contain(ui.painter(), ir, &ic, Color32::WHITE);
    }
    resp
}
