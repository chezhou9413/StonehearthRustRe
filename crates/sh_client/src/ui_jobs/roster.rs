use std::collections::HashMap;

use egui::{Align2, Color32, Rect, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{Citizen, CitizenRace, CitizenTask, GameWorld, PlayerCommand, WorkOrderFlags};

use crate::audio::SfxKind;
use crate::ui::{SelectedTarget, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, checkbox, skin_button, skin_button_variant, skin_icon_button};
use crate::ui_hud::{mood_icon, skin};

const TASKS: [&str; 4] = ["搬运", "建造", "挖掘", "本职"];
const ICON_SEARCH: &str = "stonehearth/ui/game/modes/build_mode/building_templates/images/search_icon.png";
const FILTER_H: f32 = 42.0;
const HEAD_H: f32 = 46.0;
const FOOT_H: f32 = 50.0;
const ROW_H: f32 = 46.0;
mod filter;
use filter::*;

//原版表头和暂停按钮均按搬运、建造、挖掘、本职排列。
fn flags(f: WorkOrderFlags) -> [bool; 4] { [f.haul, f.build, f.mine, f.job] }

//悬停表头时按当前核心包说明这个开关管哪些工作。
fn work_hint(world: &GameWorld, column: usize) -> String {
    use sh_assets::vanilla::labor::WorkOrderTag::{Haul, Build, Mine, Job};
    let tag = [Haul, Build, Mine, Job][column];
    let rules = world.resources.labor_rules();
    let duties = [
        (rules.restock.order, "货物搬运"),
        (rules.harvest.order, "野外采集"),
        (rules.clearing.order, "独立清障"),
        (rules.farming_harvest.order, "采收魔像采集和收获"),
        (rules.placement.order, "摆放和搬迁工作台、家具及建筑配件"),
        (rules.common_tasks.order, "搭拆独立木梯"),
        (rules.light_fire, "火塘点火"),
        (rules.build.order, "工地施工和支架"),
        (rules.mining.order, "区域挖掘"),
        (Job, "当前职业的专属工作"),
    ];
    let mut hint = duties.into_iter().filter_map(|(order, label)| (order == tag).then_some(label))
        .collect::<Vec<_>>().join("、");
    if column == 3 {
        hint.push_str("\n暂停本职后，战斗职业停止自动巡逻和出击，仍可自卫或按指令行动。");
    }
    hint
}

//个人分工和全镇开关共同决定战斗姿态。
fn combat_work_hint(world: &GameWorld, c: &Citizen) -> String {
    use sh_assets::vanilla::jobs::CombatStance;
    let seconds = world.resources.vanilla.as_ref().expect("战斗职业需要战斗规则").constants.battle.retaliation_seconds;
    let state = if !world.town(c.owner).work_enabled.job {
        "仅自卫 · 全镇已暂停本职，恢复后按个人勾选执行"
    } else if !c.work_orders.job { "仅自卫 · 个人本职已关闭" } else {
        match world.combat_stance(c) {
            CombatStance::Aggressive => "主动迎敌 · 本职已开启",
            CombatStance::Defensive => "仅自卫 · 本职已开启",
            CombatStance::Passive => "被动待命 · 本职已开启",
        }
    };
    let duty = match c.job {
        sh_sim::JobId::Cleric => "暂停时不再主动治疗，职业光环保留。",
        sh_sim::JobId::Archer => "暂停时停止自主狩猎，已射出的箭继续飞行。",
        _ => "暂停时停止自动巡逻和拆除敌营。",
    };
    format!("{state}\n{duty}\n自卫时，受袭后 {seconds} 秒内只反击最近的攻击者，仍可点名攻击。")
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
        response.on_disabled_hover_text(if !owned { "只能调整本城居民的分工" }
            else if world.on_expedition(c) { "已加入远征队，等待启程" }
            else if column == 3 && c.working_for.is_some() { "外援期间无法执行本职工作" }
            else { "该职业不能执行此类工作" });
    } else if response.hovered() {
        if column == 3 && c.job.is_combat() {
            response.on_hover_text(combat_work_hint(world, c));
        } else if !flags(world.town(c.owner).work_enabled)[column] {
            response.on_hover_text("全镇已暂停，个人分工将在恢复后生效");
        } else if !flags(c.town_work_orders(world))[column] {
            response.on_hover_text("受雇城镇已暂停这项工作，恢复后按个人分工执行");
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
            ui.scope(|ui| work_checkbox(ui, tex, assets, world, c, j, options[j], name, actions));
        }
    });
}

//本人和其他城镇按玩家名区分，沿用联机分配的玩家颜色。
fn employer<'a>(world: &'a GameWorld, c: &Citizen) -> (&'a str, Color32) {
    if let Some(p) = world.players.iter().find(|p| p.player_id == c.work_player()) {
        let [r, g, b] = p.color_rgb;
        (if c.owner == p.player_id { "自己" } else { p.display_name.as_str() }, Color32::from_rgb(r, g, b))
    } else { ("自己", Color32::WHITE) }
}

//单人和全员选择共用玩家列表。离线玩家的城镇仍可保留已派出的工人。
pub(super) fn choose_player(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    owner: u8, citizen: Option<&Citizen>, button: egui::Response, actions: &mut UiActions,
) {
    let id = button.id.with("working_for");
    if citizen.is_some_and(|c| world.on_expedition(c)) {
        button.on_hover_text("已加入远征队，不能再外派");
        return;
    }
    if button.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
        actions.clicked_ui = true;
    }
    egui::popup_below_widget(ui, id, &button, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
        ui.set_width(290.0);
        ui.heading("选择受雇方");
        ui.label("外援按职业权限搬运、采集、安装、建造和挖掘。非战斗职业的本职工作暂时停用。");
        for p in world.players.iter().filter(|p| p.is_camp_placed) {
            let own = p.player_id == owner;
            let name = if own { "自己" } else { p.display_name.as_str() };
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
    let mut view = ui.data(|d| d.get_temp::<RosterViewState>(state_id)).unwrap_or_default();
    if !multi && view.column == 7 { view.column = 0; }
    if view.last_owner != Some(owner) {
        view.query.clear();
        view.idle_only = false;
        view.pending_reposition = true;
        view.last_owner = Some(owner);
        view.displayed_ids.clear();
        view.top_anchor = None;
        view.pointer_anchor = None;
        view.last_scroll_y = 0.0;
    }

    let toolbar = Rect::from_min_size(area.min, vec2(area.width(), FILTER_H));
    let head = Rect::from_min_size(pos2(area.left(), toolbar.bottom() + 4.0), vec2(area.width(), HEAD_H));
    let foot = Rect::from_min_max(pos2(area.left(), area.bottom() - FOOT_H), area.max);
    let body = Rect::from_min_max(head.left_bottom(), foot.right_top());
    skin::well(ui, tex, assets, body);

    let all_entries: Vec<_> = world.citizens.iter()
        .filter(|c| c.owner == owner && c.race != CitizenRace::Construct)
        .map(|citizen| RowEntry {
            citizen,
            options: flags(citizen.work_options(world)),
            job_label: world.job_label(citizen),
            activity: citizen.status_text(&world.resources),
        })
        .collect();
    let total_count = all_entries.len();
    let idle_count = all_entries.iter().filter(|e| is_idle_or_standby(e.citizen)).count();

    let mut filter_changed = std::mem::take(&mut view.pending_reposition);
    let (bar_changed, count_rect) = draw_toolbar(ui, tex, assets, toolbar, idle_count, &mut view, actions);
    filter_changed |= bar_changed;

    let terms: Vec<String> = view.query.split_whitespace().map(str::to_lowercase).collect();
    let mut entries: Vec<_> = all_entries
        .into_iter()
        .filter(|e| (!view.idle_only || is_idle_or_standby(e.citizen)) && matches_query(e, &terms))
        .collect();
    let matched_count = entries.len();
    let filtered = !terms.is_empty() || view.idle_only;
    let count_color = if matched_count == 0 && total_count > 0 {
        Color32::from_rgb(255, 196, 102)
    } else if filtered {
        Color32::from_rgb(255, 224, 128)
    } else {
        Color32::WHITE
    };
    skin::caption(ui, count_rect, Align2::RIGHT_CENTER, &format!("匹配 {matched_count} / 共 {total_count} 人"), 16.5, count_color);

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
    for (i, label) in ["职业", "姓名", "心智", "体魄", "精神", "士气", "当前活动", "受雇方", "搬运", "建造", "挖掘", "本职"].into_iter().enumerate() {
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
                format!("{}\n按{label}排序，右键暂停或恢复全镇的这类工作", work_hint(world, i - 8))
            } else { format!("按{label}排序") };
            response.on_hover_text(tip);
        }
    }
    if multi {
        let r = Rect::from_center_size(cell(foot, 7).center() - vec2(29.0, 0.0), vec2(182.0, 42.0));
        let mut sub = ui.new_child(egui::UiBuilder::new().id_salt("employ_all").max_rect(r));
        let response = skin_button(&mut sub, tex, assets, "全员更改受雇方", r.size(), false);
        choose_player(&mut sub, tex, assets, world, owner, None, response, actions);
    }
    for (i, name) in TASKS.iter().enumerate() {
        let running = flags(enabled)[i];
        let key = if running { "suspend" } else { "resume" };
        let verb = if running { "暂停" } else { "恢复" };
        let style = if running { SkinButtonStyle::Metal } else { SkinButtonStyle::Red };
        let size = vec2(56.0, 43.0);
        let rect = Rect::from_center_size(cell(foot, i + 8).center(), size);
        let mut sub = ui.new_child(egui::UiBuilder::new().id_salt(("town_work", i)).max_rect(rect));
        if skin_icon_button(&mut sub, tex, assets, &format!("stonehearth/ui/game/citizens/images/{key}.png"),
            size, style, true, &format!("{verb}全镇{name}，保留每人的分工")).clicked() {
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
    if !sort_changed && !filter_changed && !view.displayed_ids.is_empty() && (pointer_in_body || popup_open) {
        keep_displayed_order(&mut entries, &view.displayed_ids);
    } else {
        sort(&mut entries, world, view.column, view.reverse);
    }
    let target_scroll = compute_scroll_target(
        &entries,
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
            let msg = if total_count == 0 { "当前城镇暂无居民" } else { "没有符合当前检索或筛选条件的居民" };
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
                if skin_button(&mut sub, tex, assets, "清空筛选", btn.size(), false).clicked() {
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
                let entry = &entries[row];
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
                        crate::ui_tutorial::highlight(ui, stats, "把鼠标移到属性数值上", "心智、体魄和精神会影响居民擅长的工作。", 0.0);
                        if ui.rect_contains_pointer(stats) { state.tutorial_stats_seen = true; }
                    }
                    skin::picture(ui, tex, assets, mood_icon(c.mood_band(&world.resources)), icon(5));
                    let activity = &entry.activity;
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
                        let tip = if over_mood { format!("{}  ·  {:.0} / 100\n点击查看心情和想法", c.mood_band(&world.resources).label(), c.happiness) }
                            else if ui.rect_contains_pointer(cell(r, 2)) { "心智　影响学习与制作".to_owned() }
                            else if ui.rect_contains_pointer(cell(r, 3)) { "体魄　影响力量和耐力".to_owned() }
                            else if ui.rect_contains_pointer(cell(r, 4)) { "精神　影响勇气和意志".to_owned() }
                            else { format!("{}  ·  {}\n{activity}", c.name, world.job_title(c)) };
                        response.on_hover_text(tip);
                    }
                    if multi {
                        let bounds = cell(r, 7);
                        let (name, color) = employer(world, c);
                        let clipped = skin::fitted_caption(
                            ui, bounds.shrink2(vec2(4.0, 2.0)), Align2::CENTER_CENTER, name, 17.0, 12.5, color,
                        );
                        let tip = if clipped { format!("{name}\n点击更改受雇方") } else { "点击更改受雇方".to_owned() };
                        let response = ui.interact(bounds, ui.id().with(("employer", c.id)), Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
                        choose_player(ui, tex, assets, world, owner, Some(c), response, actions);
                    }
                    let active = flags(c.town_work_orders(world));
                    for j in 0..4 {
                        let slot = cell(r, 8 + j);
                        if !active[j] {
                            ui.painter().rect_filled(slot, 0.0, Color32::from_rgba_unmultiplied(255, 0, 0, 28));
                        }
                        let rect = Rect::from_center_size(slot.center(), Vec2::splat(32.0));
                        let mut sub = ui.new_child(egui::UiBuilder::new().id_salt((c.id, j)).max_rect(rect));
                        work_checkbox(&mut sub, tex, assets, world, c, j, entry.options[j], "", actions);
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
    view.displayed_ids.clear();
    view.displayed_ids.extend(entries.iter().map(|e| e.citizen.id));
    view.top_anchor = new_top_anchor;
    view.pointer_anchor = new_pointer_anchor;
    view.last_scroll_y = scroll_y;
    ui.data_mut(|d| d.insert_temp(state_id, view));
}
