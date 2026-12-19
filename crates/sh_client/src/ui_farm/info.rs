use super::progress::duration;
use egui::{Color32, Ui};
use sh_assets::i18n::t;
use sh_sim::{CropDef, CropId, FarmZone, FarmZoneStats, GameWorld, JobId, KingdomKind};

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
        format!("{base}（当前无在职农夫）")
    } else {
        format!("{base}（当前最高 Lv.{}）", staff.max_level)
    })
}

//返回当前生态下的适宜季节短文本，未限定季节时返回空串。
pub(super) fn season_names(world: &GameWorld, crop: &CropDef) -> String {
    let Some(list) = crop.preferred_by_biome.get(&world.biome).or_else(|| crop.preferred_by_biome.get(&world.biome.base())) else {
        return String::new();
    };
    list.iter().map(|s| s.label()).collect::<Vec<_>>().join("、")
}

//整理当前生态与当前季节下的生长速率说明。
pub(super) fn season_tooltip_line(world: &GameWorld, crop: &CropDef) -> (String, bool) {
    let biome = world.resources.biome_label(world.biome);
    let cur = world.season.label();
    let preferred = crop.is_preferred_in_biome(world.biome, world.season);
    let names = season_names(world, crop);
    if names.is_empty() {
        return (format!("适宜季节（{biome}）：全季适宜 · 当前{cur}季生长正常"), true);
    }
    let percent = crop.growth_rate_in_biome(world.biome, world.season) * 100.0;
    let rate = format!("当前{cur}季，播种首阶段的季节倍率 {percent:.0}%");
    (format!("适宜季节（{biome}）：{names} · {rate}"), preferred)
}

//查询作物对应的种子物品与王国初始解锁来源。
fn seed_source_line(world: &GameWorld, owner: u8, crop: &CropDef) -> Option<String> {
    let kingdom = world.player_kingdom(owner);
    let kidx = KingdomKind::ALL.iter().position(|&k| k == kingdom)?;
    let is_initial = world
        .resources
        .vanilla
        .as_ref()
        .is_some_and(|v| v.ecology.kingdoms[kidx].initial_crops.contains(&crop.key));
    let seed_name = world
        .resources
        .items
        .iter()
        .find(|res| res.meta.unlock_crop.as_deref() == Some(crop.key.as_str()))
        .map(|res| res.display_name.as_str());
    match (seed_name, is_initial) {
        (Some(seed), true) => Some(format!("种子来源：初始作物，对应种子「{seed}」（播种不消耗种子）")),
        (Some(seed), false) => Some(format!("对应种子「{seed}」，播种不消耗种子")),
        (None, true) => Some("种子来源：王国初始作物（播种不消耗种子）".to_owned()),
        (None, false) if world.crop_known(owner, &crop.key) => {
            Some("种子来源：本城已解锁（播种不消耗种子）".to_owned())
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
    let mut summary = names.join("、");
    if seeds.len() > names.len() { summary.push_str(&format!("等 {} 种", seeds.len())); }
    Some(format!("可用种子 {summary}（在作物列表顶部使用）"))
}

//说明改种的等级门槛和现有农田能否继续播种。
fn draw_farmer_requirement(ui: &mut Ui, crop: &CropDef, staff: FarmerStaff, selected: bool) {
    let farmer = t("stonehearth.jobs.farmer.farmer_description.display_name");
    if selected && staff.max_level < crop.level_requirement {
        ui.label(format!("重新选种需要{farmer} Lv.{}，本田可由任意等级的农夫补种。", crop.level_requirement));
        if staff.count == 0 { ui.colored_label(COLOR_WARN, "本城暂无在职农夫"); }
    } else if let Some(reason) = lock_reason(crop, staff) {
        ui.colored_label(COLOR_ERR, format!("选种要求：{reason}"));
    } else if staff.count == 0 {
        ui.colored_label(
            COLOR_WARN,
            format!("选种要求：{farmer} Lv.{}（当前无在职农夫，暂无法耕作）", crop.level_requirement),
        );
    } else {
        ui.label(format!(
            "选种要求：{farmer} Lv.{}（在职 {} 人，最高 Lv.{}）",
            crop.level_requirement, staff.count, staff.max_level
        ));
    }
}

//绘制作物选择面板中单个作物格的完整悬停说明。
pub(super) fn draw_crop_hover(
    ui: &mut Ui,
    world: &GameWorld,
    owner: u8,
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
    ui.label(format!("播种后 {} 成熟", duration(world.sowing_hours(owner, crop.id))));
    ui.weak("已计入天气预报和换季，超出预报的时段按当季平均生长速度估算。");
    if let Some(seed_line) = seed_source_line(world, owner, crop) {
        ui.label(seed_line);
    }
    if let Some(drop) = world.resources.items.get(crop.drop_resource.0 as usize) {
        let rot = if crop.rot_stage.is_some() { "成熟过久会枯萎" } else { "成熟后不会枯萎" };
        ui.weak(format!("收获产物：{} · {rot}", drop.display_name));
    }
    if is_selected {
        ui.colored_label(COLOR_GOLD, "当前田块正在种植此作物");
    } else if staff.max_level < crop.level_requirement {
        ui.weak("达到农夫等级要求后即可选用");
    }
}

//绘制休耕选项的悬停说明。
pub(super) fn draw_fallow_hover(ui: &mut Ui, staff: FarmerStaff, is_selected: bool) {
    ui.set_max_width(320.0);
    ui.strong(t("stonehearth.ui.game.zones_mode.farm.fallow_name"));
    ui.label(t("stonehearth.ui.game.zones_mode.farm.fallow_description"));
    ui.separator();
    ui.label("季节与种子：不受季节影响，无需种子，不会播种新植株");
    if staff.count == 0 {
        ui.colored_label(COLOR_WARN, "职业状态：当前无在职农夫");
    } else {
        ui.label(format!("职业状态：在职农夫 {} 人（最高 Lv.{}）", staff.count, staff.max_level));
    }
    if is_selected {
        ui.colored_label(COLOR_GOLD, "当前田块处于休耕状态");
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
    let name = if zone.has_set_crop { crop_display_name(world, zone.crop) } else { "尚未选种".into() };
    ui.strong(format!("{name}　{} × {} 格", zone.size_xz.x, zone.size_xz.y));
    let remaining = stats.growing_cells + stats.mature_cells + stats.withered_cells;
    ui.label(format!("整地 {}/{} 格　植株 {remaining}/{}", stats.tilled_cells, stats.total_cells, stats.plantable_total));
    if stats.reserved_cells > 0 { ui.label(format!("已派工 {} 格", stats.reserved_cells)); }
    if stats.previous_cells > 0 {
        let text = if zone.crop.is_none() {
            format!("休耕前留有 {} 株，农夫仍会收获或清理", stats.previous_cells)
        } else {
            format!("上一茬还有 {} 株，清理或收获后可补种新作物", stats.previous_cells)
        };
        ui.colored_label(COLOR_WARN, text);
    }
    if let Some(h) = stats.next_mature_hours { ui.label(format!("预计最早成熟 {}", duration(h))); }
    if stats.renewing_cells > 0 {
        ui.label(format!("留株再生 {} 株，其中 {} 株当季休眠", stats.renewing_cells, stats.dormant_cells));
    }
    if let Some(h) = stats.first_rot_hours { ui.colored_label(COLOR_WARN, format!("预计最早枯萎 {}", duration(h))); }
    if world.town(zone.owner).inventory_full() && stats.mature_cells > 0 {
        ui.colored_label(COLOR_ERR, "满仓时不能装新篮，仍可续装半篮和清理枯株。");
    }
    if stats.obstructed_cells > 0 {
        ui.colored_label(COLOR_WARN, format!("有 {} 格植被待清理，暂时无法整地或播种。", stats.obstructed_cells));
    }
    if stats.unusable_cells > 0 {
        ui.colored_label(COLOR_ERR, format!("有 {} 格积水、缺土或被占用，恢复后可继续耕作。", stats.unusable_cells));
    }
    if stats.unreachable_cells > 0 {
        ui.colored_label(COLOR_ERR, format!("工人到不了其中 {} 格，请检查田边的通路。", stats.unreachable_cells));
    }
    ui.label(format!(
        "生长中 {}　可收获 {}　枯萎 {}",
        stats.growing_cells, stats.mature_cells, stats.withered_cells
    ));
    ui.separator();
    if let Some(crop) = zone.crop.and_then(|id| crop_def(world, id)) {
        draw_farmer_requirement(ui, crop, staff, !stats.blocked_planting);
        let (season_line, preferred) = season_tooltip_line(world, crop);
        ui.colored_label(if preferred { COLOR_OK } else { COLOR_WARN }, season_line);
        if let Some(seed_line) = seed_source_line(world, zone.owner, crop) {
            ui.label(seed_line);
        }
    } else {
        ui.label(if zone.has_set_crop { "休耕中，农夫会清理并整地，暂不播种" }
            else { "还未选择作物，农夫可以先清理并整地" });
        if staff.count == 0 {
            ui.colored_label(COLOR_WARN, "职业状态：当前无在职农夫，暂无法整地或播种");
        } else {
            ui.label(format!("职业状态：在职农夫 {} 人（最高 Lv.{}）", staff.count, staff.max_level));
        }
    }
    if own {
        if let Some(seeds) = unused_seed_hint(ui, world, zone.owner) {
            ui.colored_label(Color32::from_rgb(184, 218, 255), seeds);
        }
        ui.weak("点击图标选择或更换作物");
    } else {
        ui.weak("属于其他城镇的农田，无法更改作物");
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
    let dims = format!("{} × {} 格", zone.size_xz.x, zone.size_xz.y);
    let normal = Color32::from_rgb(232, 226, 210);
    let all_unreachable = stats.waiting_cells > 0 && stats.unreachable_cells >= stats.waiting_cells;

    let harvest = stats.mature_cells + stats.withered_cells > 0;
    let state = if stats.mature_cells > 0 { format!("可收获 {} 株", stats.mature_cells) }
        else if stats.withered_cells > 0 { format!("枯株 {} 株", stats.withered_cells) }
        else { dims.clone() };
    if town.town_alert { return (format!("{state} · 城镇警戒中，农活已暂停"), COLOR_ERR); }
    if !town.work_enabled.job { return (format!("{state} · 城镇已暂停本职工作"), COLOR_ERR); }
    if town.inventory_full() && stats.mature_cells > 0 {
        return (format!("{state} · 满仓，暂停装新篮"), COLOR_ERR);
    }
    if all_unreachable { return (format!("{state} · {} 格待派工，均无路可达", stats.waiting_cells), COLOR_ERR); }
    if stats.waiting_cells > 0 && stats.waiting_cells == stats.retry_cells {
        return (format!("{state} · 寻路失败，稍后重试"), COLOR_WARN);
    }
    if harvest && stats.harvesters == 0 {
        return (format!("{state} · 无人可采收或清理"), COLOR_ERR);
    }
    if stats.mature_cells > 0 {
        let urgent_rot = stats.first_rot_hours.is_some_and(|h| h <= world.resources.farming.urgent_rot_hours);
        if urgent_rot {
            return (format!("{dims} · 可收获 {} · 临近枯萎", stats.mature_cells), COLOR_WARN);
        }
        if stats.withered_cells > 0 {
            return (format!("{dims} · 可收获 {} · 枯萎 {}", stats.mature_cells, stats.withered_cells), COLOR_WARN);
        }
        if zone.crop.is_none() {
            return (format!("{dims} · 可收获 {} · 休耕中", stats.mature_cells), COLOR_OK);
        }
        return (format!("{dims} · 可收获 {} · 生长中 {}", stats.mature_cells, stats.growing_cells), COLOR_OK);
    }

    if stats.withered_cells > 0 {
        return (format!("{dims} · 待清理枯株 {} 株", stats.withered_cells), COLOR_WARN);
    }
    if zone.crop.is_none() && !zone.has_set_crop {
        return (format!("{dims} · 尚未选种"), COLOR_WARN);
    }
    if stats.blocked_planting {
        return (format!("{dims} · 作物未解锁，请先使用种子"), COLOR_ERR);
    }
    if stats.waiting_cells > 0 && stats.tillers == 0 {
        let why = if staff.count == 0 { "暂无在职农夫" } else { "在职农夫均无法接单" };
        return (format!("{dims} · {why}"), COLOR_WARN);
    }
    if zone.crop.is_none() && stats.tilled_cells == stats.total_cells {
        let next = if stats.previous_cells > 0 { format!("上茬余 {} 株", stats.previous_cells) } else { "暂不播种".to_owned() };
        return (format!("{dims} · 休耕中 · {next}"), normal);
    }
    (format!("{dims} · 整地 {}/{} · 生长中 {}", stats.tilled_cells, stats.total_cells, stats.growing_cells), normal)
}
