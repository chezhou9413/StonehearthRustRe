use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{IVec3, Vec3};
use sh_assets::defs::ResourceId;

use crate::ecology::{CritterKind, LivestockAnimal, LivestockKind, PastureZone};
use crate::entity::{AnimState, CitizenTask};
use crate::jobs::JobId;
use crate::pathfinder::{find_path, find_path_to_any};
use crate::scheduler::interrupt_citizen_task;
use crate::work_supplies::Source;
use crate::GameWorld;

//速度属性按居民基础速度换算为每秒移动的格数。
pub(crate) const SPEED_UNIT: f32 = 2.95 / 77.0;

mod bedding;
mod care;
mod dispatch;
mod feed;
mod feed_areas;
pub(crate) use feed::{reroute_feed, tend};
mod herd;
mod social;
mod status;
pub use status::FeedAccess;
mod grazing;
mod leading;
mod relocation;
mod trailing;
mod update;
pub(crate) use update::HerdRows;
pub use herd::FeedPile;
pub(crate) use herd::HerdAction;
pub(crate) use dispatch::{HerdWork, Search, dispatch};

//领取饲料、寻找动物、引回牧场和执行屠宰指令各自保留实际目标。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
enum Action {
    Fetch { source: Source, feed: ResourceId },
    Search,
    Approach(u32),
    Whistle(u32),
    Lead(u32),
    Look(u32),
    Settle(u32),
    Shear(u32),
    Butcher(u32),
}

//任务始终绑定派工时的牧场。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AnimalWork {
    pub(crate) pasture: u32,
    action: Action,
}

impl AnimalWork {
    //路被堵时只有取料任务需要重选饲料货源。
    pub(crate) fn fetching_feed(self) -> bool {
        matches!(self.action, Action::Fetch { .. })
    }

    //取料和实际送达分开显示，避免把已预约的饲料重复算作可用库存。
    pub fn fetching_feed_for(self, pasture_id: u32) -> bool {
        self.pasture == pasture_id && self.fetching_feed()
    }

    //取饲料期间保护对应箱柜里的物品。
    pub(crate) fn box_pickup(self) -> Option<(u32, ResourceId, crate::storage::ItemQuality)> {
        let Action::Fetch { source, feed } = self.action else { return None };
        source.box_pickup(feed)
    }

    //交给牧羊人的动物保留编号，领入牧场后继续使用同一编号。
    pub fn animal(self) -> Option<u32> {
        match self.action {
            Action::Approach(id) | Action::Whistle(id) | Action::Lead(id)
            | Action::Look(id) | Action::Settle(id) | Action::Shear(id) | Action::Butcher(id) => Some(id),
            _ => None,
        }
    }

    //居民详情展示实际工作阶段。
    pub(crate) fn label(self) -> &'static str {
        match self.action {
            Action::Fetch { .. } => lang::tr("sim.animal_work.go_collect_feed"),
            Action::Search => lang::tr("sim.animal_work.looking_animals_outside_city"),
            Action::Approach(_) => lang::tr("sim.animal_work.approaching_animal_recovered"),
            Action::Whistle(_) => lang::tr("sim.animal_work.blow_whistle_call_animals"),
            Action::Lead(_) => lang::tr("sim.animal_work.lead_animals_back_ranch"),
            Action::Look(_) => lang::tr("sim.animal_work.waiting_animals_walk_ranch"),
            Action::Settle(_) => lang::tr("sim.animal_work.set_up_ranch_animals"),
            Action::Shear(_) => lang::tr("sim.animal_work.cut_sheep"),
            Action::Butcher(_) => lang::tr("sim.animal_work.treatment_designated_livestock"),
        }
    }
}

//派工、预留栏位和吹哨认领时都按相同的畜种、成年状态和城镇归属筛选。
fn can_join_pasture(w: &crate::WildCritter, owner: u8, kind: LivestockKind) -> bool {
    let species = match w.kind {
        CritterKind::Rabbit => LivestockKind::Rabbit,
        CritterKind::Grazing(species) => species,
        _ => return false,
    };
    species == kind && w.growth_left <= 0.0 && !w.is_falling_poyo()
        && w.summon.is_none() && w.pet_of.is_none() && w.lure.is_none()
        && w.pasture_visit.is_none_or(|visit| visit.owner == owner)
}

//带队优先前往可达的空寝具，缺床时照常返回栏内。
fn route_to_pasture(
    world: &mut GameWorld,
    zone: &PastureZone,
    start: IVec3,
    companion: Option<IVec3>,
    budget: &mut usize,
) -> Option<Vec<IVec3>> {
    let primary = zone.reachable_destination_for(&world.terrain, &world.topology, start, companion)?;
    if *budget == 0 {
        return None;
    }
    *budget -= 1;
    let primary = world.shepherd_bed_destination(zone, start, primary).unwrap_or(primary);
    if let Some(path) = find_path(&world.terrain, start, primary) {
        return Some(path);
    }
    if *budget > 0 {
        let alts = zone.reachable_cells_for(&world.terrain, &world.topology, start, companion, Some(primary));
        if !alts.is_empty() {
            *budget -= 1;
            if let Some(path) = find_path_to_any(&world.terrain, start, &alts) {
                return Some(path);
            }
        }
    }
    if zone.contains(start) && world.terrain.is_walkable(start.x, start.y, start.z) {
        return Some(Vec::new());
    }
    None
}

//被打断时释放动物与未领取的饲料，已入册牲畜保留牧场归属，仍在栏外则记为走失。
pub(crate) fn release(world: &mut GameWorld, work: AnimalWork, who: u32) {
    if work.escorting() {
        let pasture = world.pasture_zones.iter().find(|p| p.id == work.pasture);
        for a in &mut world.livestock {
            if a.activity == HerdAction::Following(who) && a.pasture_id == work.pasture {
                a.leave_group(pasture);
            }
        }
    }
    release_target(world, work, who);
}

//只放下当前照看的目标，同行的其他动物仍由原牧羊人带领。
fn release_target(world: &mut GameWorld, work: AnimalWork, who: u32) {
    if let Some(id) = work.animal() {
        if let Some(w) = world.wild_critters.iter_mut().find(|w| w.id == id && w.handler == Some(who)) {
            w.handler = None;
            w.path.clear();
            w.moving = false;
        }
        let held_elsewhere = world.citizens.iter().any(|c| c.id != who
            && matches!(c.task, CitizenTask::AnimalWork(other)
                if other.pasture == work.pasture && other.animal() == Some(id)));
        if !held_elsewhere
            && let Some(a) = world.livestock.iter_mut().find(|a| a.id == id && a.pasture_id == work.pasture)
            && (a.activity == HerdAction::Waiting || a.activity == HerdAction::Following(who))
        {
            if work.escorting() {
                a.leave_group(world.pasture_zones.iter().find(|p| p.id == work.pasture));
            } else {
                a.stop_for(HerdAction::Roam);
                a.idle_timer = 1.0;
            }
        }
    }
    if let Action::Fetch { source: Source::Ground(id), .. } = work.action
        && let Some(d) = world.dropped_items.by_id_mut(id).filter(|d| d.reserved_by == Some(who)) {
        d.reserved_by = None;
    }
}

//剪毛和玩家标记的收获必须在同一只动物身旁完整播放动作。
fn harvest(world: &mut GameWorld, i: usize, pasture: u32, animal: u32, shear: bool) {
    let c = &mut world.citizens[i];
    let (who, owner) = (c.id, c.owner);
    let Some(index) = world.livestock.iter().position(|a| a.pasture_id == pasture && a.id == animal
        && a.activity == HerdAction::Waiting && if shear { a.wool_ready(&world.resources) } else { a.slaughter_marked && !a.malnourished(&world.resources) })
        else { interrupt_citizen_task(world, i, false); return };
    let a = &mut world.livestock[index];
    let dir = Vec3::from_array(a.pos) - c.pos;
    if dir.length_squared() > 4.0 { interrupt_citizen_task(world, i, false); return; }
    c.yaw = dir.x.atan2(dir.z);
    if c.anim_state != AnimState::Fiddle { c.set_anim(AnimState::Fiddle, true); }
    if c.anim_time < c.fiddle_seconds(&world.resources) { return; }
    if shear {
        let cell = c.cell_pos();
        let data = world.resources.vanilla.clone().expect_text("sim.animal_work.hair_cutting_requires_rangeland_species");
        let wool = &data.animal_products.wool;
        let hours = world.animal_renewal_hours(wool);
        world.livestock[index].start_wool(hours, &world.resources);
        //本次采集晋级时，立即按新等级判定关怀和额外收获。
        world.award_job_action(i, "harvest_animal_resources");
        world.care_for_livestock(i, index);
        let rate = LivestockKind::Sheep.habitat(world).production;
        for _ in 0..world.animal_rolls(rate) {
            world.collect_animal_product(owner, cell, &wool.product);
            world.extra_renewable_product(i, (wool.product.item, crate::storage::ItemQuality::Normal));
        }
    } else if world.slaughter_pasture_animal(owner, pasture, animal) {
        world.award_job_action(i, "harvest_animal");
        let improved = world.job_benefits(&world.citizens[i]).improved_care;
        world.citizens[i].buffs.apply_stench(improved, &world.resources, who);
    }
    interrupt_citizen_task(world, i, false);
}

//抵达目标后重新核实城镇和牧场，再执行对应的照料动作。
pub(crate) fn advance(world: &mut GameWorld, i: usize, work: AnimalWork, budget: &mut usize) {
    let c = &world.citizens[i];
    if c.job != JobId::Shepherd || c.is_incapacitated() {
        interrupt_citizen_task(world, i, false);
        return;
    }
    let owner = c.owner;
    let Some(p) = world.pasture_zones.iter().find(|p| p.id == work.pasture && p.owner == owner)
        else { interrupt_citizen_task(world, i, false); return };
    match work.action {
        Action::Fetch { source, feed } => feed::collect_feed(world, i, source, feed, &p.clone(), budget),
        Action::Butcher(id) => harvest(world, i, p.id, id, false),
        Action::Shear(id) => harvest(world, i, p.id, id, true),
        Action::Search => {
            let c = &mut world.citizens[i];
            if c.anim_state != AnimState::LookAround { c.set_anim(AnimState::LookAround, true); }
            if c.anim_time >= world.resources.animal_work.action_seconds() { interrupt_citizen_task(world, i, false); }
        }
        _ => leading::advance(world, i, &p.clone(), work, budget),
    }
}
