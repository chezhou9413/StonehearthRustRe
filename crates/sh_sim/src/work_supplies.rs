mod areas;
mod assign_craft;
mod benches;
mod construction;
mod delivery;
mod dispatch;
mod handling;
mod handoff;
mod ingredients;
mod orders;
mod pickup;
pub(crate) mod placement;
mod priority;
pub(crate) use priority::PlanInputs;
mod reservations;
pub(crate) use reservations::{IngredientClaim, reconcile_ground_pickups, reconcile_pickups};
mod search;
mod source;
mod stock;
mod unattended;

pub(crate) use dispatch::bench_goals;
pub(crate) use construction::{needs_build_delivery, prepare_build};
pub use areas::WorkshopStock;
pub use benches::{BenchOverview, BenchPlan};
pub use pickup::{CraftReadiness, PickupIssue, PickupTarget};
pub use construction::{SiteMaterials, material_stock};
pub use delivery::CraftDelivery;
pub use handling::CraftHandling;
pub(crate) use assign_craft::{CraftDispatch, assign_craft, prioritize_apprentices};
pub(crate) use ingredients::delivered;
pub(crate) use handling::{TRANSFER_TIME, carry_animation, complete_work, drop_craft_pack, drop_haul_pack, face};
pub(crate) use orders::{cancel_order, prepare_craft, release_craft_lock, release_workbench, reroute_bench, return_supplies};
pub(crate) use source::{Offer, Source, route_to_source, route_with_quality, take_unit, take_unit_of_quality, visit_sources};

use crate::building::BuildWorkKind;
use crate::entity::CitizenTask;
use crate::jobs::JobId;
use crate::build_scheduler::stations;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::{adjacent_preferred_cells, interrupt_citizen_task};
use crate::world::GameWorld;
use glam::{IVec3, Vec3};
use sh_assets::defs::ResourceId;
use sh_assets::vanilla::MaterialMask;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
enum Destination {
    Workshop {
        job: JobId,
        order: u32,
        row: usize,
        bench: Vec3,
        carrying_inputs: bool,
    },
    Building {
        kind: BuildWorkKind,
        stand: IVec3,
        target: Vec3,
        remaining: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorkTrip {
    pub(crate) build_voxels: u16,
    quality: Option<crate::storage::ItemQuality>,
    physical: Option<(Source, ResourceId)>,
    destination: Destination,
}

impl WorkTrip {
    //外援只向受雇城镇的工地送料。
    pub(crate) fn is_building(self) -> bool { matches!(self.destination, Destination::Building { .. }) }

    //多处取料时，第二段起的负重由此前已经收进备料包的物品决定。
    pub(crate) fn carrying_inputs(self) -> bool {
        matches!(self.destination, Destination::Workshop { carrying_inputs: true, .. })
    }

    //取料路断时让原任务重新选货，不释放工单或工地。回程已领到的材料只需重新找施工站位。
    pub(crate) fn reroute(self, world: &mut GameWorld, i: usize) {
        let c = &mut world.citizens[i];
        c.path.clear();
        if self.is_building() && (c.carrying.is_some() || c.carrying_reserve.is_some()) { return; }
        let who = c.id;
        c.task = match self.destination {
            Destination::Workshop { job, order, bench, carrying_inputs, .. } => CitizenTask::CraftWork {
                job, order_id: order, workbench_pos: bench, carrying_inputs, elapsed: 0.0, duration: 0.0,
            },
            Destination::Building { stand, kind, target, remaining } => CitizenTask::BuildWork {
                stand, kind, target_pos: target, remaining, swing_timer: 0.0,
            },
        };
        c.set_anim(crate::AnimState::Idle, false);
        if let Destination::Workshop { job, order, .. } = self.destination {
            reservations::release_pending(world, job, order);
        } else {
            release_source(world, self.physical, who);
        }
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }

    //送料期间继续保留工位，架子也要等人回来再拆。
    pub(crate) fn build_stand(self) -> Option<(BuildWorkKind, IVec3)> {
        match self.destination {
            Destination::Building { kind, stand, .. } => Some((kind, stand)),
            Destination::Workshop { .. } => None,
        }
    }

    //回程已经把材料拿在手中，不再占用箱柜里的余量。
    pub(crate) fn box_pickup(self) -> Option<(u32, ResourceId, crate::storage::ItemQuality)> {
        match self.physical {
            Some((Source::Container(id, grade), kind)) => Some((id, kind, grade)),
            _ => None,
        }
    }

    //工地统计在途配件时只认送往该蓝图的预约。
    pub(crate) fn fixture_job(self) -> Option<(u32, usize)> {
        match self.destination {
            Destination::Building { kind: BuildWorkKind::PlaceSiteFixture { site_id, idx }, .. } => Some((site_id, idx)),
            _ => None,
        }
    }

    //派工、造价和收货共用这一趟实际送达的格数。
    pub(crate) fn material_amount(self, per_unit: u32) -> u32 {
        if self.build_voxels > 0 { u32::from(self.build_voxels) } else { per_unit }
    }

    //取消工地任务时查找正在领取或送往该工地的建材。
    pub(crate) fn material_job(self) -> Option<(u32, usize)> {
        match self.destination {
            Destination::Building { kind: BuildWorkKind::BuildVoxel { site_id, idx }, .. } => Some((site_id, idx)),
            _ => None,
        }
    }

    //区分实体预约和到营地领取的账本成品。
    pub(crate) fn has_physical_reservation(self) -> bool { self.physical.is_some() }
}

//工地建材按材质替代，配件按需要的品质领取。
enum Supply {
    Fixture(ResourceId, [u32; 4]),
    Building(Option<ResourceId>, MaterialMask),
}

//营地发放账面物品的站位同时用于派工、导航和实际领取时的接触检查。
pub(crate) fn camp_pickup(world: &GameWorld, owner: u8) -> Option<(IVec3, Vec<IVec3>)> {
    let player = world.players.iter().find(|p| p.player_id == owner)?;
    let cell = Vec3::from_array(player.camp_center).floor().as_ivec3();
    Some((cell, adjacent_preferred_cells(&world.terrain, cell)))
}

//从工人当前位置领取材料，回程按当前地形寻路到预定工位。
fn begin(
    world: &mut GameWorld,
    i: usize,
    destination: Destination,
    supply: Supply,
    budget: &mut usize,
) {
    if *budget == 0 {
        return;
    }
    *budget -= 1;
    let resources = world.resources.clone();
    let grades = match supply { Supply::Fixture(_, counts) => Some(counts), _ => None };
    let owner = world.citizens[i].work_player();
    let start = world.citizens[i].cell_pos();
    //普通配件可以从营地领取，营地不可达时仍允许前往仓库或地面取实物。
    let account = match supply {
        Supply::Fixture(id, counts) if counts[0] > 0 => world.free_fixture_account(owner, id).is_some(),
        _ => false,
    };
    let camp_path = if account && let Some((_, goals)) = camp_pickup(world, owner)
        && world.topology.any_connected(start, &goals) {
        let path = find_path_to_any(&world.terrain, start, &goals);
        //营地通路刚被堵住时，改去找实物也要占用一次寻路预算。
        if path.is_none() {
            if *budget == 0 { return; }
            *budget -= 1;
        }
        path
    } else { None };
    let route = if let Some(path) = camp_path {
        Some((None, 0, None, path))
    } else {
        let fragment = matches!(supply, Supply::Building(..));
        source::route_with_quality(world, i, owner, grades, fragment, |rid| match supply {
            Supply::Fixture(id, _) => rid == id,
            Supply::Building(id, mask) => id == Some(rid) || resources.get(rid).meta.material_mask.contains_all(mask),
        })
        .map(|(s, k, voxels, grade, path)| (Some((s, k)), voxels, grades.map(|_| grade), path))
    };
    let Some((physical, build_voxels, quality, path)) = route else {
        interrupt_citizen_task(world, i, true);
        world.citizens[i].idle_timer = 1.0;
        return;
    };
    let c = &mut world.citizens[i];
    c.task = CitizenTask::WorkSupply(WorkTrip {
        build_voxels,
        quality,
        physical,
        destination,
    });
    c.path = path.into();
    c.held_tool = None;
}

//工匠换货源或点火任务取消时只释放对应地面物品的预约。
pub(crate) fn release_source(world: &mut GameWorld, physical: Option<(Source, ResourceId)>, who: u32) {
    if let Some((Source::Ground(id), _)) = physical
        && let Some(d) = world
            .dropped_items
            .iter_mut()
            .find(|d| d.id == id && d.reserved_by == Some(who))
    {
        d.reserved_by = None;
    }
}

//中断时释放货源及原任务的锁，手上的材料由普通搬运归还仓库。
pub(crate) fn release(world: &mut GameWorld, trip: WorkTrip, who: u32, backoff_build: bool) {
    match trip.destination {
        Destination::Workshop { job, order, .. } => release_craft_lock(world, job, order, who),
        Destination::Building { kind, .. } => {
            release_source(world, trip.physical, who);
            crate::build_scheduler::release_build_lock(world, kind, who, backoff_build);
        }
    }
}

//只有出发前才从货位或营地扣除一件。运送途中换工位时保留手中的原物。
fn collect_build_supply(world: &mut GameWorld, i: usize, site: usize, trip: WorkTrip) -> Option<()> {
    let c = &world.citizens[i];
    let (owner, who, cell) = (c.work_player(), c.id, c.cell_pos());
    if let Some((_, idx)) = trip.fixture_job()
        && !world.fixture_supported(&world.buildings[site].fixtures[idx]) { return None; }
    let pos = if let Some((source, kind)) = trip.physical {
        let pos = source.contact(world, owner, cell)?;
        let item = source::take_unit_of_quality(world, source, kind, who, trip.quality, trip.build_voxels)?;
        world.citizens[i].pick_up_item(item, pos);
        pos
    } else {
        let (_, idx) = trip.fixture_job()?;
        let (camp, stands) = camp_pickup(world, owner)?;
        if !stands.contains(&cell) { return None; }
        //当前工人已占用一件预约，实际领货时直接取尚有余额的账目。
        let id = world.resources.find(&world.buildings[site].fixtures[idx].uri)?;
        let (key, _) = world.fixture_account(owner, id)?;
        world.consume_reserve(owner, &key, 1);
        let pos = camp.as_vec3() + Vec3::splat(0.5);
        let c = &mut world.citizens[i];
        c.carrying_reserve = Some(key);
        c.held_tool = None;
        face(c, pos);
        c.set_anim(carry_animation(camp.y - cell.y, true), true);
        pos
    };
    if trip.fixture_job().is_some() && world.citizens[i].golem.is_none() {
        world.events.push(crate::resources::SimEvent::ItemPickedUp { pos });
    }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    Some(())
}

//工匠从货源直接收进备料包，建筑工人逐件送到施工位置。
pub(crate) fn advance(world: &mut GameWorld, i: usize, mut trip: WorkTrip, budget: &mut usize) {
    let c = &world.citizens[i];
    let (who, cell) = (c.id, c.cell_pos());
    let (kind, stand, target, remaining) = match trip.destination {
        Destination::Workshop { job, order, row, bench, .. } => {
            if world.workshops[job.index()].orders.iter().any(|o| o.id == order && o.assigned_to == Some(who)) {
                orders::collect(world, i, job, order, row, bench, trip.physical);
            } else {
                interrupt_citizen_task(world, i, false);
            }
            return;
        }
        Destination::Building { kind, stand, target, remaining } => (kind, stand, target, remaining),
    };
    let pickup = c.carrying.is_none() && c.carrying_reserve.is_none();
    let Some(site) = stations::assigned(world, kind, i) else {
        interrupt_citizen_task(world, i, false);
        return;
    };
    let contact = if pickup || cell != stand { None } else { stations::contact(world, site, kind, cell) };
    let Some(edge) = contact else {
        if *budget == 0 { return; }
        *budget -= 1;
        let Some((stand, path)) = stations::route(world, site, kind, cell) else {
            interrupt_citizen_task(world, i, true);
            return;
        };
        if pickup && collect_build_supply(world, i, site, trip).is_none() {
            interrupt_citizen_task(world, i, true);
            return;
        }
        trip.destination = Destination::Building { kind, stand, target, remaining };
        world.citizens[i].task = CitizenTask::WorkSupply(trip);
        world.citizens[i].path = path.into();
        return;
    };
    //只有待安装配件交给工地，建材仍在工人手里，落锤后按实砌格数消耗。
    if let BuildWorkKind::PlaceSiteFixture { idx, .. } = kind
        && !handoff::put_down(world, i, site, idx, edge) { return; }
    world.citizens[i].task = CitizenTask::BuildWork {
        stand, kind, target_pos: target, remaining, swing_timer: 0.0,
    };
}
