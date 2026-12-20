use crate::ui::{ManagementPanel, ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, skin_button_variant};
use crate::ui_hud::skin;
use crate::ui_menu::{Command, activate};
use egui::{Align2, Color32, Rect, Sense, Ui, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::farming::SoilBlock;
use sh_sim::{FarmZone, FarmZoneStats, GameWorld};

//选中农田时短时复用人手与通路统计，换种、改变工作状态或读回更早的存档时立即重算。
pub(super) fn status(ctx: &egui::Context, world: &GameWorld, zone: &FarmZone) -> FarmZoneStats {
    let town = world.town(zone.owner);
    let key = egui::Id::new(("farm_status", world.world_seed, zone.owner, zone.id,
        zone.crop, zone.has_set_crop, zone.harvest_disabled, town.town_alert, town.work_enabled.job));
    let now = ctx.input(|input| input.time);
    if let Some((at, tick, stats)) = ctx.data(|d| d.get_temp::<(f64, u64, FarmZoneStats)>(key))
        && tick <= world.tick_count && (0.0..0.2).contains(&(now - at)) {
        return stats;
    }
    let stats = world.farm_status(zone);
    ctx.data_mut(|d| d.insert_temp(key, (now, world.tick_count, stats)));
    stats
}

//接近整点时避免显示零小时，较长周期改用游戏天数。
pub(super) fn duration(hours: f32) -> String {
    if !hours.is_finite() { return "计时暂停".into(); }
    if hours < 1.0 { format!("{} 分钟内", (hours * 60.0).ceil().max(1.0) as u32) }
    else if hours < 24.0 { format!("约 {hours:.1} 小时") }
    else { format!("约 {:.1} 天", hours / 24.0) }
}

//播种和收获独立判断。查看问题只切换面板或镜头，不改变种植命令。
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, body: Rect, world: &GameWorld,
    zone: &FarmZone, stats: &FarmZoneStats, own: bool, state: &mut UiState,
    tool: &mut ToolMode, actions: &mut UiActions,
) {
    let town = world.town(zone.owner);
    let full = town.inventory_full() && ((!zone.harvest_disabled && stats.mature_cells > 0) || stats.obstructed_cells > 0);
    let urgent = stats.first_rot_hours.is_some_and(|t| t <= world.resources.farming.urgent_rot_hours);
    let needs_crew = if !zone.harvest_disabled && stats.mature_cells + stats.withered_cells > 0 { stats.harvesters == 0 }
        else { stats.waiting_cells > 0 && stats.tillers == 0 };
    let mut notes = Vec::new();
    if zone.harvest_disabled { notes.push("保留成熟作物".into()); }
    if let Some(t) = stats.first_rot_hours { notes.push(format!("最早枯萎 {}", duration(t))); }
    if stats.giant_cells > 0 { notes.push(format!("巨型 {} 株", stats.giant_cells)); }
    if stats.pollinated_cells > 0 { notes.push(format!("已授粉 {} 株", stats.pollinated_cells)); }
    if stats.unreachable_cells > 0 { notes.push(format!("断路 {} 格", stats.unreachable_cells)); }
    if stats.unusable_cells > 0 { notes.push(format!("无法耕作 {} 格", stats.unusable_cells)); }
    if stats.retry_cells > 0 { notes.push(format!("等重试 {} 格", stats.retry_cells)); }
    if let Some(t) = stats.next_mature_hours { notes.push(format!("下次成熟 {}", duration(t))); }
    if stats.previous_cells > 0 { notes.push(format!("上茬 {} 株", stats.previous_cells)); }
    if stats.obstructed_cells > 0 { notes.push(format!("待清障 {} 格", stats.obstructed_cells)); }
    if notes.is_empty() { notes.push(format!("已派工 {} 格 · 种植垄 {} 格", stats.reserved_cells, stats.plantable_total)); }
    let line = Rect::from_min_size(body.min + vec2(0.0, 178.0), vec2(body.width(), 26.0));
    let color = if urgent || stats.unreachable_cells + stats.unusable_cells > 0 {
        Color32::from_rgb(255, 186, 109)
    } else { Color32::from_rgb(220, 212, 190) };
    let summary = notes[..notes.len().min(2)].join(" · ");
    skin::fitted_caption(ui, line, Align2::CENTER_CENTER, &summary, 14.5, 12.0, color);
    ui.interact(line, ui.id().with("farm_clock"), Sense::hover()).on_hover_ui(|ui| {
        for note in notes { ui.label(note); }
        ui.weak("按当前天气、季节和生长加成估算。条件改变时会重新计算。");
    });
    if !own { return; }
    let roster = !town.town_alert && (needs_crew || !town.work_enabled.job);
    let (label, tip, pos) = if full {
        ("查看库存", "库存已满。消耗或出售物品后可以继续清障和装新篮。", None)
    } else if roster {
        ("居民名册", "检查农夫的本职工作开关和外派情况", None)
    } else if let Some(pos) = stats.first_unreachable {
        ("定位断路", "查看工人无法抵达的田格，检查这一格和周围的道路", Some(pos))
    } else if urgent && let Some(pos) = stats.first_rot_pos {
        ("定位抢收", "查看最早将枯萎的作物", Some(pos))
    } else if let Some((pos, cause)) = stats.first_soil_issue {
        let label = match cause {
            SoilBlock::Flooded => ("定位积水", "田格被水淹没，水退后可以继续耕种"),
            SoilBlock::MissingSoil => ("定位缺土", "田格下方缺少可耕作的草地或泥土"),
            SoilBlock::Occupied => ("定位占地", "田格被实体占用，请先移走遮挡物"),
            SoilBlock::Vegetation => ("定位障碍", "查看阻挡整地或播种的植被"),
        };
        (label.0, label.1, Some(pos))
    } else if stats.blocked_planting {
        ("更换作物", "查看可用种子与选种所需的农夫等级", None)
    } else if let Some(pos) = stats.first_rot_pos.filter(|_| stats.first_rot_hours.is_some_and(f32::is_finite)) {
        ("定位作物", "查看最早将枯萎的作物", Some(pos))
    } else { return };
    let button = Rect::from_min_max(pos2(body.left() + 136.0, body.bottom() - 44.0), body.max - vec2(62.0, 0.0));
    skin::region(ui, button, |ui| {
        let response = skin_button_variant(ui, tex, assets, label, button.size(), SkinButtonStyle::Metal);
        if !response.on_hover_text(tip).clicked() { return; }
        actions.clicked_ui = true;
        if let Some(pos) = pos {
            actions.focus_pos = Some(pos);
            actions.small_click = true;
        } else if full {
            if !state.show_town_panel { activate(Command::Panel(ManagementPanel::Town), state, tool, actions); }
            state.town_tab = 1;
            state.town_inv_filter = 0;
            state.town_inv_search.clear();
        } else if !roster {
            super::clear_palette_session(ui.ctx());
            state.show_crop_palette_for = Some(zone.id);
        } else if !state.show_citizens_panel {
            activate(Command::Panel(ManagementPanel::Citizens), state, tool, actions);
        }
    });
}
