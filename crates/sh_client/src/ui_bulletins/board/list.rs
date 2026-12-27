use sh_assets::i18n as lang;
use super::*;
use crate::ui_game_skin::skin_tab;

//通知和贸易任务各自保存位置、搜索词与页签，查看列表不会自动答复。
pub(crate) fn draw_list(
    ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, owner: u8,
    toasts: &[ModToast], state: &mut UiState, actions: &mut UiActions,
) {
    let screen = ctx.available_rect();
    let top_safe = top_safe_margin(screen, 360.0);
    let bottom_safe = 20.0;
    let size = vec2(
        588.0_f32.min((screen.width() - 20.0).max(360.0)),
        (screen.height() - top_safe - bottom_safe).clamp(320.0, 602.0),
    );
    let min_y = screen.top() + top_safe;
    let max_y = (screen.bottom() - size.y - bottom_safe).max(min_y);
    let start = pos2(
        (screen.right() - size.x - 10.0).max(screen.left() + 10.0),
        (screen.top() + 330.0).clamp(min_y, max_y),
    );
    let assignments = state.open_submenu == Some(crate::ui::StartSubMenu::Assignments);
    let page = usize::from(assignments);
    let (name, title, tabs): (_, _, &[Group]) = if assignments {
        ("game_assignments", t("ui.bulletins.assignments"), &Group::ASSIGNMENTS)
    } else {
        ("game_bulletins", t("stonehearth.ui.game.bulletin.bulletin_list_title"), &Group::NEWS)
    };
    let mut rows: Vec<_> = world.bulletins.iter()
        .filter(|b| b.visible_for(owner) && b.is_assignment() == assignments)
        .map(|b| (b, Group::of(b))).collect();
    if let Some(b) = world.tribute_bulletin(owner)
        && let Some(i) = rows.iter().position(|(item, _)| item.id == b.id) {
        rows[..=i].rotate_right(1);
    }
    let toasts = if assignments { &[][..] } else { toasts };
    let total_count = rows.len() + toasts.len();

    let close = fitted_area(ctx, name, size, WindowPosition::TitleDrag(start), |ui, _| {
        window_content(ui, tex, assets, &title, size, true, |ui, tex| {
            let body_w = ui.available_width();
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);

            let tab_w = ((body_w - 8.0) / 3.0).floor();
            for row in tabs.chunks(3) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for &tab in row {
                        let count = if tab == Group::All { total_count } else {
                            rows.iter().filter(|(_, group)| *group == tab).count()
                                + if tab == Group::Town { toasts.len() } else { 0 }
                        };
                        let active = state.notifications.filter[page] == tab;
                        let resp = skin_tab(ui, tex, assets, &tab.label(count), vec2(tab_w, 34.0), active);
                        hover_sound(&resp, actions);
                        if resp.clicked() && !active {
                            state.notifications.filter[page] = tab;
                            actions.clicked_ui = true;
                            actions.small_click = true;
                        }
                    }
                });
            }

            let filter = state.notifications.filter[page];
            let mut clear = false;
            ui.horizontal(|ui| {
                let search = &mut state.notifications.search[page];
                let width = body_w - if assignments { 56.0 } else { 178.0 };
                ui.add_sized(vec2(width, 30.0), egui::TextEdit::singleline(search)
                    .hint_text(lang::tr("ui.bulletins.search_titles_messages")).desired_width(width));
                if skin_button(ui, tex, assets, "×", vec2(36.0, 30.0), false)
                    .on_hover_text(lang::tr("ui.bulletins.clear_search")).clicked() {
                    search.clear();
                    actions.clicked_ui = true;
                    actions.small_click = true;
                }
                if !assignments {
                    clear = skin_button(ui, tex, assets, lang::tr("ui.bulletins.clear_visible"), vec2(116.0, 30.0), false)
                        .on_hover_text(lang::tr("ui.bulletins.clear_visible_tip")).clicked();
                }
            });

            let query = state.notifications.search[page].trim().to_lowercase();
            let mut ids = Vec::new();
            let id = ui.id().with("bulletin_filter");
            let key = Id::new((owner, filter, &query));
            let changed = ui.data_mut(|d| {
                let before = d.get_temp::<Id>(id);
                d.insert_temp(id, key);
                before != Some(key)
            });
            let mut area = egui::ScrollArea::vertical().id_salt("bulletin_rows").auto_shrink([false; 2]);
            if changed { area = area.vertical_scroll_offset(0.0); }
            ui.spacing_mut().item_spacing.y = 0.0;
            area.show(ui, |ui| {
                let mut any = false;
                for (b, kind) in rows {
                    if filter != Group::All && filter != kind { continue; }
                    let title = world.bulletin_text(b, &b.title);
                    if !query.is_empty() && !matches_query(&title, &clean_message(&world.bulletin_text(b, &b.message)), &query) { continue; }
                    if clear && b.clearable() {
                        state.notifications.hide(b.id);
                        ids.push(b.id);
                        continue;
                    }
                    any = true;
                    let active = is_bulletin_active(state, world, b);
                    let can_focus = bulletin_focus_pos(world, b).is_some();
                    let meta = row_meta(b, world, owner, active);
                    let (response, locate) = ui.push_id(b.id, |ui| {
                        bulletin_row(ui, tex, assets, b, title, &meta, kind, active, can_focus)
                    }).inner;
                    hover_sound(&response, actions);
                    if response.secondary_clicked() {
                        state.dismiss_bulletin(b, owner, actions);
                    } else if response.clicked() {
                        actions.clicked_ui = true;
                        state.open_bulletin(b, world, owner, actions);
                    }
                    response.on_hover_ui(|ui| {
                        if !b.message.is_empty() {
                            ui.label(preview_text(&world.bulletin_text(b, &b.message), 160));
                        } else if active { ui.label(lang::tr("ui.bulletins.currently_viewing")); }
                        ui.weak(lang::tr(if b.close_on_handle() {
                            "ui.bulletins.right_delete"
                        } else { "ui.bulletins.right_hide" }));
                    });
                    if let Some(loc) = locate {
                        hover_sound(&loc, actions);
                        let loc = loc.on_hover_text(lang::tr("ui.bulletins.positioning_bulletin_associated_mission_target"));
                        if loc.clicked() {
                            actions.clicked_ui = true;
                            focus_bulletin(world, b, actions);
                        }
                    }
                }
                if matches!(filter, Group::All | Group::Town) {
                    for (index, toast) in toasts.iter().enumerate().filter(|(_, t)| matches_query(&lang::resolve_text(&t.title), &lang::resolve_text(&t.body), &query)) {
                        if clear {
                            actions.dismiss_toasts.push(index);
                            continue;
                        }
                        any = true;
                        let response = info_row(ui, tex, assets, "info", &lang::resolve_text(&toast.title));
                        if response.secondary_clicked() { actions.dismiss_toasts.push(index); }
                        response.on_hover_ui(|ui| {
                            if !toast.body.is_empty() { ui.label(preview_text(&lang::resolve_text(&toast.body), 160)); }
                            ui.weak(lang::tr("ui.bulletins.right_delete"));
                        });
                    }
                }
                if !any && !clear {
                    ui.add_space(12.0);
                    if total_count == 0 {
                        ui.label(t("ui.bulletin.empty"));
                    } else {
                        ui.weak(lang::tr("ui.bulletins.messages_available_under_current_classification"));
                        ui.add_space(8.0);
                        let reset = skin_button(ui, tex, assets, lang::tr("ui.bulletins.clear_filters"), vec2(110.0, 32.0), false);
                        hover_sound(&reset, actions);
                        if reset.clicked() {
                            state.notifications.filter[page] = Group::All;
                            state.notifications.search[page].clear();
                            actions.clicked_ui = true;
                            actions.small_click = true;
                        }
                    }
                }
            });
            if clear {
                if !ids.is_empty() {
                    if state.active_bulletin_id.is_some_and(|id| ids.contains(&id)) {
                        state.active_bulletin_id = None;
                        state.story_reveal = None;
                    }
                    actions.player_commands.push(PlayerCommand::ClearBulletins { ids });
                }
                actions.clicked_ui = true;
                actions.small_click = true;
            }
        })
    });
    if close == Some(true) {
        state.open_submenu = None;
        actions.clicked_ui = true;
        actions.extra_sfx.push(SfxKind::BulletinPageUp);
    }
}

//汇总列表行副标签，方便玩家识别未读、多选项、赠礼与关联任务。
fn row_meta(b: &BulletinItem, world: &GameWorld, owner: u8, active: bool) -> String {
    let mut tags = Vec::new();
    if active {
        tags.push(lang::tr("ui.bulletins.viewing").to_owned());
    } else if b.unshown_for(owner) {
        tags.push(lang::tr("ui.bulletins.new").to_owned());
    }
    if let Some(wave) = b.raid_wave {
        let count = world.hostiles.iter().filter(|h| h.wave_id == wave && h.hp > 0.0 && world.hostile_in_view(h)).count();
        tags.push(if count > 0 { lang::trf("ui.bulletins.fov_enemy", &[format_args!("{count}")]) } else { lang::tr("ui.bulletins.enemies_sight").to_owned() });
    }
    if !b.resolved && !b.choices.is_empty() {
        tags.push(lang::trf("ui.bulletins.item_selection", &[format_args!("{}", b.choices.len())]));
    }
    let gifts = b.letter_gifts(world);
    if !gifts.is_empty() {
        tags.push(lang::trf("ui.bulletins.gifts", &[format_args!("{}", gifts.len())]));
    }
    if linked_quest(world, b).is_some() {
        tags.push(lang::tr("ui.bulletins.associated_tasks").to_owned());
    }
    tags.join(" · ")
}

//列表保留左侧四十像素图标栏，标题较长时换行，可定位条目在右侧提供快捷按钮。
#[allow(clippy::too_many_arguments)]
fn bulletin_row(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, b: &BulletinItem,
    title: String, meta: &str, category: Group, active: bool, can_focus: bool,
) -> (egui::Response, Option<egui::Response>) {
    let w = ui.available_width();
    let locate_space = if can_focus { 66.0 } else { 0.0 };
    let text_w = (w - 50.0 - locate_space).max(40.0);
    let color = if matches!(category, Group::Warning | Group::Battle) { Color32::LIGHT_RED } else { Color32::WHITE };
    let text = ui.painter().layout(title, control_font(16.0), color, text_w);
    let meta_galley = (!meta.is_empty()).then(|| {
        let meta_color = if active { Color32::from_rgb(255, 212, 111) } else { Color32::from_rgb(198, 184, 152) };
        ui.painter().layout(meta.to_owned(), control_font(12.5), meta_color, text_w)
    });
    let content_h = text.size().y + meta_galley.as_ref().map_or(0.0, |g| g.size().y + 3.0);
    let row_h = (content_h + 16.0).max(46.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
    let click_rect = Rect::from_min_max(rect.min, pos2((rect.right() - locate_space).max(rect.left() + 40.0), rect.bottom()));
    let response = ui.interact(click_rect, ui.id().with("row_click"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if active {
        ui.painter().rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(237, 190, 84, 42));
        ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(4.0, rect.height())), 0.0, Color32::from_rgb(255, 192, 0));
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, Color32::from_white_alpha(26));
    }
    let path = b.portrait_path.clone().unwrap_or_else(|| format!("stonehearth/ui/game/bulletin/bulletin_list/images/row_{}.png", icon(b)));
    if let Some(image) = tex.subject_icon(ui.ctx(), assets, &path) {
        let symbol = Rect::from_center_size(rect.left_center() + vec2(20.0, 0.0), Vec2::splat(34.0));
        paint_icon_contain(ui.painter(), symbol, &image, Color32::WHITE);
    }
    let text_top = rect.center().y - content_h * 0.5;
    ui.painter().galley(pos2(rect.left() + 42.0, text_top), text.clone(), color);
    if let Some(mg) = meta_galley {
        ui.painter().galley(pos2(rect.left() + 42.0, text_top + text.size().y + 3.0), mg, Color32::WHITE);
    }
    let locate = can_focus.then(|| {
        let btn_rect = Rect::from_center_size(pos2(rect.right() - 32.0, rect.center().y), vec2(56.0, 28.0));
        let mut child = ui.new_child(UiBuilder::new().id_salt("locate").max_rect(btn_rect));
        skin_button(&mut child, tex, assets, lang::tr("ui.bulletins.locate"), btn_rect.size(), false)
    });
    (response, locate)
}

//脚本通知可以直接右键移除。
fn info_row(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, kind: &str, title: &str) -> egui::Response {
    let w = ui.available_width();
    let text = ui.painter().layout(title.to_owned(), control_font(16.0), Color32::WHITE, (w - 50.0).max(40.0));
    let (rect, response) = ui.allocate_exact_size(vec2(w, (text.size().y + 15.0).max(45.0)), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, Color32::from_white_alpha(18));
    }
    let path = format!("stonehearth/ui/game/bulletin/bulletin_list/images/row_{kind}.png");
    if let Some(image) = tex.get_or_load_icon(ui.ctx(), assets, &path) {
        let symbol = Rect::from_center_size(rect.left_center() + vec2(20.0, 0.0), Vec2::splat(34.0));
        paint_icon_contain(ui.painter(), symbol, &image, Color32::WHITE);
    }
    let pos = rect.left_center() + vec2(42.0, -text.size().y * 0.5);
    ui.painter().galley(pos, text, Color32::WHITE);
    response
}

//标题或正文包含搜索词时命中，空搜索词始终放行。
fn matches_query(title: &str, body: &str, query: &str) -> bool {
    query.is_empty() || title.to_lowercase().contains(query) || body.to_lowercase().contains(query)
}
