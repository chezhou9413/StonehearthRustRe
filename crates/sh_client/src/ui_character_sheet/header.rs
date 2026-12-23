use sh_assets::i18n as lang;
use egui::{Align2, Color32, Rect, Sense, Ui, vec2};
use sh_assets::{AssetDatabase, i18n::t};
use sh_sim::{Citizen, GameWorld, JobId, PlayerCommand};

use super::{image, text, trait_rows, trait_tooltip};
use crate::ui::{ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use crate::ui_shell_kit::{paint_icon_contain, paint_outlined_text};

const WHEAT: Color32 = Color32::from_rgb(232, 196, 133);

//档案和左下角姓名栏共用提交逻辑，回车或失焦确认，Esc 放弃草稿。
pub(crate) fn name_field(ui: &mut Ui, rect: Rect, c: &Citizen, owned: bool, actions: &mut UiActions,
    size: f32, color: Color32) -> egui::Response {
    let id = ui.id().with(("rename", c.id));
    let mut draft = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| c.name.clone());
    let field = ui.put(rect, egui::TextEdit::singleline(&mut draft).id(id.with("input"))
        .interactive(owned).char_limit(40).font(control_font(size)).frame(false)
        .text_color(color).desired_width(rect.width()));
    if field.lost_focus() {
        if owned && !ui.input(|i| i.key_pressed(egui::Key::Escape)) && !draft.trim().is_empty()
            && draft.trim() != c.name {
            actions.player_commands.push(PlayerCommand::RenameCitizen { citizen_id: c.id, name: draft.trim().to_owned() });
        }
        ui.data_mut(|d| d.remove::<String>(id));
    } else if field.changed() {
        ui.data_mut(|d| d.insert_temp(id, draft));
    }
    field
}

//档案的姓名栏在未编辑时可查看最近的日记。
fn name(ui: &mut Ui, rect: Rect, c: &Citizen, owned: bool, actions: &mut UiActions) {
    let field = name_field(ui, rect, c, owned, actions, 30.0, Color32::from_rgb(255, 192, 0));
    if owned && !field.has_focus() && let Some(page) = &c.journal.latest {
        field.on_hover_ui(|ui| {
            ui.set_max_width(360.0);
            ui.strong(&page.date);
            for entry in page.entries.iter().rev() {
                let (title, body) = entry.localized();
                ui.separator();
                ui.strong(title);
                ui.label(body);
            }
        });
    }
}

//职业栏与装备页的转职按钮打开同一棵职业树。
pub(super) fn promote(state: &mut UiState, actions: &mut UiActions, c: &Citizen) {
    state.character_sheet_citizen_id = None;
    state.promotion_citizen_id = Some(c.id);
    state.promotion_selected_job = c.pending_promotion().unwrap_or(c.job);
    state.promotion_error = None;
    state.promotion_stamp_anim = None;
    actions.play_prom_scroll_open = true;
}

//生命耗尽后切换成意志心形，保留接诊队列和救援提示。
fn health(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, c: &Citizen, rect: Rect) {
    let requests = &world.town(c.owner).medic_requests;
    let capacity = world.medic_capacity(c.owner);
    let care = crate::ui_hud::care::describe(world, c);
    let max_guts = world.resources.max_guts();
    if let Some(icon) = tex.get_or_load_icon(ui.ctx(), assets, crate::world_overlays::citizen_heart(c, max_guts)) {
        paint_icon_contain(ui.painter(), Rect::from_center_size(rect.center() - vec2(4.0, 6.0), vec2(64.0, 111.0)),
            &icon, Color32::WHITE);
    }
    paint_outlined_text(ui.painter(), rect.right_center() - vec2(2.0, 6.0), Align2::RIGHT_CENTER,
        &t("stonehearth.ui.game.entities.health"), control_font(16.0), WHEAT, 1.0);
    paint_outlined_text(ui.painter(), rect.center_bottom(), Align2::CENTER_BOTTOM, &care.label, control_font(12.0), Color32::WHITE, 1.0);
    let mut details = lang::trf("ui.character_sheet.life_will_feeding_tired_number", &[format_args!("{}", care.details),
            format_args!("{:.0}", c.hp.max(0.0)),
            format_args!("{:.0}", c.max_hp),
            format_args!("{:.1}", c.guts),
            format_args!("{max_guts}"),
            format_args!("{:.0}", c.food_percent(world.resources.meal_rules())),
            format_args!("{}", c.hunger_level(world.resources.meal_rules()).label()),
            format_args!("{:.0}", c.effective_sleepiness(&world.resources)),
            format_args!("{:.0}", world.resources.sleep_rules().maximum),
            format_args!("{}", requests.len()),
            format_args!("{capacity}")]);
    if c.race != sh_sim::CitizenRace::Construct {
        for (slot, need) in world.resources.needs.iter().enumerate() {
            let value = world.mod_need_level(c.id, slot);
            let label = sh_assets::i18n::resolve_text(&need.label);
            let state = if value <= need.critical { lang::tr("ui.character_sheet.emergency") } else if value <= need.threshold { lang::tr("ui.character_sheet.low") } else { "" };
            details.push_str(&format!("\n{label} {value}/{}{state}", need.maximum));
        }
    }
    if matches!(c.job, JobId::Cleric | JobId::Herbalist) {
        details.push_str(&lang::trf("ui.character_sheet.current_offers_number_visits", &[format_args!("{}", c.name), format_args!("{}", world.medic_slots(c))]));
    }
    ui.interact(rect, ui.id().with("health"), Sense::hover()).on_hover_text(details);
}

//三围数字覆盖在彩色玻璃上，职业、特质和解困按钮在切换页签时保持可用。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    c: &Citizen, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions, window: Rect) {
    let owned = c.owner == world.viewer;
    let at = |x, y, w, h| Rect::from_min_size(window.min + vec2(x, y), vec2(w, h));
    name(ui, at(24.0, 63.0, 387.0, 41.0), c, owned, actions);
    let job = at(26.0, 109.0, 248.0, 54.0);
    let response = ui.interact(job, ui.id().with("profession"), Sense::click());
    if owned && response.hovered() { ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand); }
    if owned && response.clicked() { promote(state, actions, c); }
    if let Some(icon) = tex.get_or_load_icon(ui.ctx(), assets, world.job_icon(c)) {
        paint_icon_contain(ui.painter(), at(28.0, 113.0, 45.0, 45.0), &icon, Color32::WHITE);
    }
    let label = world.job_title(c);
    let bounds = Rect::from_min_max(job.min + vec2(56.0, 0.0), job.max - vec2(6.0, 0.0));
    let color = if response.hovered() && owned { Color32::WHITE } else { WHEAT };
    let clipped = crate::ui_hud::skin::fitted_caption(ui, bounds, Align2::LEFT_CENTER, &label, 19.0, 13.0, color);
    if response.hovered() && (owned || clipped) {
        response.on_hover_ui(|ui| {
            if clipped { ui.strong(&label); }
            if owned { ui.label(t("ui.sheet.promote_btn")); }
        });
    }
    let xp = at(32.0, 167.0, 230.0, 19.0);
    let maxed = !world.job_can_level(c);
    let needed = c.xp_to_next_level(&world.resources);
    let fraction = if maxed { 1.0 } else { (c.job_xp / needed as f32).min(1.0) };
    ui.painter().rect_filled(xp.expand(2.0), 0.0, Color32::BLACK);
    ui.painter().rect_filled(xp, 0.0, Color32::from_rgb(44, 61, 78));
    ui.painter().rect_filled(Rect::from_min_size(xp.min, vec2(fraction * xp.width(), xp.height())), 0.0, Color32::from_rgb(101, 176, 184));
    if !maxed {
        paint_outlined_text(ui.painter(), xp.right_center() - vec2(5.0, 0.0), Align2::RIGHT_CENTER,
            &format!("{} / {needed}", c.job_xp.floor() as u32), control_font(15.0), WHEAT, 1.0);
    }
    health(ui, tex, assets, world, c, at(273.0, 105.0, 150.0, 106.0));

    let glass = at(443.0, 20.0, 271.0, 333.0);
    image(ui, tex, assets, "glass", glass);
    for (key, value, x, y) in [("mind", c.mind, 80.0, 105.0), ("body", c.body, 185.0, 105.0),
        ("spirit", c.spirit, 130.0, 205.0)] {
        let center = glass.min + vec2(x, y);
        let base = format!("stonehearth.ui.data.tooltips.{key}");
        paint_outlined_text(ui.painter(), center, Align2::CENTER_CENTER, &value.to_string(), control_font(46.0), Color32::WHITE, 3.0);
        paint_outlined_text(ui.painter(), center + vec2(0.0, 35.0), Align2::CENTER_CENTER,
            &t(&format!("{base}.display_name")), control_font(16.0), Color32::WHITE, 1.5);
        ui.interact(Rect::from_center_size(center, vec2(95.0, 90.0)), ui.id().with(key), Sense::hover())
            .on_hover_text(t(&format!("{base}.description")));
    }
    paint_outlined_text(ui.painter(), window.min + vec2(24.0, 220.0), Align2::LEFT_TOP,
        &text("traits"), control_font(23.0), WHEAT, 1.0);
    let mut count = 0;
    for (label, tip, path) in trait_rows(&c.traits, &c.extra_traits, assets) {
        let rect = at(22.0 + count as f32 * 66.0, 257.0, 60.0, 60.0);
        if let Some(icon) = path.and_then(|path| tex.get_or_load_icon(ui.ctx(), assets, path)) {
            paint_icon_contain(ui.painter(), rect, &icon, Color32::WHITE);
            let response = ui.interact(rect, ui.id().with(("trait", count)), Sense::hover());
            trait_tooltip(response, &c.name, label, tip);
            count += 1;
        }
    }

    let button = at(646.0, 278.0, 55.0, 55.0);
    let reason = if !owned { "different_player_description" }
        else if c.teleport_day == Some(world.calendar.elapsed_days) { "disabled_description" }
        else if !c.can_teleport() { "not_idle_description" } else { "description" };
    let enabled = reason == "description";
    let response = ui.interact(button, ui.id().with("teleport"), Sense::click())
        .on_hover_text(text(&format!("teleport.{reason}")));
    if let Some(icon) = tex.get_or_load_icon(ui.ctx(), assets, "stonehearth/data/commands/teleport/teleport.png") {
        let tint = if enabled { Color32::WHITE } else { Color32::from_white_alpha(128) };
        paint_icon_contain(ui.painter(), button.expand(if enabled && response.hovered() { 2.0 } else { 0.0 }), &icon, tint);
    }
    if enabled && response.clicked() {
        actions.focus_pos = Some(c.pos);
        actions.small_click = true;
        state.character_sheet_citizen_id = None;
        state.activate_tool(tool, ToolMode::Teleport(c.id));
    }
}
