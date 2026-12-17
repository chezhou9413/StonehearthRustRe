use egui::Ui;
use glam::Vec3;
use sh_sim::work_supplies::PickupTarget;
use sh_sim::{Citizen, CitizenTask, GameWorld, ResourceId};

use crate::ui::SelectedTarget;

//处理有明确牧场或猎场归属的活动。
pub(super) fn visible(c: &Citizen) -> bool {
    matches!(c.task, CitizenTask::AnimalWork(_) | CitizenTask::TendPasture { .. } | CitizenTask::TrapPatrol { .. })
}

//领取前用预约的货源，领取后用手中实际持有的饲料。
pub(super) fn feed(c: &Citizen) -> Option<ResourceId> {
    match c.task {
        CitizenTask::AnimalWork(work) => work.feed_pickup().map(|(feed, _)| feed),
        CitizenTask::TendPasture { .. } => c.carrying,
        _ => None,
    }
}

//正常点击返回所属区域，按住 Shift 时定位实际货源、动物或巡查点。
pub(super) fn destination(world: &GameWorld, c: &Citizen, shift: bool)
    -> Option<(Vec3, Option<SelectedTarget>, &'static str)>
{
    let center = |p: glam::IVec3| p.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
    let id = match c.task {
        CitizenTask::TrapPatrol { zone_id, cell, .. } => {
            let z = world.trapping_zones.iter().find(|z| z.owner == c.owner && z.id == zone_id)?;
            return if shift {
                Some((center(cell), None, "点击定位巡查点"))
            } else { Some((z.center_world(), Some(SelectedTarget::TrappingZone(zone_id)), "点击查看狩猎区")) };
        }
        CitizenTask::AnimalWork(work) if shift => {
            if let Some((feed, from)) = work.feed_pickup() {
                return match from {
                    PickupTarget::Ground(id) => world.dropped_items.iter()
                        .find(|d| d.id == id && d.kind == feed && d.reserved_by == Some(c.id))
                        .map(|d| (d.pos, Some(SelectedTarget::DroppedItem(id)), "点击查看预约的饲料")),
                    PickupTarget::Container(id) => world.furniture.iter()
                        .find(|f| f.id == id && f.owner == c.owner && f.built && !f.should_restock && f.storage.is_some())
                        .map(|f| (f.pos, Some(SelectedTarget::Furniture(id)), "点击查看取料箱柜")),
                    PickupTarget::Camp => None,
                };
            }
            if let Some(id) = work.animal() {
                if let Some(a) = world.livestock.iter().find(|a| a.id == id && a.pasture_id == work.pasture_id()) {
                    return Some((Vec3::from_array(a.pos), Some(SelectedTarget::Livestock(id)), "点击查看牲畜"));
                }
                return world.wild_critters.iter().find(|a| a.id == id)
                    .map(|a| (Vec3::from_array(a.pos), Some(SelectedTarget::WildCritter(id)), "点击查看正在引回的动物"));
            }
            return c.path.back().map(|&p| (center(p), None, "点击定位搜寻点"));
        }
        CitizenTask::AnimalWork(work) => work.pasture_id(),
        CitizenTask::TendPasture { .. } if shift =>
            return Some((center(c.path.back().copied().unwrap_or_else(|| c.cell_pos())), None, "点击定位投喂点")),
        CitizenTask::TendPasture { pasture_id, .. } => pasture_id,
        _ => return None,
    };
    let zone = world.pasture_zones.iter().find(|z| z.id == id && z.owner == c.owner)?;
    Some((center(zone.center), Some(SelectedTarget::PastureZone(id)), "点击查看牧场"))
}

//活动栏显示实际送货内容和动作进度。
pub(super) fn describe(ui: &mut Ui, world: &GameWorld, c: &Citizen, text: &str, progress: Option<f32>, shift: bool) {
    ui.strong(text);
    if let Some(p) = progress { ui.label(format!("当前动作 {:.0}%", p * 100.0)); }
    if let Some(kind) = feed(c) { ui.label(format!("{} · 一袋", world.resources.get(kind).display_name)); }
    let area = match c.task {
        CitizenTask::AnimalWork(work) => format!("牧场 #{}", work.pasture_id()),
        CitizenTask::TendPasture { pasture_id, .. } => format!("牧场 #{pasture_id}"),
        CitizenTask::TrapPatrol { zone_id, .. } => format!("狩猎区 #{zone_id}"),
        _ => return,
    };
    ui.label(area);
    if !shift && let Some((_, _, tip)) = destination(world, c, true) { ui.weak(format!("按住 Shift {tip}")); }
}
