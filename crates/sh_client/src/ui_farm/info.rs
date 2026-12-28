use sh_assets::i18n as lang;
use super::progress::duration;
use egui::{Color32, Ui};
use sh_assets::i18n::t;
use sh_sim::{CropDef, CropId, FarmZone, FarmZoneStats, GameWorld, JobId};

const COLOR_OK: Color32 = Color32::from_rgb(174, 224, 140);
const COLOR_WARN: Color32 = Color32::from_rgb(244, 198, 108);
const COLOR_ERR: Color32 = Color32::from_rgb(244, 152, 118);
const COLOR_GOLD: Color32 = Color32::from_rgb(254, 219, 23);

//本城在职农夫的人数与最高等级。
#[derive(Clone, Copy, Default)]
pub(super) struct FarmerStaff {
    pub count: usize,
    pub max_level: u8,
}

//仅统计目标城镇自己的在职农夫，避免联机混入他城等级。
pub(super) fn farmer_staff(world: &GameWorld, owner: u8) -> FarmerStaff {
    let (count, max_level) = world.job_staff_stats(owner, JobId::Farmer);
    FarmerStaff { count, max_level }
}

//安全读取作物定义，防止无效编号越界。
pub(super) fn crop_def(world: &GameWorld, crop: CropId) -> Option<&CropDef> {
    world.crops.items.get(crop.0 as usize)
}

//读取作物或休耕显示名。
pub(super) fn crop_display_name(world: &GameWorld, crop: Option<CropId>) -> String {
    crop.and_then(|id| crop_def(world, id))
        .map_or_else(|| t("stonehearth.ui.game.zones_mode.farm.fallow_name"), |def| def.display_name.clone())
}

//生成作物等级锁定原因，附带本城当前农夫状况便于定位缺口。
pub(super) fn lock_reason(crop: &CropDef, staff: FarmerStaff) -> Option<String> {
    if staff.max_level >= crop.level_requirement {
        return None;
    }
    let base = format!(
        "{} {} {} {}",
        t("stonehearth.ui.game.show_workshop.level_requirement_needed").trim(),
        t("stonehearth.jobs.farmer.farmer_description.display_name"),
        t("stonehearth.ui.game.show_workshop.level_requirement_level").trim(),
        crop.level_requirement,
    );
    Some(if staff.count == 0 {
        lang::trf("ui.farm.active_farmers_2", &[format_args!("{base}")])
    } else {
        lang::trf("ui.farm.current_highest_lv", &[format_args!("{base}"), format_args!("{}", staff.max_level)])
    })
}

//返回当前生态下的适宜季节短文本，未限定季节时返回空串。
pub(super) fn season_names(world: &GameWorld, crop: &CropDef) -> String {
    let Some(list) = crop.preferred_by_biome.get(&world.biome).or_else(|| crop.preferred_by_biome.get(&world.biome.base())) else {
        return String::new();
    };
    list.iter().map(|s| s.label()).collect::<Vec<_>>().join(lang::tr("ui.common.list_separator"))
}

//整理当前生态与当前季节下的生长速率说明。
pub(super) fn season_tooltip_line(world: &GameWorld, crop: &CropDef) -> (String, bool) {
    let biome = world.resources.biome_label(world.biome);
    let cur = world.season.label();
    let preferred = crop.is_preferred_in_biome(world.biome, world.season);
    let names = season_names(world, crop);
    if names.is_empty() {
        return (lang::trf("ui.farm.fit_season_all_seasons_fit", &[format_args!("{biome}"), format_args!("{cur}")]), true);
    }
    let percent = crop.growth_rate_in_biome(world.biome, world.season) * 100.0;
    let rate = lang::trf("ui.farm.current_season_first_stage_planting", &[format_args!("{cur}"), format_args!("{percent:.0}")]);
    (lang::trf("ui.farm.fit_season", &[format_args!("{biome}"), format_args!("{names}"), format_args!("{rate}")]), preferred)
}

//查询作物对应的种子物品与王国初始解锁来源。
fn seed_source_line(world: &GameWorld, owner: u8, crop: &CropDef) -> Option<String> {
    let player = world.players.iter().find(|p| p.player_id == owner)?;
    let is_initial = world.resources.vanilla.as_ref()
        .is_some_and(|v| v.initial_crops(player.kingdom_idx, player.kingdom_profile).contains(&crop.key));
    let seed_name = world
        .resources
        .items
        .iter()
        .find(|res| res.meta.unlock_crop.as_deref() == Some(crop.key.as_str()))
        .map(|res| res.display_name.as_str());
    match (seed_name, is_initial) {
        (Some(seed), true) => Some(lang::trf("ui.farm.source_seeds_initial_crops_corresponding", &[format_args!("{seed}")])),
        (Some(seed), false) => Some(lang::trf("ui.farm.corresponding_feeds_seeding_non_consumption", &[format_args!("{seed}")])),
        (None, true) => Some(lang::tr("ui.farm.source_seeds_kingdom_s_initial").to_owned()),
        (None, false) if world.crop_known(owner, &crop.key) => {
            Some(lang::tr("ui.farm.source_seeds_city_unlocked_sowns").to_owned())
        }
        _ => None,
    }
}

//统计本城库存中尚未使用且可解锁新作物的种子，仅在悬停时按需查询。
fn unused_seed_hint(ui: &Ui, world: &GameWorld, owner: u8) -> Option<String> {
    let mut seeds = super::seeds::stock(ui.ctx(), world, owner);
    seeds.dedup_by_key(|s| s.kind);
    if seeds.is_empty() { return None; }
    let names: Vec<_> = seeds.iter().take(3).map(|s| world.resources.get(s.kind).display_name.as_str()).collect();
    let mut summary = names.join(lang::tr("ui.common.list_separator"));
    if seeds.len() > names.len() { summary.push_str(&lang::trf("ui.farm.wait_plant", &[format_args!("{}", seeds.len())])); }
    Some(lang::trf("ui.farm.available_feeds_use_top_crop", &[format_args!("{summary}")]))
}

//说明改种的等级门槛和现有农田能否继续播种。
fn draw_farmer_requirement(ui: &mut Ui, crop: &CropDef, staff: FarmerStaff, selected: bool) {
    let farmer = t("stonehearth.jobs.farmer.farmer_description.display_name");
    if selected && staff.max_level < crop.level_requirement {
        ui.label(lang::trf("ui.farm.re_specify_needs_lv_honda", &[format_args!("{farmer}"), format_args!("{}", crop.level_requirement)]));
        if staff.count == 0 { ui.colored_label(COLOR_WARN, lang::tr("ui.farm.active_farmers_town")); }
    } else if let Some(reason) = lock_reason(crop, staff) {
        ui.colored_label(COLOR_ERR, lang::trf("ui.farm.selection_requirements", &[format_args!("{reason}")]));
    } else if staff.count == 0 {
        ui.colored_label(
            COLOR_WARN,
            lang::trf("ui.farm.selection_requirements_lv_active_farmers", &[format_args!("{farmer}"), format_args!("{}", crop.level_requirement)]),
        );
    } else {
        ui.label(lang::trf("ui.farm.selection_requirements_lv_service_people", &[format_args!("{farmer}"),
                format_args!("{}", crop.level_requirement),
                format_args!("{}", staff.count),
                format_args!("{}", staff.max_level)]));
    }
}

//按候选作物自身的取水半径估算本田产量与成熟时间。
fn field_conditions(ui: &mut Ui, world: &GameWorld, zone: &FarmZone, stats: &FarmZoneStats, crop: &CropDef) {
    let catalog = &world.resources.water;
    let factor = zone.water.factor(catalog, Some(crop.id));
    let winter = zone.winter_exposed(world) && stats.exposed_cells > 0;
    if winter {
        ui.colored_label(COLOR_WARN, lang::trf("ui.farm.winter_tip", &[format_args!("{}", stats.exposed_cells)]));
    }
    let cells = stats.plantable_total - if winter { stats.exposed_cells } else { 0 };
    let yield_count = cells * usize::from(crop.stacks_per_harvest);
    ui.label(lang::trf("ui.farm.crop_yield", &[format_args!("{cells}"), format_args!("{}", stats.plantable_total),
        format_args!("{}", crop.stacks_per_harvest), format_args!("{yield_count}")]));
    if let Some(rule) = catalog.crops.get(&crop.id) {
        let unit = f32::from(sh_sim::hydrology::MAX_WATER_MASS);
        let water = zone.water.volume[rule.radius as usize] as f32 / unit;
        let need = rule.minimum as f32 / unit;
        ui.label(lang::trf("ui.farm.crop_water", &[format_args!("{}", rule.radius),
            format_args!("{water:.1}"), format_args!("{need:.1}"), format_args!("{factor:.2}")]));
        ui.weak(lang::trf("ui.farm.crop_rates", &[format_args!("{:.0}", f32::from(rule.dry) / 10.0),
            format_args!("{:.0}", f32::from(rule.irrigated) / 10.0), format_args!("{:.0}", f32::from(rule.flooded) / 10.0)]));
    }
    ui.label(lang::trf("ui.farm.exposure", &[format_args!("{}", stats.exposed_cells),
        format_args!("{}", stats.plantable_total - stats.exposed_cells), format_args!("{}", zone.water.flooded)]));
    if cells > 0 {
        let hours = world.field_sowing_hours(zone.owner, crop.id, factor);
        ui.label(lang::trf("ui.farm.after_seeding_grow_up", &[format_args!("{}", duration(hours))]));
        ui.weak(lang::tr("ui.farm.counted_weather_forecast_season_change"));
    }
}

//绘制作物选择面板中单个作物格的完整悬停说明。
pub(super) fn draw_crop_hover(
    ui: &mut Ui,
    world: &GameWorld,
    zone: &FarmZone,
    stats: &FarmZoneStats,
    crop: &CropDef,
    staff: FarmerStaff,
    is_selected: bool,
) {
    ui.set_max_width(340.0);
    ui.strong(&crop.display_name);
    if !crop.description.is_empty() {
        ui.label(&crop.description);
    }
    ui.separator();
    draw_farmer_requirement(ui, crop, staff, is_selected);
    let (season_line, preferred) = season_tooltip_line(world, crop);
    ui.colored_label(if preferred { COLOR_OK } else { COLOR_WARN }, season_line);
    field_conditions(ui, world, zone, stats, crop);
    if let Some(seed_line) = seed_source_line(world, zone.owner, crop) {
        ui.label(seed_line);
    }
    if let Some(drop) = world.resources.items.get(crop.drop_resource.0 as usize) {
        let rot = if crop.rot_stage.is_some() { lang::tr("ui.farm.s_too_old_die") } else { lang::tr("ui.farm.when_re_mature_don_t") };
        ui.weak(lang::trf("ui.farm.harvest", &[format_args!("{}", drop.display_name), format_args!("{rot}")]));
    }
    if is_selected {
        ui.colored_label(COLOR_GOLD, lang::tr("ui.farm.field_growing_crop"));
    } else if staff.max_level < crop.level_requirement {
        ui.weak(lang::tr("ui.farm.choose_when_meet_requirements_farmer"));
    }
}

//绘制休耕选项的悬停说明。
pub(super) fn draw_fallow_hover(ui: &mut Ui, staff: FarmerStaff, is_selected: bool) {
    ui.set_max_width(320.0);
    ui.strong(t("stonehearth.ui.game.zones_mode.farm.fallow_name"));
    ui.label(t("stonehearth.ui.game.zones_mode.farm.fallow_description"));
    ui.separator();
    ui.label(lang::tr("ui.farm.seasons_seeds_affected_seasons_seeds"));
    if staff.count == 0 {
        ui.colored_label(COLOR_WARN, lang::tr("ui.farm.occupational_status_currently_unemployed_farmers"));
    } else {
        ui.label(lang::trf("ui.farm.occupational_status_active_farmers_people", &[format_args!("{}", staff.count), format_args!("{}", staff.max_level)]));
    }
    if is_selected {
        ui.colored_label(COLOR_GOLD, lang::tr("ui.farm.fields_currently_spa"));
    }
}

//绘制农田管理窗口中央作物格的详细悬停说明。
pub(super) fn draw_slot_hover(
    ui: &mut Ui,
    world: &GameWorld,
    zone: &FarmZone,
    stats: &FarmZoneStats,
    own: bool,
    staff: FarmerStaff,
) {
    ui.set_max_width(350.0);
    let name = if zone.has_set_crop { crop_display_name(world, zone.crop) } else { lang::tr("ui.farm.selected_2").into() };
    ui.strong(lang::trf("ui.farm.blocks_2", &[format_args!("{name}"),
                        format_args!("{}", zone.size_xz.x),
                        format_args!("{}", zone.size_xz.y)]));
    let remaining = stats.growing_cells + stats.mature_cells + stats.withered_cells;
    ui.label(lang::trf("ui.farm.whole_place_blocks_plant", &[format_args!("{}", stats.tilled_cells),
                        format_args!("{}", stats.total_cells),
                        format_args!("{remaining}"),
                        format_args!("{}", stats.plantable_total)]));
    if stats.reserved_cells > 0 { ui.label(lang::trf("ui.farm.workers_assigned_blocks", &[format_args!("{}", stats.reserved_cells)])); }
    if stats.previous_cells > 0 {
        let text = if zone.crop.is_none() {
            lang::trf("ui.farm.i_ll_keep_till_i", &[format_args!("{}", stats.previous_cells)])
        } else {
            lang::trf("ui.farm.s_another_one_plants_clean", &[format_args!("{}", stats.previous_cells)])
        };
        ui.colored_label(COLOR_WARN, text);
    }
    if let Some(h) = stats.next_mature_hours { ui.label(lang::trf("ui.farm.early_maturity_expected", &[format_args!("{}", duration(h))])); }
    if stats.renewing_cells > 0 {
        ui.label(lang::trf("ui.farm.regenerative_zen_where_sleeping_season", &[format_args!("{}", stats.renewing_cells), format_args!("{}", stats.dormant_cells)]));
    }
    if let Some(h) = stats.first_rot_hours { ui.colored_label(COLOR_WARN, lang::trf("ui.farm.s_expected_die_earliest", &[format_args!("{}", duration(h))])); }
    if world.town(zone.owner).inventory_full() && stats.mature_cells > 0 {
        ui.colored_label(COLOR_ERR, lang::tr("ui.farm.we_t_load_new_basket"));
    }
    if stats.obstructed_cells > 0 {
        ui.colored_label(COLOR_WARN, lang::trf("ui.farm.yes_vegetation_still_cleared_cannot", &[format_args!("{}", stats.obstructed_cells)]));
    }
    if stats.unusable_cells > 0 {
        ui.colored_label(COLOR_ERR, lang::trf("ui.farm.yes_water_soil_scarcity_occupation", &[format_args!("{}", stats.unusable_cells)]));
    }
    if stats.unreachable_cells > 0 {
        ui.colored_label(COLOR_ERR, lang::trf("ui.farm.workers_t_get_gale_check", &[format_args!("{}", stats.unreachable_cells)]));
    }
    ui.label(lang::trf("ui.farm.growing_accomplishable_decay", &[format_args!("{}", stats.growing_cells),
            format_args!("{}", stats.mature_cells),
            format_args!("{}", stats.withered_cells)]));
    ui.separator();
    if let Some(crop) = zone.crop.and_then(|id| crop_def(world, id)) {
        draw_farmer_requirement(ui, crop, staff, !stats.blocked_planting);
        let (season_line, preferred) = season_tooltip_line(world, crop);
        ui.colored_label(if preferred { COLOR_OK } else { COLOR_WARN }, season_line);
        field_conditions(ui, world, zone, stats, crop);
        if let Some(seed_line) = seed_source_line(world, zone.owner, crop) {
            ui.label(seed_line);
        }
    } else {
        ui.label(if zone.has_set_crop { lang::tr("ui.farm.farmers_will_clean_up_clean") }
            else { lang::tr("ui.farm.crops_have_chosen_yet_farmers") });
        if staff.count == 0 {
            ui.colored_label(COLOR_WARN, lang::tr("ui.farm.state_occupation_currently_without_working"));
        } else {
            ui.label(lang::trf("ui.farm.occupational_status_active_farmers_people", &[format_args!("{}", staff.count), format_args!("{}", staff.max_level)]));
        }
    }
    if own {
        if let Some(seeds) = unused_seed_hint(ui, world, zone.owner) {
            ui.colored_label(Color32::from_rgb(184, 218, 255), seeds);
        }
        ui.weak(lang::tr("ui.farm.click_icon_select_replace_crops"));
    } else {
        ui.weak(lang::tr("ui.farm.farm_belonging_other_towns_unable"));
    }
}

//生成农田管理窗口下方单行实时状态摘要。
pub(super) fn farm_summary_line(
    world: &GameWorld,
    zone: &FarmZone,
    stats: &FarmZoneStats,
    staff: FarmerStaff,
) -> (String, Color32) {
    let town = world.town(zone.owner);
    let dims = lang::trf("ui.farm.blocks", &[format_args!("{}", zone.size_xz.x), format_args!("{}", zone.size_xz.y)]);
    let normal = Color32::from_rgb(232, 226, 210);
    let all_unreachable = stats.waiting_cells > 0 && stats.unreachable_cells >= stats.waiting_cells;

    let harvest = stats.mature_cells + stats.withered_cells > 0;
    let state = if stats.mature_cells > 0 { lang::trf("ui.farm.accomplishable_stan", &[format_args!("{}", stats.mature_cells)]) }
        else if stats.withered_cells > 0 { lang::trf("ui.farm.dung_stan", &[format_args!("{}", stats.withered_cells)]) }
        else { dims.clone() };
    if town.town_alert { return (lang::trf("ui.farm.farm_work_suspended_city_s", &[format_args!("{state}")]), COLOR_ERR); }
    if !town.work_enabled.job { return (lang::trf("ui.farm.towns_have_suspended_their_jobs", &[format_args!("{state}")]), COLOR_ERR); }
    if town.inventory_full() && stats.mature_cells > 0 {
        return (lang::trf("ui.farm.all_right_hold_new_basket", &[format_args!("{state}")]), COLOR_ERR);
    }
    if all_unreachable { return (lang::trf("ui.farm.s_way_out", &[format_args!("{state}"), format_args!("{}", stats.waiting_cells)]), COLOR_ERR); }
    if stats.waiting_cells > 0 && stats.waiting_cells == stats.retry_cells {
        return (lang::trf("ui.farm.search_failed_try_again_later", &[format_args!("{state}")]), COLOR_WARN);
    }
    if harvest && stats.harvesters == 0 {
        return (lang::trf("ui.farm.one_collect_clean_up", &[format_args!("{state}")]), COLOR_ERR);
    }
    if stats.mature_cells > 0 {
        let urgent_rot = stats.first_rot_hours.is_some_and(|h| h <= world.resources.farming.urgent_rot_hours);
        if urgent_rot {
            return (lang::trf("ui.farm.accomplishable_s_dying", &[format_args!("{dims}"), format_args!("{}", stats.mature_cells)]), COLOR_WARN);
        }
        if stats.withered_cells > 0 {
            return (lang::trf("ui.farm.accomplishable_decay", &[format_args!("{dims}"),
                format_args!("{}", stats.mature_cells),
                format_args!("{}", stats.withered_cells)]), COLOR_WARN);
        }
        if zone.crop.is_none() {
            return (lang::trf("ui.farm.accomplishable_tillage", &[format_args!("{dims}"), format_args!("{}", stats.mature_cells)]), COLOR_OK);
        }
        return (lang::trf("ui.farm.accomplishable_growing", &[format_args!("{dims}"),
                            format_args!("{}", stats.mature_cells),
                            format_args!("{}", stats.growing_cells)]), COLOR_OK);
    }

    if stats.withered_cells > 0 {
        return (lang::trf("ui.farm.clear_dead_strain_stan", &[format_args!("{dims}"), format_args!("{}", stats.withered_cells)]), COLOR_WARN);
    }
    if zone.crop.is_none() && !zone.has_set_crop {
        return (lang::trf("ui.farm.selected", &[format_args!("{dims}")]), COLOR_WARN);
    }
    if stats.blocked_planting {
        return (lang::trf("ui.farm.crop_unlocked_please_use_seed", &[format_args!("{dims}")]), COLOR_ERR);
    }
    if stats.waiting_cells > 0 && stats.tillers == 0 {
        let why = if staff.count == 0 { lang::tr("ui.farm.active_farmers") } else { lang::tr("ui.farm.none_active_farmers_pick_up") };
        return (format!("{dims} · {why}"), COLOR_WARN);
    }
    if zone.crop.is_none() && stats.tilled_cells == stats.total_cells {
        let next = if stats.previous_cells > 0 { lang::trf("ui.farm.extinction_stan", &[format_args!("{}", stats.previous_cells)]) } else { lang::tr("ui.farm.hold_planting").to_owned() };
        return (lang::trf("ui.farm.tillage", &[format_args!("{dims}"), format_args!("{next}")]), normal);
    }
    (lang::trf("ui.farm.whole_place_growing", &[format_args!("{dims}"),
                format_args!("{}", stats.tilled_cells),
                format_args!("{}", stats.total_cells),
                format_args!("{}", stats.growing_cells)]), normal)
}
