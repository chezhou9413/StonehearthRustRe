use sh_assets::i18n as lang;
use egui::Ui;
use glam::Vec3;
use sh_sim::work_supplies::PickupTarget;
use sh_sim::{Citizen, CitizenTask, GameWorld, ResourceId};

use crate::ui::SelectedTarget;

//选中猎物时优先说明谁在追猎，尚未开弓时给出本城可执行的操作。
pub(super) fn hunt_hint(world: &GameWorld, owner: u8, id: u32) -> String {
    let town = world.town(owner);
    if town.town_alert { return lang::tr("ui.hud.hunt_alert").into(); }
    if !town.work_enabled.job { return lang::tr("ui.hud.hunt_town_paused").into(); }
    let mut available = false;
    let mut has_hunter = false;
    for c in world.citizens.iter().filter(|c| c.owner == owner && world.is_hunter(c)) {
        if matches!(c.task, CitizenTask::Fight {
            target: Some(sh_sim::combat::CombatTarget::Wildlife { id: prey, .. }), ..
        } if prey == id) {
            return lang::trf("ui.hud.hunt_pursuit", &[format_args!("{}", c.name)]);
        }
        has_hunter = true;
        available = available || world.can_direct_hunter(c);
    }
    if available && town.orders.marked_prey.contains(&id) { lang::tr("ui.hud.hunt_marked") }
    else if available { lang::tr("ui.hud.hunt_right_click") }
    else if has_hunter { lang::tr("ui.hud.hunt_unavailable") }
    else { lang::tr("ui.hud.hunt_need_archer") }.into()
}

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
                Some((center(cell), None, lang::tr("ui.hud.click_location_patrol_point")))
            } else { Some((z.center_world(), Some(SelectedTarget::TrappingZone(zone_id)), lang::tr("ui.hud.click_view_hunting_area"))) };
        }
        CitizenTask::AnimalWork(work) if shift => {
            if let Some((feed, from)) = work.feed_pickup() {
                return match from {
                    PickupTarget::Ground(id) => world.dropped_items.by_id(id).filter(|d| d.kind == feed && d.reserved_by == Some(c.id))
                        .map(|d| (d.pos, Some(SelectedTarget::DroppedItem(id)), lang::tr("ui.hud.click_see_feed_appointment"))),
                    PickupTarget::Container(id) => world.furniture.iter()
                        .find(|f| f.id == id && f.owner == c.owner && f.built && !f.should_restock && f.storage.is_some())
                        .map(|f| (f.pos, Some(SelectedTarget::Furniture(id)), lang::tr("ui.hud.click_see_pick_up_cabinet"))),
                };
            }
            if let Some(id) = work.animal() {
                if let Some(a) = world.livestock.iter().find(|a| a.id == id && a.pasture_id == work.pasture_id()) {
                    return Some((Vec3::from_array(a.pos), Some(SelectedTarget::Livestock(id)), lang::tr("ui.hud.click_see_livestock")));
                }
                return world.wild_critters.iter().find(|a| a.id == id)
                    .map(|a| (Vec3::from_array(a.pos), Some(SelectedTarget::WildCritter(id)), lang::tr("ui.hud.click_see_animal_being_drawn")));
            }
            return c.path.back().map(|&p| (center(p), None, lang::tr("ui.hud.click_locate_search_point")));
        }
        CitizenTask::AnimalWork(work) => work.pasture_id(),
        CitizenTask::TendPasture { .. } if shift =>
            return Some((center(c.path.back().copied().unwrap_or_else(|| c.cell_pos())), None, lang::tr("ui.hud.click_drop_feed_point"))),
        CitizenTask::TendPasture { pasture_id, .. } => pasture_id,
        _ => return None,
    };
    let zone = world.pasture_zones.iter().find(|z| z.id == id && z.owner == c.owner)?;
    Some((center(zone.center), Some(SelectedTarget::PastureZone(id)), lang::tr("ui.hud.click_see_pastures")))
}

//活动栏显示实际送货内容和动作进度。
pub(super) fn describe(ui: &mut Ui, world: &GameWorld, c: &Citizen, text: &str, progress: Option<f32>, shift: bool) {
    ui.strong(text);
    if let Some(p) = progress { ui.label(lang::trf("ui.hud.current_action", &[format_args!("{:.0}", p * 100.0)])); }
    if let Some(kind) = feed(c) { ui.label(lang::trf("ui.hud.one_bag", &[format_args!("{}", world.resources.get(kind).display_name)])); }
    let area = match c.task {
        CitizenTask::AnimalWork(work) => lang::trf("ui.hud.pasture", &[format_args!("{}", work.pasture_id())]),
        CitizenTask::TendPasture { pasture_id, .. } => lang::trf("ui.hud.pasture", &[format_args!("{pasture_id}")]),
        CitizenTask::TrapPatrol { zone_id, .. } => lang::trf("ui.hud.trapping_grounds", &[format_args!("{zone_id}")]),
        _ => return,
    };
    ui.label(area);
    if !shift && let Some((_, _, tip)) = destination(world, c, true) { ui.weak(lang::trf("ui.hud.hold_down_shift", &[format_args!("{tip}")])); }
}
