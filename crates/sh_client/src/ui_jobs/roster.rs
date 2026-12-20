use sh_assets::i18n::{self as lang, ExpectText as _};
use egui::{Align2, Color32, Rect, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{Citizen, CitizenRace, CitizenTask, GameWorld, PlayerCommand, WorkOrderFlags};

use crate::audio::SfxKind;
use crate::ui::{SelectedTarget, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, checkbox, skin_button, skin_button_variant, skin_icon_button};
use crate::ui_hud::{mood_icon, skin};

const TASKS: [&str; 4] = ["ui.jobs.hauling", "ui.jobs.design_build", "ui.jobs.mining", "ui.jobs.job"];
const ICON_SEARCH: &str = "stonehearth/ui/game/modes/build_mode/building_templates/images/search_icon.png";
const FILTER_H: f32 = 42.0;
const HEAD_H: f32 = 46.0;
const FOOT_H: f32 = 50.0;
const ROW_H: f32 = 46.0;
mod filter;
use filter::*;

//表头和暂停按钮均按搬运、建造、挖掘、本职排列。
fn flags(f: WorkOrderFlags) -> [bool; 4] { [f.haul, f.build, f.mine, f.job] }

//悬停表头时按当前核心包说明这个开关管哪些工作。
fn work_hint(world: &GameWorld, column: usize) -> String {
    use sh_assets::vanilla::labor::WorkOrderTag::{Haul, Build, Mine, Job};
    let tag = [Haul, Build, Mine, Job][column];
    let rules = world.resources.labor_rules();
    let duties = [
        (rules.restock.order, lang::tr("ui.jobs.removal_goods")),
        (rules.harvest.order, lang::tr("ui.jobs.field_collection")),
        (rules.clearing.order, lang::tr("ui.jobs.barrier_independence")),
        (rules.farming_harvest.order, lang::tr("ui.jobs.collecting_images_harvesting")),
        (rules.placement.order, lang::tr("ui.jobs.placement_relocation_workstations_furniture_cons")),
        (rules.common_tasks.order, lang::tr("ui.jobs.take_stand_alone_ladder")),
        (rules.light_fire, lang::tr("ui.jobs.fire_fire")),
        (rules.build.order, lang::tr("ui.jobs.site_construction_support_structures")),
        (rules.mining.order, lang::tr("ui.jobs.area_excavation")),
        (Job, lang::tr("ui.jobs.exclusive_work_current_occupation")),
    ];
    let mut hint = duties.into_iter().filter_map(|(order, label)| (order == tag).then_some(label))
        .collect::<Vec<_>>().join(lang::tr("ui.common.list_separator"));
    if column == 3 {
        hint.push_str(lang::tr("ui.jobs.after_suspension_duty_combat_profession"));
    }
    hint
}

//个人分工和全镇开关共同决定战斗姿态。
fn combat_work_hint(world: &GameWorld, c: &Citizen) -> String {
    use sh_assets::vanilla::jobs::CombatStance;
    let seconds = world.resources.vanilla.as_ref().expect_text("ui.jobs.combat_profession_requires_rules_combat").constants.battle.retaliation_seconds;
    let state = if !world.town(c.owner).work_enabled.job {
        lang::tr("ui.jobs.self_defence_only_whole_town")
    } else if !c.work_orders.job { lang::tr("ui.jobs.self_defence_only_personal_duties") } else {
        match world.combat_stance(c) {
            CombatStance::Aggressive => lang::tr("ui.jobs.take_lead_i_ve_started"),
            CombatStance::Defensive => lang::tr("ui.jobs.self_defence_only_i_ve"),
            CombatStance::Passive => lang::tr("ui.jobs.passive_standby_i_ve_started"),
        }
    };
    let duty = match c.job {
        sh_sim::JobId::Cleric => lang::tr("ui.jobs.active_treatment_time_suspension_occupational"),
        sh_sim::JobId::Archer => lang::tr("ui.jobs.stop_hunting_own_arrows_have"),
        _ => lang::tr("ui.jobs.suspension_automatic_patrols_dismantling_enemy"),
    };
    lang::trf("ui.jobs.self_defence_after_attack_only", &[format_args!("{state}"), format_args!("{duty}"), format_args!("{seconds}")])
}

//切换单个许可，保留其余三项。
fn toggle(f: &mut WorkOrderFlags, index: usize) {
    let value = match index { 0 => &mut f.haul, 1 => &mut f.build, 2 => &mut f.mine, _ => &mut f.job };
    *value = !*value;
}

//档案和名册共用同一组个人分工。城镇暂停只影响实际派工，保留个人勾选。
fn work_checkbox(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    c: &Citizen, column: usize, allowed: bool, label: &str, actions: &mut UiActions) {
    let owned = c.owner == world.viewer;
    if !allowed || !owned { ui.disable(); }
    let mut checked = allowed && flags(c.work_orders)[column];
    let response = checkbox(ui, tex, assets, label, &mut checked);
    if response.changed() {
        let mut work = c.work_orders;
        toggle(&mut work, column);
        actions.set_citizen_work_orders = Some((c.id, work));
        actions.clicked_ui = true;
    }
    if !owned || !allowed {
        response.on_disabled_hover_text(if !owned { lang::tr("ui.jobs.we_only_adjust_division_labour") }
            else if world.on_expedition(c) { lang::tr("ui.jobs.joined_expedition_waited_us_leave") }
            else if column == 3 && c.working_for.is_some() { lang::tr("ui.jobs.i_t_do_my_job") }
            else { lang::tr("ui.jobs.profession_cannot_perform_such_work") });
    } else if response.hovered() {
        if column == 3 && c.job.is_combat() {
            response.on_hover_text(combat_work_hint(world, c));
        } else if !flags(world.town(c.owner).work_enabled)[column] {
            response.on_hover_text(lang::tr("ui.jobs.town_suspended_individual_division_labour"));
        } else if !flags(c.town_work_orders(world))[column] {
            response.on_hover_text(lang::tr("ui.jobs.work_suspended_employed_towns_being"));
        } else {
            response.on_hover_text(work_hint(world, column));
        }
    }
}

//个人档案沿用名册列序，小窗口按可用宽度换行。
pub(crate) fn personal_orders(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase,
    world: &GameWorld, c: &Citizen, actions: &mut UiActions) {
    let options = flags(c.work_options(world));
    ui.horizontal_wrapped(|ui| {
        for (j, name) in TASKS.into_iter().enumerate() {
            let name = lang::tr(name);
            ui.scope(|ui| work_checkbox(ui, tex, assets, world, c, j, options[j], name, actions));
        }
    });
}

//本人和其他城镇按玩家名区分，沿用联机分配的玩家颜色。
fn employer<'a>(world: &'a GameWorld, c: &Citizen) -> (&'a str, Color32) {
    if let Some(p) = world.players.iter().find(|p| p.player_id == c.work_player()) {
        let [r, g, b] = p.color_rgb;
        (if c.owner == p.player_id { lang::tr("ui.jobs.yourself") } else { p.display_name.as_str() }, Color32::from_rgb(r, g, b))
    } else { (lang::tr("ui.jobs.yourself"), Color32::WHITE) }
}

//单人和全员选择共用玩家列表。离线玩家的城镇仍可保留已派出的工人。
pub(super) fn choose_player(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    owner: u8, citizen: Option<&Citizen>, button: egui::Response, actions: &mut UiActions,
) {
    let id = button.id.with("working_for");
    if citizen.is_some_and(|c| world.on_expedition(c)) {
        button.on_hover_text(lang::tr("ui.jobs.joined_expedition_more_fielding"));
        return;
    }
    if button.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
        actions.clicked_ui = true;
    }
    egui::popup_below_widget(ui, id, &button, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
        ui.set_width(290.0);
        ui.heading(lang::tr("ui.jobs.selection_employee"));
        ui.label(lang::tr("ui.jobs.job_non_combat_occupation_temporarily"));
        for p in world.players.iter().filter(|p| p.is_camp_placed) {
            let own = p.player_id == owner;
            let name = if own { lang::tr("ui.jobs.yourself") } else { p.display_name.as_str() };
            let label = format!("{name}  ·  {}", p.town_name);
            let selected = citizen.is_some_and(|c| c.work_player() == p.player_id);
            if skin_button(ui, tex, assets, &label, vec2(284.0, 40.0), selected).clicked() {
                actions.player_commands.push(PlayerCommand::SetWorkingFor {
                    citizen_id: citizen.map(|c| c.id), employer: p.player_id,
                });
                actions.clicked_ui = true;
                ui.memory_mut(|m| m.close_popup());
            }
        }
    });
}

//固定筛选条、表头和页脚，表内只布局可见行。单人时活动列自动使用受雇方一列的空间。
pub(super) fn draw(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, owner: u8,
    chosen: Option<&Citizen>, teach_stats: bool, state: &mut UiState, actions: &mut UiActions,
) {
    let area = ui.available_rect_before_wrap();
    let multi = world.players.len() > 1;
    let state_id = ui.make_persistent_id("citizen_roster_state");
    let mut view = ui.data_mut(|d| d.remove_temp::<RosterViewState>(state_id)).unwrap_or_default();
    if !multi && view.column == 7 { view.column = 0; }
    if view.last_owner != Some(owner) {
        view.query.clear();
        view.idle_only = false;
        view.pending_reposition = true;
        view.last_owner = Some(owner);
        view.order.clear();
        view.top_anchor = None;
        view.pointer_anchor = None;
        view.last_scroll_y = 0.0;
    }

    let toolbar = Rect::from_min_size(area.min, vec2(area.width(), FILTER_H));
    let head = Rect::from_min_size(pos2(area.left(), toolbar.bottom() + 4.0), vec2(area.width(), HEAD_H));
    let foot = Rect::from_min_max(pos2(area.left(), area.bottom() - FOOT_H), area.max);
    let body = Rect::from_min_max(head.left_bottom(), foot.right_top());
    skin::well(ui, tex, assets, body);

    let labels = vec![std::cell::OnceCell::new(); world.workshops.len()];
    let mut entries = Vec::with_capacity(world.citizens.len());
    let mut idle_count = 0;
    for c in world.citizens.iter().filter(|c| c.owner == owner && c.race != CitizenRace::Construct) {
        idle_count += usize::from(is_idle_or_standby(c));
        entries.push(RowEntry::new(c, &labels[c.job.index()]));
    }
    let total_count = entries.len();

    let mut filter_changed = std::mem::take(&mut view.pending_reposition);
    let (bar_changed, count_rect) = draw_toolbar(ui, tex, assets, toolbar, idle_count, &mut view, actions);
    filter_changed |= bar_changed;

    let terms: Vec<String> = view.query.split_whitespace().map(str::to_lowercase).collect();
    let filtered = !terms.is_empty() || view.idle_only;
    if filtered {
        entries.retain(|e| (!view.idle_only || is_idle_or_standby(e.citizen)) && matches_query(e, world, &terms));
    }
    let matched_count = entries.len();
    let count_color = if matched_count == 0 && total_count > 0 {
        Color32::from_rgb(255, 196, 102)
    } else if filtered {
        Color32::from_rgb(255, 224, 128)
    } else {
        Color32::WHITE
    };
    skin::caption(ui, count_rect, Align2::RIGHT_CENTER, &lang::trf("ui.jobs.match_total_hearthlings", &[format_args!("{matched_count}"), format_args!("{total_count}")]), 16.5, count_color);

    let width = area.width() - 34.0;
    let start = width - 4.0 * 72.0;
    let stops = [0.0, 48.0, 246.0, 306.0, 366.0, 426.0, 506.0,
        if multi { start - 132.0 } else { start }, start, start + 72.0, start + 144.0, start + 216.0, width];
    let cell = |row: Rect, i: usize| {
        let x = area.left() + 9.0;
        Rect::from_min_max(pos2(x + stops[i], row.top()), pos2(x + stops[i + 1], row.bottom()))
    };
    let enabled = world.town(owner).work_enabled;
    let mut next = enabled;
    let mut sort_changed = false;
    for (i, label) in [lang::tr("ui.jobs.job_2"), lang::tr("ui.jobs.name"), lang::tr("ui.jobs.mind"), lang::tr("ui.jobs.body"), lang::tr("ui.jobs.spirit"), lang::tr("ui.jobs.morale"), lang::tr("ui.jobs.current_activity"), lang::tr("ui.jobs.employed"), lang::tr("ui.jobs.hauling"), lang::tr("ui.jobs.design_build"), lang::tr("ui.jobs.mining"), lang::tr("ui.jobs.job")].into_iter().enumerate() {
        if i == 7 && !multi { continue; }
        let r = cell(head, i);
        let key = match i { 0 => "job", 2 => "mind_stat", 3 => "body_stat", 4 => "spirit_stat", _ => "" };
        let response = if key.is_empty() {
            let tint = if view.column == i { Color32::GOLD } else { Color32::WHITE };
            skin::caption(ui, r, Align2::CENTER_CENTER, label, 19.0, tint);
            ui.interact(r, ui.id().with(("sort", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            let size = Vec2::splat(42.0);
            let mut sub = ui.new_child(egui::UiBuilder::new().id_salt(("sort", i)).max_rect(Rect::from_center_size(r.center(), size)));
            let style = if view.column == i { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal };
            skin_icon_button(&mut sub, tex, assets, &format!("stonehearth/ui/game/images/{key}.png"), size, style, true, label)
        };
        if i >= 8 && response.secondary_clicked() { toggle(&mut next, i - 8); }
        if response.clicked() {
            view.reverse = i == view.column && !view.reverse;
            view.column = i;
            sort_changed = true;
            actions.clicked_ui = true;
        }
        if key.is_empty() && response.hovered() {
            let tip = if i >= 8 {
                lang::trf("ui.jobs.press_sort_right_click_suspend", &[format_args!("{}", work_hint(world, i - 8)), format_args!("{label}")])
            } else { lang::trf("ui.jobs.press_sort", &[format_args!("{label}")]) };
            response.on_hover_text(tip);
        }
    }
    if multi {
        let r = Rect::from_center_size(cell(foot, 7).center() - vec2(29.0, 0.0), vec2(182.0, 42.0));
        let mut sub = ui.new_child(egui::UiBuilder::new().id_salt("employ_all").max_rect(r));
        let response = skin_button(&mut sub, tex, assets, lang::tr("ui.jobs.full_time_change_employee"), r.size(), false);
        choose_player(&mut sub, tex, assets, world, owner, None, response, actions);
    }
    for (i, name) in TASKS.iter().enumerate() {
        let name = lang::tr(name);
        let running = flags(enabled)[i];
        let key = if running { "suspend" } else { "resume" };
        let verb = if running { lang::tr("ui.jobs.pause") } else { lang::tr("ui.jobs.resume") };
        let style = if running { SkinButtonStyle::Metal } else { SkinButtonStyle::Red };
        let size = vec2(56.0, 43.0);
        let rect = Rect::from_center_size(cell(foot, i + 8).center(), size);
        let mut sub = ui.new_child(egui::UiBuilder::new().id_salt(("town_work", i)).max_rect(rect));
        if skin_icon_button(&mut sub, tex, assets, &format!("stonehearth/ui/game/citizens/images/{key}.png"),
            size, style, true, &lang::trf("ui.jobs.whole_town_retain_division_labour", &[format_args!("{verb}"), format_args!("{name}")])).clicked() {
            toggle(&mut next, i);
        }
    }
    if next != enabled {
        actions.player_commands.push(PlayerCommand::SetTownWorkEnabled { flags: next });
        actions.clicked_ui = true;
    }

    let body_inner = body.shrink(9.0);
    //按窗口缩放层坐标判定表体与滚动条命中，避免缩放下误判并防操作滚动条时重排跳行。
    let pointer_in_body = ui.rect_contains_pointer(body_inner);
    let popup_open = ui.memory(|m| m.any_popup_open());
    let hold = !sort_changed && !filter_changed && !view.order.is_empty() && (pointer_in_body || popup_open);
    let ids_changed = update_order(&entries, world, &mut view, hold);
    let target_scroll = compute_scroll_target(
        ids_changed,
        &view,
        chosen.map(|c| c.id),
        body_inner.height().max(ROW_H),
        filter_changed,
        sort_changed,
        pointer_in_body,
    );

    let mut new_top_anchor = None;
    let mut new_pointer_anchor = None;
    let mut clear_from_empty = false;
    let mut scroll_y = view.last_scroll_y;
    skin::region(ui, body_inner, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if entries.is_empty() {
            let center = body_inner.center();
            let msg = if total_count == 0 { lang::tr("ui.jobs.currently_hearthlings_town") } else { lang::tr("ui.jobs.hearthlings_who_do_meet_current") };
            skin::caption(
                ui,
                Rect::from_center_size(center - vec2(0.0, 22.0), vec2(body_inner.width(), 32.0)),
                Align2::CENTER_CENTER,
                msg,
                18.0,
                Color32::from_rgb(214, 206, 188),
            );
            if total_count > 0 {
                let btn = Rect::from_center_size(center + vec2(0.0, 20.0), vec2(124.0, 36.0));
                let mut sub = ui.new_child(egui::UiBuilder::new().id_salt("roster_empty_clear").max_rect(btn));
                if skin_button(&mut sub, tex, assets, lang::tr("ui.jobs.empty_filter"), btn.size(), false).clicked() {
                    clear_from_empty = true;
                    actions.clicked_ui = true;
                }
            }
            scroll_y = 0.0;
            return;
        }
        let mut scroll = egui::ScrollArea::vertical().id_salt("resident_table").auto_shrink([false, false]);
        if let Some(y) = target_scroll {
            scroll = scroll.vertical_scroll_offset(y);
        }
        let output = scroll.show_rows(ui, ROW_H, entries.len(), |ui, rows| {
            for row in rows {
                let entry = &entries[view.order[row].1];
                let c = entry.citizen;
                ui.push_id(c.id, |ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
                    if new_top_anchor.is_none() && r.bottom() > body_inner.top() {
                        new_top_anchor = Some((c.id, r.top() - body_inner.top()));
                    }
                    if pointer_in_body && ui.rect_contains_pointer(r) {
                        new_pointer_anchor = Some((c.id, r.top() - body_inner.top()));
                    }
                    let select = cell(r, 0).union(cell(r, 6));
                    let response = ui.interact(select, ui.id().with(("citizen", c.id)), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let selected = chosen.is_some_and(|p| p.id == c.id);
                    if selected || response.hovered() {
                        let tint = if selected { Color32::from_rgb(143, 120, 70) }
                            else { Color32::from_rgba_unmultiplied(143, 120, 70, 77) };
                        ui.painter().rect_filled(r, 0.0, tint);
                    }
                    let icon = |i| Rect::from_center_size(cell(r, i).center(), Vec2::splat(40.0));
                    skin::picture(ui, tex, assets, world.job_icon(c), icon(0));
                    //长姓名和长活动先缩字再按字符边界省略，避免硬切半字。
                    skin::fitted_caption(ui, cell(r, 1).shrink(2.0), Align2::LEFT_CENTER, &c.name, 20.0, 14.0, Color32::WHITE);
                    for (j, (stat, color)) in [(c.mind, Color32::from_rgb(255, 208, 73)), (c.body, Color32::from_rgb(248, 103, 82)),
                        (c.spirit, Color32::from_rgb(54, 200, 255))].into_iter().enumerate() {
                        skin::caption(ui, cell(r, j + 2), Align2::CENTER_CENTER, &stat.to_string(), 20.0, color);
                    }
                    let stats = cell(r, 2).union(cell(r, 4));
                    if teach_stats && selected && !state.tutorial_stats_seen {
                        crate::ui_tutorial::highlight(ui, stats, lang::tr("ui.jobs.move_mouse_attribute_value"), lang::tr("ui.jobs.mentally_physically_spiritually_affects_people"), 0.0);
                        if ui.rect_contains_pointer(stats) { state.tutorial_stats_seen = true; }
                    }
                    skin::picture(ui, tex, assets, mood_icon(c.mood_band(&world.resources)), icon(5));
                    let activity = entry.activity(world);
                    skin::fitted_caption(ui, cell(r, 6).shrink(3.0), Align2::LEFT_CENTER, activity, 16.0, 12.5, Color32::WHITE);
                    let over_mood = ui.rect_contains_pointer(cell(r, 5));
                    if response.clicked() {
                        actions.select_target = Some(SelectedTarget::Citizen(c.id));
                        actions.focus_pos = Some(c.pos);
                        actions.extra_sfx.push(SfxKind::UiFocus);
                        if over_mood {
                            state.character_sheet_citizen_id = Some(c.id);
                            state.character_sheet_tab = 0;
                        }
                    }
                    if response.hovered() {
                        let tip = if over_mood { lang::trf("ui.jobs.click_see_moods_thoughts", &[format_args!("{}", c.mood_band(&world.resources).label()),
                            format_args!("{:.0}", c.happiness)]) }
                            else if ui.rect_contains_pointer(cell(r, 2)) { lang::tr("ui.jobs.mind_impact_learning_production").to_owned() }
                            else if ui.rect_contains_pointer(cell(r, 3)) { lang::tr("ui.jobs.body_influence_power_endurance").to_owned() }
                            else if ui.rect_contains_pointer(cell(r, 4)) { lang::tr("ui.jobs.spirit_affects_courage_will").to_owned() }
                            else { format!("{}  ·  {}\n{activity}", c.name, world.job_title(c)) };
                        response.on_hover_text(tip);
                    }
                    if multi {
                        let bounds = cell(r, 7);
                        let (name, color) = employer(world, c);
                        let clipped = skin::fitted_caption(
                            ui, bounds.shrink2(vec2(4.0, 2.0)), Align2::CENTER_CENTER, name, 17.0, 12.5, color,
                        );
                        let tip = if clipped { lang::trf("ui.jobs.click_change_employee_2", &[format_args!("{name}")]) } else { lang::tr("ui.jobs.click_change_employee").to_owned() };
                        let response = ui.interact(bounds, ui.id().with(("employer", c.id)), Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
                        choose_player(ui, tex, assets, world, owner, Some(c), response, actions);
                    }
                    let active = flags(c.town_work_orders(world));
                    let options = entry.options(world);
                    for j in 0..4 {
                        let slot = cell(r, 8 + j);
                        if !active[j] {
                            ui.painter().rect_filled(slot, 0.0, Color32::from_rgba_unmultiplied(255, 0, 0, 28));
                        }
                        let rect = Rect::from_center_size(slot.center(), Vec2::splat(32.0));
                        let mut sub = ui.new_child(egui::UiBuilder::new().id_salt((c.id, j)).max_rect(rect));
                        work_checkbox(&mut sub, tex, assets, world, c, j, options[j], "", actions);
                    }
                });
            }
        });
        scroll_y = output.state.offset.y;
    });

    if clear_from_empty {
        view.query.clear();
        view.idle_only = false;
        view.pending_reposition = true;
        ui.ctx().request_repaint();
    }
    view.top_anchor = new_top_anchor;
    view.pointer_anchor = new_pointer_anchor;
    view.last_scroll_y = scroll_y;
    ui.data_mut(|d| d.insert_temp(state_id, view));
}
