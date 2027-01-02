use sh_assets::i18n as lang;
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
    if !hours.is_finite() { return lang::tr("ui.farm.time_out").into(); }
    if hours < 1.0 { lang::trf("ui.farm.within_minutes", &[format_args!("{}", (hours * 60.0).ceil().max(1.0) as u32)]) }
    else if hours < 24.0 { lang::trf("ui.farm.approximately_hours", &[format_args!("{hours:.1}")]) }
    else { lang::trf("ui.farm.approximately_days", &[format_args!("{:.1}", hours / 24.0)]) }
}

//水量按当前作物的灌溉范围折算，日照根据种植点露天比例和昼夜亮度估计。
pub(super) fn environment(ui: &mut Ui, body: Rect, world: &GameWorld, zone: &FarmZone, stats: &FarmZoneStats) {
    let rule = zone.crop.and_then(|id| world.resources.water.crops.get(&id));
    let radius = rule.map_or(0, |r| r.radius);
    let mass = zone.water.volume[radius as usize];
    let volume = mass as f32 / f32::from(sh_sim::hydrology::MAX_WATER_MASS);
    let daylight = 1.0 - world.calendar.lighting_sample(world.biome, world.season).night_factor;
    let light = 100.0 * daylight * stats.exposed_cells as f32 / stats.plantable_total.max(1) as f32;
    let rate = zone.water.factor(&world.resources.water, zone.crop);
    let text = lang::trf("ui.farm.water_light", &[format_args!("{volume:.1}"), format_args!("{light:.0}"), format_args!("{rate:.2}")]);
    let line = Rect::from_min_size(body.min + vec2(0.0, 205.0), vec2(body.width(), 28.0));
    let color = if zone.water.flooded > 0 || rule.is_some_and(|r| mass < r.minimum) {
        Color32::from_rgb(255, 193, 100)
    } else { Color32::from_rgb(170, 220, 248) };
    skin::fitted_caption(ui, line, Align2::CENTER_CENTER, &text, 15.0, 12.0, color);
    ui.interact(line, ui.id().with("farm_environment"), Sense::hover()).on_hover_ui(|ui| {
        ui.label(lang::trf("ui.farm.environment_tip", &[format_args!("{radius}"), format_args!("{}", zone.water.flooded),
            format_args!("{}", stats.exposed_cells), format_args!("{}", stats.plantable_total)]));
        if let Some(r) = rule {
            let minimum = r.minimum as f32 / f32::from(sh_sim::hydrology::MAX_WATER_MASS);
            ui.label(lang::trf("ui.farm.irrigation_target", &[format_args!("{minimum:.1}")]));
        }
    });
}

//播种和收获独立判断。查看问题只切换面板或镜头，不改变种植命令。
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, body: Rect, world: &GameWorld,
    zone: &FarmZone, stats: &FarmZoneStats, own: bool, state: &mut UiState,
    tool: &mut ToolMode, actions: &mut UiActions,
) {
    let town = world.town(zone.owner);
    let full = town.inventory_full() && !zone.harvest_disabled && stats.mature_cells > 0;
    let urgent = stats.first_rot_hours.is_some_and(|t| t <= world.resources.farming.urgent_rot_hours);
    let needs_crew = if !zone.harvest_disabled && stats.mature_cells + stats.withered_cells > 0 { stats.harvesters == 0 }
        else { stats.waiting_cells > 0 && stats.tillers == 0 };
    let mut notes = Vec::new();
    if stats.dormant_cells > 0 {
        notes.push(lang::trf("ui.farm.dormant", &[format_args!("{}", stats.dormant_cells)]));
    }
    if zone.winter_exposed(world) && stats.exposed_cells > 0 {
        notes.push(lang::trf("ui.farm.winter_pause", &[format_args!("{}", stats.exposed_cells)]));
    }
    if zone.harvest_disabled { notes.push(lang::tr("ui.farm.retention_mature_crops").into()); }
    if let Some(t) = stats.first_rot_hours { notes.push(lang::trf("ui.farm.first_die", &[format_args!("{}", duration(t))])); }
    if stats.giant_cells > 0 { notes.push(lang::trf("ui.farm.macro_stan", &[format_args!("{}", stats.giant_cells)])); }
    if stats.pollinated_cells > 0 { notes.push(lang::trf("ui.farm.pollination_stan", &[format_args!("{}", stats.pollinated_cells)])); }
    if stats.unreachable_cells > 0 { notes.push(lang::trf("ui.farm.break_road_blocks", &[format_args!("{}", stats.unreachable_cells)])); }
    if stats.unusable_cells > 0 { notes.push(lang::trf("ui.farm.i_t_cultivate_blocks", &[format_args!("{}", stats.unusable_cells)])); }
    if stats.retry_cells > 0 { notes.push(lang::trf("ui.farm.waiting_try_again_blocks", &[format_args!("{}", stats.retry_cells)])); }
    if let Some(t) = stats.next_mature_hours { notes.push(lang::trf("ui.farm.next_time_ll_grow_up", &[format_args!("{}", duration(t))])); }
    if stats.previous_cells > 0 { notes.push(lang::trf("ui.farm.hit_stan", &[format_args!("{}", stats.previous_cells)])); }
    if stats.obstructed_cells > 0 { notes.push(lang::trf("ui.farm.cleared_blocks", &[format_args!("{}", stats.obstructed_cells)])); }
    if notes.is_empty() { notes.push(lang::trf("ui.farm.workers_assigned_blocks_cultivation_blocks", &[format_args!("{}", stats.reserved_cells), format_args!("{}", stats.plantable_total)])); }
    let line = Rect::from_min_size(body.min + vec2(0.0, 178.0), vec2(body.width(), 26.0));
    let color = if urgent || stats.unreachable_cells + stats.unusable_cells > 0 {
        Color32::from_rgb(255, 186, 109)
    } else { Color32::from_rgb(220, 212, 190) };
    let summary = notes[..notes.len().min(2)].join(" · ");
    skin::fitted_caption(ui, line, Align2::CENTER_CENTER, &summary, 14.5, 12.0, color);
    ui.interact(line, ui.id().with("farm_clock"), Sense::hover()).on_hover_ui(|ui| {
        for note in notes { ui.label(note); }
        ui.weak(lang::tr("ui.farm.when_conditions_change_recalculate"));
    });
    if !own { return; }
    let roster = !town.town_alert && (needs_crew || !town.work_enabled.job);
    let (label, tip, pos) = if full {
        (lang::tr("ui.farm.view_inventory"), lang::tr("ui.farm.inventory_full"), None)
    } else if roster {
        (lang::tr("ui.farm.hearthlings"), lang::tr("ui.farm.checking_farmers_work_switches_assignments"), None)
    } else if let Some(pos) = stats.first_unreachable {
        (lang::tr("ui.farm.find_blocked_path"), lang::tr("ui.farm.check_fields_where_workers_unable"), Some(pos))
    } else if urgent && let Some(pos) = stats.first_rot_pos {
        (lang::tr("ui.farm.locate_emergency_harvest"), lang::tr("ui.farm.look_first_crops_will_die"), Some(pos))
    } else if let Some((pos, cause)) = stats.first_soil_issue {
        let label = match cause {
            SoilBlock::Flooded => (lang::tr("ui.farm.position_water"), lang::tr("ui.farm.field_flooded_water_continue_grow")),
            SoilBlock::MissingSoil => (lang::tr("ui.farm.position_soil"), lang::tr("ui.farm.lack_arable_grassland_soil_below")),
            SoilBlock::Occupied => (lang::tr("ui.farm.location"), lang::tr("ui.farm.field_occupied_entity_please_remove")),
            SoilBlock::Vegetation => (lang::tr("ui.farm.positioning_barriers"), lang::tr("ui.farm.see_vegetation_blocks_ground_sows")),
        };
        (label.0, label.1, Some(pos))
    } else if stats.blocked_planting {
        (lang::tr("ui.farm.crop_replacement"), lang::tr("ui.farm.view_available_seeds_farmer_level"), None)
    } else if let Some(pos) = stats.first_rot_pos.filter(|_| stats.first_rot_hours.is_some_and(f32::is_finite)) {
        (lang::tr("ui.farm.looping_crops"), lang::tr("ui.farm.look_first_crops_will_die"), Some(pos))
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
