use sh_assets::i18n as lang;
mod loadout;
pub(crate) mod preparation;
mod veterans;
pub use loadout::draw_loadout_screen;

use egui::{Align2, Color32, Context, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::embark::RosterLocks;
use sh_sim::{
    CitizenGender, CitizenRace, EmbarkConfig, HumanAppearanceSpec, OutfitStyle,
    RosterMember,
};

use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_character_sheet::{trait_description, trait_rows, trait_tooltip};
use crate::ui_shell_kit::{
    Stage1080, paint_highlight_corners, paint_icon_contain, paint_nine_slice, paint_outlined_text,
    sh_clipped_child, sh_flat_button, sh_green_button, ui_icon_contain,
};

//按开局名册的手绘桌面坐标排列居民。
pub fn draw_roster_screen(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    ui_state: &mut UiState,
    embark: &mut EmbarkConfig,
    settings: &mut crate::settings::GameSettings,
    guest: bool,
    actions: &mut UiActions,
) {
    let full_uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

    Stage1080::show_page(ctx, "embark_roster", |ui, stage| {
            let s = stage.scale;
            //绘制名册桌面背景。
            stage.paint_backdrop(ui.painter());
            if let Some(bg) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/select_roster/images/bg.png") {
                stage.paint_canvas(ui.painter(), &bg);
            }

            //显示标题、派系摘要和返回按钮。
            let faction_hint = match embark.kingdom {
                sh_sim::KingdomKind::Ascendancy => lang::tr("ui.roster.will_2"),
                sh_sim::KingdomKind::RayyasChildren => lang::tr("ui.roster.mind_2"),
                sh_sim::KingdomKind::NorthernAlliance => lang::tr("ui.roster.body_2"),
            };
            paint_outlined_text(
                ui.painter(),
                stage.pos(20.0, 20.0),
                Align2::LEFT_TOP,
                &lang::trf("ui.roster.customize_party", &[format_args!("{}", embark.kingdom_name(&assets.vanilla)),
                        format_args!("{}", assets.resources.biome_label(embark.biome)),
                        format_args!("{}", faction_hint)]),
                stage.font(30.0),
                Color32::from_rgb(0xff, 0xc0, 0x00),
                (2.0 * s).max(1.0),
            );
            paint_outlined_text(ui.painter(), stage.pos(1650.0, 38.0), Align2::RIGHT_CENTER,
                embark.game_mode.label(), stage.font(24.0), Color32::from_rgb(255, 222, 148), (2.0 * s).max(1.0));
            if sh_green_button(ui, ctx, tex, assets, stage.rect(1686.0, 14.0, 206.0, 48.0), lang::tr("ui.roster.return_title"), 19.0 * s, s).clicked() {
                ui_state.quit_request = Some(crate::ui_settings::QuitTarget::Menu);
                actions.small_click = true;
            }
            ui.scope_builder(egui::UiBuilder::new().max_rect(stage.rect(860.0, 14.0, 520.0, 48.0)), |ui| {
                if guest {
                    ui.label(RichText::new(lang::tr("ui.roster.multiplayer_confirm_party_supplies_settle")).color(Color32::WHITE));
                } else {
                    ui_state.crew_picker.select(ui, embark);
                }
            });

            //右下空位显示队伍规模和翻页键，只为当前页生成肖像。
            let selected = &mut ui_state.selected_roster_idx;
            let controls = stage.rect(596.0, 655.0, 476.0, 197.0);
            roster_controls(ui, tex, assets, controls, embark, guest, selected, actions);
            let veterans = embark.reembark_crew.as_ref().map_or(&[][..], |crew| crew.citizens.as_slice());
            let newcomers = embark.roster.len().saturating_sub(veterans.len());
            ui_state.selected_roster_idx = ui_state.selected_roster_idx.min(newcomers.saturating_sub(1));
            let mut reroll_target: Option<usize> = None;
            let first = ui_state.selected_roster_idx / PAGE_SIZE * PAGE_SIZE;
            for idx in first..(first + PAGE_SIZE).min(embark.roster.len()) {
                let col = ((idx - first) % 2) as f32;
                let row = ((idx - first) / 2) as f32;
                let cx = 76.0 + col * 520.0;
                let cy = 153.0 + row * 251.0;
                let card_rect = stage.rect(cx, cy, 476.0, 197.0);
                if idx >= newcomers {
                    veterans::card(ui, tex, assets, card_rect, s, &veterans[idx - newcomers]);
                    continue;
                }
                let is_sel = idx == ui_state.selected_roster_idx;
                let clicked = draw_roster_entry_card(
                    ui,
                    ctx,
                    tex,
                    assets,
                    card_rect,
                    s,
                    &mut embark.roster[idx],
                    is_sel,
                    &mut reroll_target,
                    idx,
                    actions,
                );
                if clicked {
                    ui_state.selected_roster_idx = idx;
                    actions.small_click = true;
                }
            }
            if let Some(r_idx) = reroll_target {
                embark.reroll_one(r_idx, &assets.vanilla);
                actions.play_reroll = true;
            }

            //将外观选项限制在右上方的羊皮框内。
            let mut randomize_sel = false;
            let sel_idx = ui_state.selected_roster_idx;
            if let Some(m) = embark.roster[..newcomers].get_mut(sel_idx) {
                // 大号体素肖像（148×148 + 白边 4px）
                let port_rect = stage.rect(1176.0, 140.0, 148.0, 148.0);
                if let Some(pbg) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/select_roster/images/portrait_bg.png") {
                    ui.painter().image(pbg.id(), port_rect, full_uv, Color32::WHITE);
                }
                if let Some(pt) = tex.get_or_render_member_portrait(
                    ctx,
                    assets,
                    m.race,
                    m.outfit_style,
                    m.appearance_id(),
                    m.extra_traits.iter().any(|t| t == "stonehearth:traits:magnificent_beard"),
                ) {
                    ui.painter().image(pt.id(), port_rect.shrink(4.0 * s), full_uv, Color32::WHITE);
                }
                ui.painter().rect_stroke(
                    port_rect,
                    0.0,
                    Stroke::new((4.0 * s).max(2.0), Color32::WHITE),
                    egui::StrokeKind::Inside,
                );

                //锁住姓名与外观后仍可重掷属性，女性跳过不可编辑的胡须。
                let all_locks = RosterLocks {
                    face_hair: m.gender != CitizenGender::Female,
                    ..RosterLocks::ALL
                };
                if !m.locked && m.option_locks != all_locks {
                    let rect = stage.rect(1138.0,89.0,58.0,62.0);
                    if let Some(bg) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/select_roster/images/button_light_blue.png") {
                        paint_nine_slice(ui.painter(), rect, &bg, [8.0,8.0,8.0,14.0], s, Color32::WHITE);
                    }
                    if let Some(lock) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/select_roster/images/unlock.png") {
                        paint_icon_contain(ui.painter(), Rect::from_center_size(rect.center(), egui::vec2(30.0, 41.0) * s), &lock, Color32::WHITE);
                    }
                    if ui.allocate_rect(rect,Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(lang::tr("ui.roster.lock_name_appearance")).clicked() {
                        m.option_locks = all_locks;
                        actions.small_click = true;
                    }
                }
                let name_rect = stage.rect(1359.0,135.0,417.0,42.0);
                edit_name(ui, name_rect, ("detail_name",sel_idx), m, 24.0*s);
                if preparation::button(ui, tex, assets, stage.rect(1180.0, 960.0, 354.0, 65.0), "prepare_carefully.person") {
                    ui_state.preparation = Some(preparation::Editor::Member {
                        index: sel_idx, draft: m.clone(), search: String::new(), preset: Default::default(),
                    });
                    actions.small_click = true;
                }
                if option_lock(ui,ctx,tex,assets,stage.rect(1782.0,143.0,24.0,31.0),&mut m.option_locks.name,m.locked,lang::tr("ui.roster.name")) {
                    actions.small_click = true;
                }

                //性别切换大图标按钮（带悬停微微上浮反馈）
                let fem_r = stage.rect(1182.0, 298.0, 58.0, 62.0);
                let male_r = stage.rect(1256.0, 298.0, 58.0, 62.0);
                let fem_resp = ui.allocate_rect(fem_r, Sense::click());
                let female_only = m.race.female_only(&assets.vanilla);
                let male_resp = ui.allocate_rect(male_r, if female_only { Sense::hover() } else { Sense::click() });
                let fem_h = ui.ctx().animate_bool(fem_resp.id.with("fem_h"), fem_resp.hovered() && !m.locked);
                let male_h = ui.ctx().animate_bool(male_resp.id.with("male_h"), male_resp.hovered() && !m.locked && !female_only);
                if (fem_resp.hovered() || male_resp.hovered() && !female_only) && !m.locked {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let fem_p = if m.gender == CitizenGender::Female {
                    "stonehearth/ui/shell/select_roster/images/female_selected.png"
                } else {
                    "stonehearth/ui/shell/select_roster/images/female_selectable.png"
                };
                let male_p = if m.gender == CitizenGender::Male {
                    "stonehearth/ui/shell/select_roster/images/male_selected.png"
                } else {
                    "stonehearth/ui/shell/select_roster/images/male_selectable.png"
                };
                if let Some(t) = tex.get_or_load_icon(ctx, assets, fem_p) {
                    paint_icon_contain(ui.painter(), fem_r.translate(Vec2::new(0.0, -2.5 * s * fem_h)), &t, Color32::WHITE);
                }
                if fem_resp.clicked() && !m.locked {
                    m.gender = CitizenGender::Female;
                    m.hair_style %= HumanAppearanceSpec::FEMALE_HAIR_COUNT;
                    m.face_hair = 0;
                    m.option_locks.face_hair = false;
                    actions.small_click = true;
                }
                if !female_only && let Some(t) = tex.get_or_load_icon(ctx, assets, male_p) {
                    paint_icon_contain(ui.painter(), male_r.translate(Vec2::new(0.0, -2.5 * s * male_h)), &t, Color32::WHITE);
                }
                if male_resp.clicked() && !m.locked && !female_only {
                    m.gender = CitizenGender::Male;
                    m.hair_style %= HumanAppearanceSpec::MALE_HAIR_COUNT;
                    actions.small_click = true;
                }

                //随机生成当前居民的外观。
                let is_female = m.gender == CitizenGender::Female;
                let rand_r = stage.rect(1174.0, 368.0, 162.0, 58.0);
                let custom = matches!(m.race, CitizenRace::Custom(_));
                let can_randomize = !m.locked && if custom { !m.option_locks.hair } else { !m.option_locks.all_appearance_locked(m.gender) };
                let rand_resp = ui.allocate_rect(rand_r, if can_randomize { Sense::click() } else { Sense::hover() });
                let rand_h = ui.ctx().animate_bool(rand_resp.id.with("rand_h"), rand_resp.hovered() && can_randomize);
                if rand_resp.hovered() && can_randomize {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if let Some(dice) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/select_roster/images/single_reroll.png") {
                    let dr = Rect::from_min_size(rand_r.min, Vec2::new(50.0 * s, 58.0 * s))
                        .expand(2.5 * s * rand_h);
                    paint_icon_contain(ui.painter(), dr, &dice, Color32::WHITE);
                }
                ui.painter().text(
                    Pos2::new(rand_r.left() + 58.0 * s, rand_r.center().y),
                    Align2::LEFT_CENTER,
                    lang::tr("ui.roster.randomize_appearance"),
                    stage.font(18.0),
                    if rand_h > 0.3 { Color32::from_rgb(122, 0, 0) } else { Color32::from_rgb(24, 18, 12) },
                );
                if rand_resp.clicked() && can_randomize {
                    randomize_sel = true;
                }

                //在右侧排列发型、胡须、肤色和发色四项设置。
                let mut hair_count = if is_female { HumanAppearanceSpec::FEMALE_HAIR_COUNT } else { HumanAppearanceSpec::MALE_HAIR_COUNT } as i32;
                if let CitizenRace::Custom(i) = m.race {
                    hair_count = hair_count.min(assets.vanilla.races.defs[i as usize].bodies.len() as i32);
                }
                let hair_idx = (m.hair_style as i32).rem_euclid(hair_count);
                let hair_label = if custom {
                    (hair_idx + 1).to_string()
                } else if hair_idx == 0 {
                    lang::tr("ui.roster.none").to_string()
                } else {
                    format!("{hair_idx}")
                };
                let hair_delta = draw_light_blue_stepper(
                    ui,
                    ctx,
                    tex,
                    assets,
                    stage.rect(1354.0, 192.0, 194.0, 46.0),
                    s,
                    &hair_label,
                    lang::tr("ui.roster.hairstyle"),
                    !m.locked,
                );
                if hair_delta != 0 {
                    m.hair_style = (hair_idx + hair_delta).rem_euclid(hair_count) as u8;
                    m.option_locks.hair = true;
                    actions.small_click = true;
                }
                if option_lock(ui, ctx, tex, assets, stage.rect(1552.0, 199.0, 24.0, 31.0), &mut m.option_locks.hair, m.locked, lang::tr("ui.roster.hairstyle")) {
                    actions.small_click = true;
                }

                if !custom {
                    let fh_count = HumanAppearanceSpec::MALE_FACE_HAIR_COUNT as i32;
                    let fh_label = if is_female {
                        lang::tr("ui.roster.none")
                    } else {
                        lang::tr(HumanAppearanceSpec::MALE_FACE_HAIR_LABELS[m.face_hair as usize % HumanAppearanceSpec::MALE_FACE_HAIR_COUNT as usize])
                    };
                    let fh_delta = draw_light_blue_stepper(
                        ui,
                        ctx,
                        tex,
                        assets,
                        stage.rect(1588.0, 192.0, 194.0, 46.0),
                        s,
                        fh_label,
                        lang::tr("ui.roster.facial_hair"),
                        !m.locked && !is_female,
                    );
                    if fh_delta != 0 && !is_female {
                        m.face_hair = ((m.face_hair as i32 + fh_delta).rem_euclid(fh_count)) as u8;
                        m.option_locks.face_hair = true;
                        actions.small_click = true;
                    }
                    if option_lock(ui, ctx, tex, assets, stage.rect(1786.0, 199.0, 24.0, 31.0), &mut m.option_locks.face_hair, m.locked || is_female, lang::tr("ui.roster.facial_hair")) {
                        actions.small_click = true;
                    }

                    let skin_count = HumanAppearanceSpec::SKIN_COLOR_COUNT as i32;
                    let skin_label = lang::tr(HumanAppearanceSpec::SKIN_LABELS[m.skin_color as usize % HumanAppearanceSpec::SKIN_COLOR_COUNT as usize]);
                    let skin_delta = draw_light_blue_stepper(
                        ui,
                        ctx,
                        tex,
                        assets,
                        stage.rect(1354.0, 276.0, 194.0, 46.0),
                        s,
                        skin_label,
                        lang::tr("ui.roster.skin_tone"),
                        !m.locked,
                    );
                    if skin_delta != 0 {
                        m.skin_color = ((m.skin_color as i32 + skin_delta).rem_euclid(skin_count)) as u8;
                        m.option_locks.skin_color = true;
                        actions.small_click = true;
                    }
                    if option_lock(ui, ctx, tex, assets, stage.rect(1552.0, 283.0, 24.0, 31.0), &mut m.option_locks.skin_color, m.locked, lang::tr("ui.roster.skin_tone")) {
                        actions.small_click = true;
                    }

                    let hcol_count = HumanAppearanceSpec::HAIR_COLOR_COUNT as i32;
                    let hcol_label = lang::tr(HumanAppearanceSpec::HAIR_COLOR_LABELS[m.hair_color as usize % HumanAppearanceSpec::HAIR_COLOR_COUNT as usize]);
                    let hcol_delta = draw_light_blue_stepper(
                        ui,
                        ctx,
                        tex,
                        assets,
                        stage.rect(1588.0, 276.0, 194.0, 46.0),
                        s,
                        hcol_label,
                        lang::tr("ui.roster.hair_color"),
                        !m.locked,
                    );
                    if hcol_delta != 0 {
                        m.hair_color = ((m.hair_color as i32 + hcol_delta).rem_euclid(hcol_count)) as u8;
                        m.option_locks.hair_color = true;
                        actions.small_click = true;
                    }
                    if option_lock(ui, ctx, tex, assets, stage.rect(1786.0, 283.0, 24.0, 31.0), &mut m.option_locks.hair_color, m.locked, lang::tr("ui.roster.hair_color")) {
                        actions.small_click = true;
                    }
                }

                //当前居民的种族、装束及属性预览。
                let extra_box = stage.rect(1352.0, 362.0, 468.0, 82.0);
                sh_clipped_child(ui, extra_box, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(!m.locked, |ui| {
                            if ui.small_button(lang::trf("ui.roster.race", &[format_args!("{}", m.race.label(&assets.vanilla))])).clicked() {
                                let race = assets.vanilla.races.choices().find(|r| r.index() > m.race.index())
                                    .unwrap_or(CitizenRace::Human);
                                m.set_race(race, &assets.vanilla);
                                actions.small_click = true;
                            }
                            if !matches!(m.race, CitizenRace::Custom(_)) && ui.small_button(lang::trf("ui.roster.outfit", &[format_args!("{}", m.outfit_style.label())])).clicked() {
                                let nxt = (m.outfit_style as usize + 1) % OutfitStyle::ALL.len();
                                m.outfit_style = OutfitStyle::ALL[nxt];
                                actions.small_click = true;
                            }
                        });
                    });
                    ui.add_space(stage.px(4.0));
                    ui.label(
                        RichText::new(lang::trf("ui.roster.total_attributes_speed_default_outfit", &[format_args!("{}", m.initial_attributes(&assets.resources).into_iter().map(u16::from).sum::<u16>()),
                                format_args!("{:.2}", m.computed_move_speed(&assets.resources)),
                                format_args!("{}", embark.kingdom.default_outfit_style().label())]))
                        .size(stage.px(15.0))
                        .color(Color32::from_rgb(46, 86, 42)),
                    );
                });

                //在右下角滚动显示特质说明。
                let traits_rect = stage.rect(1174.0, 488.0, 638.0, 428.0);
                sh_clipped_child(ui, traits_rect, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.label(
                            RichText::new(lang::tr("ui.roster.traits"))
                                .size(stage.px(24.0))
                                .strong()
                                .color(Color32::from_rgb(28, 20, 12)),
                        );
                        ui.add_space(stage.px(12.0));
                        for (name, description, icon) in trait_rows(&m.traits, &m.extra_traits, assets) {
                            ui.horizontal(|ui| {
                                if let Some(ic) = icon.and_then(|path| tex.get_or_load_icon(ctx, assets, path)) {
                                    ui_icon_contain(ui, &ic, Vec2::new(stage.px(66.0), stage.px(44.0)));
                                }
                                ui.add_space(stage.px(10.0));
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(name)
                                            .size(stage.px(21.0))
                                            .strong()
                                            .color(Color32::from_rgb(38, 26, 14)),
                                    );
                                    ui.label(
                                        RichText::new(trait_description(description, &m.name))
                                            .size(stage.px(17.5))
                                            .color(Color32::from_rgb(56, 44, 28)),
                                    );
                                });
                            });
                            ui.add_space(stage.px(14.0));
                        }
                    });
                });
            }
            if randomize_sel {
                embark.reroll_appearance(ui_state.selected_roster_idx, &assets.vanilla);
                actions.play_reroll = true;
            }

            //整队重掷的骰子和文字共享点击区。
            let reroll_party_r = stage.rect(708.0, 906.0, 441.0, 150.0);
            let rp_resp = ui.allocate_rect(reroll_party_r, Sense::click());
            let rp_h = ui.ctx().animate_bool(rp_resp.id.with("party_rr_h"), rp_resp.hovered());
            if rp_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            paint_outlined_text(
                ui.painter(),
                Pos2::new(reroll_party_r.left() + 250.0 * s, reroll_party_r.top() + 54.0 * s),
                Align2::RIGHT_CENTER,
                lang::tr("ui.roster.reroll_all"),
                crate::ui_game_skin::control_font(28.0*s),
                if rp_h > 0.3 { Color32::from_rgb(0xff, 0xe5, 0x35) } else { Color32::from_rgb(0xf5, 0xee, 0xd6) },
                (1.6 * s).max(1.0),
            );
            if let Some(pd) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/select_roster/images/party_reroll.png") {
                let d_rect = Rect::from_min_size(
                    Pos2::new(reroll_party_r.left() + 274.0 * s, reroll_party_r.top()),
                    Vec2::new(167.0 * s, 150.0 * s),
                )
                .expand(4.0 * s * rp_h);
                paint_icon_contain(ui.painter(), d_rect, &pd, Color32::WHITE);
            }
            if rp_resp.clicked() {
                embark.reroll_unlocked(&assets.vanilla);
                actions.play_reroll = true;
            }

            //客机已加入共享地图，不能通过故事书重选世界。
            if !guest && sh_green_button(ui, ctx, tex, assets, stage.rect(54.0, 1000.0, 212.0, 60.0), lang::tr("ui.roster.back_story"), 21.0 * s, s).clicked() {
                actions.goto_story = true;
                actions.closed_menu = true;
            }
            let invalid = guest && embark.roster.iter().any(|m| m.name.trim().is_empty()
                || m.name.chars().count() > 40 || m.name.chars().any(char::is_control));
            if sh_flat_button(
                ui,
                ctx,
                tex,
                assets,
                stage.rect(1601.0, 951.0, 274.0, 78.0),
                if invalid { lang::tr("ui.roster.names_must_characters") } else { lang::tr("ui.roster.accept_roster") },
                28.0 * s,
                s,
                !invalid,
            )
            .clicked() && !invalid
            {
                actions.goto_loadout = true;
                actions.extra_sfx.push(crate::audio::SfxKind::UiEmbark);
            }
        });
    preparation::draw(ctx, tex, assets, ui_state, embark, settings, actions);
}

const PAGE_SIZE: usize = 5;

//切换规模不动保留的成员，翻页后选中该页首名开拓者。
#[allow(clippy::too_many_arguments)]
fn roster_controls(ui: &mut egui::Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect,
    embark: &mut EmbarkConfig, guest: bool, selected: &mut usize, actions: &mut UiActions) {
    use crate::ui_game_skin::skin_button;
    crate::ui_shell_kit::paint_gui_well(ui.painter(), ui.ctx(), tex, assets, rect);
    sh_clipped_child(ui, rect.shrink2(egui::vec2(18.0, 12.0)), |ui| {
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
            let count = embark.roster.len();
            ui.label(RichText::new(lang::trf("ui.roster.party", &[format_args!("{count}")]))
                .size(23.0).strong().color(Color32::from_rgb(255, 220, 136)));
            if !guest {
                ui.horizontal(|ui| {
                    for size in EmbarkConfig::SIZES {
                        let label = lang::trf("ui.settings.hearthlings", &[format_args!("{size}")]);
                        if skin_button(ui, tex, assets, &label, Vec2::new(140.0, 52.0), count == size).clicked() && count != size {
                            embark.set_colony_scale(size, &assets.vanilla);
                            *selected = (*selected).min(size - 1);
                            actions.small_click = true;
                        }
                    }
                });
            }
            let pages = embark.roster.len().div_ceil(PAGE_SIZE);
            if pages > 1 {
                let page = *selected / PAGE_SIZE;
                ui.horizontal(|ui| {
                    let button = Vec2::new(140.0, 48.0);
                    if ui.add_enabled_ui(page > 0, |ui| skin_button(ui, tex, assets, lang::tr("ui.roster.previous_page"), button, false)).inner.clicked() {
                        *selected = (page - 1) * PAGE_SIZE;
                        actions.small_click = true;
                    }
                    ui.add_sized([140.0, 48.0], egui::Label::new(RichText::new(format!("{} / {pages}", page + 1)).size(20.0)));
                    if ui.add_enabled_ui(page + 1 < pages, |ui| skin_button(ui, tex, assets, lang::tr("ui.roster.next_page"), button, false)).inner.clicked() {
                        *selected = (page + 1) * PAGE_SIZE;
                        actions.small_click = true;
                    }
                });
            }
        });
    });
}

//单张居民名片按全队索引保存名字和重掷状态。
#[allow(clippy::too_many_arguments)]
fn draw_roster_entry_card(
    ui: &mut egui::Ui,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    rect: Rect,
    scale: f32,
    m: &mut RosterMember,
    selected: bool,
    reroll_target: &mut Option<usize>,
    idx: usize,
    actions: &mut UiActions,
) -> bool {
    let full_uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let card_resp = ui.allocate_rect(rect, Sense::click());
    card_resp.context_menu(|ui| {
        let label = if m.locked { lang::tr("ui.roster.allow_rerolling_hearthling") } else { lang::tr("ui.roster.keep_hearthling") };
        if crate::ui_game_skin::skin_button(ui,tex,assets,label,egui::vec2(175.0,39.0),false).clicked() {
            m.locked = !m.locked;
            actions.small_click = true;
            ui.close_menu();
        }
    });
    let hover_t = ui.ctx().animate_bool(card_resp.id.with("rcard_h"), card_resp.hovered());
    if card_resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let p = ui.painter();

    //名片暖褐底色（#AA9C7A，悬停柔和提亮）与深框（#535046）
    let bg_col = Color32::from_rgb(
        (0xaa as f32 + hover_t * 14.0) as u8,
        (0x9c as f32 + hover_t * 14.0) as u8,
        (0x7a as f32 + hover_t * 12.0) as u8,
    );
    p.rect_filled(rect, 0.0, bg_col);
    p.rect_stroke(
        rect,
        0.0,
        Stroke::new((2.0 * scale).max(1.0), Color32::from_rgb(0x53, 0x50, 0x46)),
        egui::StrokeKind::Inside,
    );
    if selected {
        paint_highlight_corners(p, ctx, tex, assets, rect, scale);
    }
    let cp = p.with_clip_rect(rect.shrink(2.0 * scale));

    // 左侧 120×120 真实体素肖像（portrait_bg.png + 3D 体素头像）
    let port_r = Rect::from_min_size(
        Pos2::new(rect.left() + 12.0 * scale, rect.top() + 11.0 * scale),
        Vec2::splat(122.0 * scale),
    );
    if let Some(pbg) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/select_roster/images/portrait_bg.png") {
        cp.image(pbg.id(), port_r, full_uv, Color32::WHITE);
    }
    if let Some(pt) = tex.get_or_render_member_portrait(
        ctx,
        assets,
        m.race,
        m.outfit_style,
        m.appearance_id(),
        m.extra_traits.iter().any(|t| t == "stonehearth:traits:magnificent_beard"),
    ) {
        cp.image(pt.id(), port_r.shrink(3.0 * scale), full_uv, Color32::WHITE);
    }

    //让属性数值靠齐徽章右下角。
    let stat_origin = Pos2::new(rect.left() + 161.0 * scale, rect.top() + 57.0 * scale);
    let stats_img_r = Rect::from_min_size(stat_origin, Vec2::new(170.0 * scale, 47.8 * scale));
    if let Some(sbg) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/select_roster/images/stats_bg.png") {
        paint_icon_contain(p, stats_img_r, &sbg, Color32::WHITE);
    }
    let [mind, body, spirit] = m.initial_attributes(&assets.resources);
    let stat_cols = [
        (mind, lang::tr("ui.roster.mind"), Color32::from_rgb(0x4b, 0xf6, 0x00), 50.0, 26.0),
        (body, lang::tr("ui.roster.body"), Color32::from_rgb(0xff, 0x40, 0x5b), 114.0, 86.0),
        (spirit, lang::tr("ui.roster.spirit"), Color32::from_rgb(0x00, 0xb9, 0xf6), 166.0, 144.0),
    ];
    for (val, lbl, col, num_rx, lbl_cx) in stat_cols {
        paint_outlined_text(
            p,
            Pos2::new(stat_origin.x + num_rx * scale, stat_origin.y + 34.0 * scale),
            Align2::RIGHT_CENTER,
            &val.to_string(),
            crate::ui_game_skin::control_font(25.0 * scale),
            col,
            (2.0 * scale).max(1.4),
        );
        p.text(
            Pos2::new(stat_origin.x + lbl_cx * scale, stat_origin.y + 57.0 * scale),
            Align2::CENTER_CENTER,
            lbl,
            FontId::proportional(13.5 * scale),
            Color32::from_rgb(20, 16, 12),
        );
    }

    //特质图标保持 3:2 的宽高比。
    let line_y = rect.top() + 138.0 * scale;
    p.line_segment(
        [Pos2::new(rect.left() + 148.0 * scale, line_y), Pos2::new(rect.right() - 16.0 * scale, line_y)],
        Stroke::new(1.0_f32, Color32::from_rgb(0x7b, 0x75, 0x5e)),
    );
    for (ti, (name, description, icon)) in trait_rows(&m.traits, &m.extra_traits, assets).enumerate() {
        let tr_r = Rect::from_min_size(
            Pos2::new(rect.left() + 12.0 * scale + ti as f32 * 56.0 * scale, rect.top() + 148.0 * scale),
            Vec2::new(51.0 * scale, 34.0 * scale),
        );
        if let Some(ic) = icon.and_then(|path| tex.get_or_load_icon(ctx, assets, path)) {
            paint_icon_contain(ui.painter(), tr_r, &ic, Color32::WHITE);
        }
        trait_tooltip(ui.allocate_rect(tr_r, Sense::hover()), &m.name, name, description);
    }

    let name_rect = Rect::from_min_size(rect.min+egui::vec2(144.0,10.0)*scale, egui::vec2(284.0,43.0)*scale);
    let name_clicked = edit_name(ui, name_rect, ("card_name",idx), m, 28.0*scale);
    if m.locked || m.option_locks != RosterLocks::default() {
        let lock_rect = Rect::from_min_size(rect.min+egui::vec2(118.0,4.0)*scale, egui::vec2(24.0,31.0)*scale);
        if let Some(icon) = tex.get_or_load_icon(ctx,assets,"stonehearth/ui/shell/select_roster/images/lock.png") {
            ui.painter().image(icon.id(),lock_rect,full_uv,Color32::WHITE);
        }
        if ui.allocate_rect(lock_rect,Sense::click()).on_hover_text(lang::tr("ui.roster.unlock_hearthling")).clicked() {
            m.locked = false;
            m.option_locks = RosterLocks::default();
            actions.small_click = true;
            return false;
        }
    }

    // 右上角单人重掷骰子（single_reroll_2d.png）
    let dice_r = Rect::from_min_size(
        Pos2::new(rect.left() + 437.0 * scale, rect.top() + 9.0 * scale),
        Vec2::new(30.0 * scale, 34.0 * scale),
    );
    if !m.locked {
        if let Some(dt) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/select_roster/images/single_reroll_2d.png") {
            paint_icon_contain(ui.painter(), dice_r, &dt, Color32::WHITE);
        }
        if ui.allocate_rect(dice_r, Sense::click()).on_hover_text(lang::tr("ui.roster.reroll_hearthling")).clicked() {
            *reroll_target = Some(idx);
            return false;
        }
    }

    card_resp.clicked() || name_clicked
}

//两个姓名输入框写回同一名居民，固定子容器标识避免锁按钮显隐导致输入失焦。
fn edit_name(ui: &mut egui::Ui, rect: Rect, id: (&str,usize), member: &mut RosterMember, font: f32) -> bool {
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let response = child.add(egui::TextEdit::singleline(&mut member.name).id_salt(id).frame(false)
        .interactive(!member.locked).desired_width(rect.width()).font(crate::ui_game_skin::control_font(font))
        .text_color(Color32::from_rgb(24,18,12)));
    if response.changed() { member.option_locks.name = true; }
    response.clicked()
}

//显示和切换单个姓名或外观选项的锁，冻结的居民只显示状态。
#[allow(clippy::too_many_arguments)]
fn option_lock(ui: &mut egui::Ui, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect,
    locked: &mut bool, frozen: bool, label: &str) -> bool {
    let response = ui.allocate_rect(rect, if frozen { Sense::hover() } else { Sense::click() });
    let path = if *locked { "stonehearth/ui/shell/select_roster/images/lock.png" }
        else { "stonehearth/ui/shell/select_roster/images/unlock.png" };
    if let Some(icon) = tex.get_or_load_icon(ctx,assets,path) {
        let alpha = if frozen { 128 } else if *locked { 255 } else if response.hovered() { 204 } else { 153 };
        ui.painter().image(icon.id(),rect,Rect::from_min_max(Pos2::ZERO,Pos2::new(1.0,1.0)),Color32::from_white_alpha(alpha));
    }
    let text = if *locked { lang::tr("ui.roster.unlock") } else { lang::tr("ui.roster.keep_when_rerolling") };
    if response.on_hover_text(format!("{text} · {label}")).clicked() {
        *locked = !*locked;
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn draw_light_blue_stepper(
    ui: &mut egui::Ui,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    rect: Rect,
    scale: f32,
    value_text: &str,
    label_below: &str,
    enabled: bool,
) -> i32 {
    let tint = if enabled { Color32::WHITE } else { Color32::from_rgba_unmultiplied(180, 180, 180, 160) };
    if let Some(lb) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/select_roster/images/button_light_blue.png") {
        paint_nine_slice(ui.painter(), rect, &lb, [8.0, 8.0, 8.0, 14.0], scale, tint);
    } else {
        ui.painter().rect_filled(rect, 3.0, Color32::from_rgb(76, 134, 178));
    }

    let dec_r = Rect::from_min_size(
        Pos2::new(rect.left() + 8.0 * scale, rect.top() + 9.0 * scale),
        Vec2::new(22.0 * scale, 34.0 * scale),
    );
    let inc_r = Rect::from_min_size(
        Pos2::new(rect.right() - 30.0 * scale, rect.top() + 9.0 * scale),
        Vec2::new(22.0 * scale, 34.0 * scale),
    );
    if let Some(d) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/select_roster/images/decrement_button.png") {
        paint_icon_contain(ui.painter(), dec_r, &d, tint);
    }
    if let Some(i) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/select_roster/images/increment_button.png") {
        paint_icon_contain(ui.painter(), inc_r, &i, tint);
    }

    paint_outlined_text(
        ui.painter(),
        rect.center() - Vec2::new(0.0, 2.0 * scale),
        Align2::CENTER_CENTER,
        value_text,
        crate::ui_game_skin::control_font(24.0*scale),
        Color32::WHITE,
        (1.3 * scale).max(1.0),
    );
    ui.painter().text(
        Pos2::new(rect.center().x, rect.bottom() + 14.0 * scale),
        Align2::CENTER_CENTER,
        label_below,
        FontId::proportional(15.5*scale),
        Color32::from_rgb(24, 18, 12),
    );

    if !enabled {
        return 0;
    }
    let mut delta = 0;
    if ui.allocate_rect(dec_r, Sense::click()).clicked() {
        delta -= 1;
    }
    if ui.allocate_rect(inc_r, Sense::click()).clicked() {
        delta += 1;
    }
    delta
}
