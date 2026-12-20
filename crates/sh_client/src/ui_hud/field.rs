use sh_assets::i18n as lang;
use egui::Ui;
use sh_sim::{Citizen, CitizenTask, DeliveryLocation, FarmPlotCell, FarmPlotState, FarmWorkKind, GameWorld, ResourceId};

use crate::ui::SelectedTarget;

//直接送仓后仍可从活动栏追踪这篮农产品。
pub(super) fn visible(c: &Citizen) -> bool {
    matches!(c.task, CitizenTask::FarmWork { .. } | CitizenTask::DropHarvest { .. })
        || c.carrying_food.harvest_stacks > 0 && matches!(c.task, CitizenTask::HaulDeliver { .. }
            | CitizenTask::PuttingDown { .. } | CitizenTask::HaulLoose { .. })
}

//拆田时下标可能变化，只显示当前居民真正预约的地块。
fn plot<'a>(world: &'a GameWorld, c: &Citizen) -> Option<&'a FarmPlotCell> {
    let CitizenTask::FarmWork { plot_idx, .. } = c.task else { return None; };
    world.farm_plots.get(plot_idx).filter(|p| p.reserved_by == Some(c.id) && p.owner == c.owner)
}

//采收和清枯株看实际植株，播种才看当前的选种。
fn crop<'a>(world: &'a GameWorld, c: &Citizen, p: &FarmPlotCell) -> Option<&'a sh_sim::CropDef> {
    let id = match p.state {
        FarmPlotState::Mature { crop, .. } | FarmPlotState::Withered { crop } => crop,
        _ if matches!(c.task, CitizenTask::FarmWork { kind: FarmWorkKind::Plant, .. }) =>
            world.farm_zones.iter().find(|z| z.id == p.zone_id)?.crop?,
        _ => return None,
    };
    Some(world.crops.get(id))
}

//仅在抵达预约地块并执行农田作业时返回当前动作进度。
pub(super) fn progress(world: &GameWorld, c: &Citizen) -> Option<f32> {
    let CitizenTask::FarmWork { kind, elapsed, .. } = c.task else { return None; };
    if !c.path.is_empty() { return None; }
    plot(world, c)?;
    let total = world.resources.farming.duration(kind == FarmWorkKind::Harvest);
    Some((elapsed / total).clamp(0.0, 1.0))
}

//枯株不产出物品，收获后使用手中的实物图标。
pub(super) fn product(world: &GameWorld, c: &Citizen) -> Option<ResourceId> {
    c.carrying.or_else(|| {
        let p = plot(world, c)?;
        if matches!(p.state, FarmPlotState::Withered { .. }) { return None; }
        Some(crop(world, c, p)?.drop_resource)
    })
}

//活动栏区分收获与清理枯株。
pub(super) fn label(world: &GameWorld, c: &Citizen) -> String {
    if plot(world, c).is_some_and(|p| matches!(p.state, FarmPlotState::Withered { .. })) {
        return if c.path.is_empty() { lang::tr("ui.hud.clearing_dead_strain") } else { lang::tr("ui.hud.go_clean_dead_plant") }.to_owned();
    }
    c.status_text(&world.resources)
}

//悬停查看动作进度、上一茬作物和实际入篮的数量。
pub(super) fn describe(ui: &mut Ui, world: &GameWorld, c: &Citizen, text: &str, progress: Option<f32>) {
    ui.strong(text);
    if let Some(p) = progress && let CitizenTask::FarmWork { kind, elapsed, .. } = c.task {
        let total = world.resources.farming.duration(kind == FarmWorkKind::Harvest);
        ui.label(lang::trf("ui.hud.current_action_s", &[format_args!("{:.0}", p * 100.0),
                            format_args!("{:.1}", elapsed.min(total)),
                            format_args!("{:.1}", total)]));
    }
    if let Some(p) = plot(world, c)
        && let Some(zone) = world.farm_zones.iter().find(|z| z.id == p.zone_id) {
        if let Some(def) = crop(world, c, p) {
            ui.label(format!("{} · {}", lang::resolve_text(&zone.name), def.display_name));
            if let Some(next) = zone.crop.filter(|&id| id != def.id) {
                ui.weak(lang::trf("ui.hud.next_planting", &[format_args!("{}", world.crops.get(next).display_name)]));
            }
        } else { ui.label(lang::resolve_text(&zone.name)); }
    }
    if let Some(id) = c.carrying {
        let item = world.resources.get(id);
        ui.label(lang::trf("ui.hud.collected_items", &[format_args!("{}", item.display_name), format_args!("{}", c.carrying_food.harvest_stacks)]));
        if item.meta.food.is_some() { ui.label(lang::trf("ui.hud.available_meal", &[format_args!("{}", c.carrying_food.portions)])); }
    }
}

//定位时复核最新的田格或仓位，避免跳到已经撤销的目标。
pub(super) fn destination(world: &GameWorld, c: &Citizen) -> Option<(glam::Vec3, Option<SelectedTarget>, &'static str)> {
    if let Some(p) = plot(world, c) {
        return Some((p.world_center(), Some(SelectedTarget::FarmZone(p.zone_id)), lang::tr("ui.hud.click_locate_select_fields")));
    }
    let (pos, location) = world.delivery_location(c)?;
    Some(match location {
        DeliveryLocation::Cabinet(id) => (pos, Some(SelectedTarget::Furniture(id)), lang::tr("ui.hud.click_view_container")),
        DeliveryLocation::Stockpile(id) => (pos, Some(SelectedTarget::StockpileZone(id)), lang::tr("ui.hud.click_see_receiving_yard")),
        DeliveryLocation::Ground => (pos, None, lang::tr("ui.hud.click_locate_drop_point")),
    })
}
