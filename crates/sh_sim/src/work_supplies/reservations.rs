use sh_assets::i18n::ExpectText as _;
use super::{Destination, Source, WorkTrip, WorkshopStock};
use crate::nav::FailureCooldowns;
use crate::pathfinder::find_path_to_any;
use crate::{CitizenTask, CraftOrder, GameWorld, JobId, ResourceId};
use glam::{IVec3, Vec3};
use std::collections::HashMap;

//实物留在货源，账面原料先从可用余额中划出，领取时不再扣第二次。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) enum ClaimSource {
    Item(Source, ResourceId),
    Account(String),
}

//同一配方行可以从几个不同的货源取料。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct IngredientClaim {
    pub(super) row: usize,
    pub(super) source: ClaimSource,
    pub(super) units: u32,
}

impl IngredientClaim {
    //只有去营地领取的账面原料没有物理货源。
    pub(super) fn physical(&self) -> Option<(Source, ResourceId)> {
        match self.source {
            ClaimSource::Item(source, kind) => Some((source, kind)),
            ClaimSource::Account(_) => None,
        }
    }
}

impl CraftOrder {
    //统计本批这一行已经预约、尚未拿到手的数量。
    pub(crate) fn promised(&self, row: usize) -> u32 {
        self.claims.iter().filter(|c| c.row == row).map(|c| c.units).sum()
    }

    //清点采集需求时从全城实物里扣除已经划给本批的品种。
    pub(crate) fn reserved_inputs(&self) -> impl Iterator<Item = (ResourceId, u32)> + '_ {
        self.claims.iter().filter_map(|c| c.physical().map(|(_, kind)| (kind, c.units)))
    }

    //从可领余额中划出的账面原料仍属于本城，直到制作完成才消耗。
    pub(crate) fn reserved_accounts(&self) -> impl Iterator<Item = (&str, u32)> + '_ {
        self.claims.iter().filter_map(|c| match &c.source {
            ClaimSource::Account(key) => Some((key.as_str(), c.units)),
            ClaimSource::Item(..) => None,
        })
    }

    //到达时只允许核销本次出发选中的那笔预约。
    pub(super) fn claim_index(&self, row: usize, physical: Option<(Source, ResourceId)>) -> Option<usize> {
        self.claims.iter().position(|c| c.row == row && c.physical() == physical)
    }

    //实际收到一件才减少预约，剩余整件仍归本批。
    pub(super) fn received(&mut self, index: usize) {
        self.claims[index].units -= 1;
        if self.claims[index].units == 0 { self.claims.remove(index); }
    }
}

impl GameWorld {
    //营地已派发的建筑配件优先留给施工工人。
    pub(super) fn free_ingredient_account(&self, owner: u8, key: &str) -> u32 {
        let count = self.reserve_count(owner, key);
        if count == 0 { return 0; }
        let Some(id) = self.resources.find(key) else { return count };
        let mut available = 0;
        self.visit_free_fixture_accounts(owner, id, |k, n| {
            if k == key { available = n; }
        });
        available
    }
}

//派工快照建立后同一轮还可能派出搬运工或医师，提交前重新核对每笔余量。
pub(super) fn reserve(world: &mut GameWorld, owner: u8, who: u32, claims: &[IngredientClaim]) -> bool {
    let mut ground = Vec::new();
    let mut accounts = HashMap::new();
    let mut boxes = HashMap::new();
    for claim in claims {
        match &claim.source {
            ClaimSource::Account(key) => {
                *accounts.entry(key.as_str()).or_insert(0u32) += claim.units;
            }
            ClaimSource::Item(Source::Container(id, grade), kind) => {
                *boxes.entry((*id, *kind, *grade)).or_insert(0u32) += claim.units;
            }
            ClaimSource::Item(Source::Ground(id), kind) => {
                let Some(index) = world.dropped_items.iter().position(|d| d.id == *id && d.kind == *kind
                    && d.reserved_by.is_none() && world.drop_owner(d) == Some(owner) && world.intact_unit(d))
                    else { return false };
                ground.push(index);
            }
        }
    }
    if accounts.iter().any(|(&key, &n)| world.free_ingredient_account(owner, key) < n) { return false; }
    if !boxes.is_empty() {
        for lot in world.free_box_items(owner) {
            let key = (world.furniture[lot.furniture].id, lot.kind, lot.quality);
            if let Some(n) = boxes.get_mut(&key) { *n = n.saturating_sub(lot.units); }
        }
        if boxes.values().any(|&n| n > 0) { return false; }
    }
    for index in ground { world.dropped_items[index].reserved_by = Some(who); }
    for (key, n) in accounts { world.consume_reserve(owner, key, n); }
    true
}

//失败、改派或撤单只解除还没领到手的部分，已领实物由工单按摆放进度处理。
pub(super) fn release_pending(world: &mut GameWorld, job: JobId, id: u32) {
    let Some(order) = world.workshops[job.index()].orders.iter_mut()
        .find(|o| o.id == id && !o.claims.is_empty()) else { return };
    let owner = order.owner;
    let who = order.assigned_to.expect_text("sim.work_supplies.must_craftsmen_batches_collected");
    for claim in std::mem::take(&mut order.claims) {
        match claim.source {
            ClaimSource::Account(key) => *world.reserve_entry(owner, &key) += claim.units,
            ClaimSource::Item(source, kind) => super::release_source(world, Some((source, kind)), who),
        }
    }
}

//搬柜或腐坏时检查整批后续取件。同柜余量不足时优先保留已到附近的工匠。
pub(crate) fn reconcile_pickups(world: &mut GameWorld, affected: impl Fn(u32) -> bool) {
    let mut waiting = Vec::new();
    for job in JobId::crafters(&world.resources) {
        for order in &world.workshops[job.index()].orders {
            let Some(who) = order.assigned_to else { continue };
            for claim in &order.claims {
                let Some((Source::Container(id, grade), kind)) = claim.physical() else { continue };
                if !affected(id) { continue; }
                let Some(i) = world.citizens.iter().position(|c| c.id == who) else { continue };
                let c = &world.citizens[i];
                let distance = match c.task {
                    CitizenTask::WorkSupply(trip) if trip.box_pickup() == Some((id, kind, grade)) => c.path.len(),
                    _ => usize::MAX,
                };
                waiting.push((distance, who, i, job, order.id, id, kind, grade));
            }
        }
    }
    waiting.sort_unstable_by_key(|&(distance, who, ..)| (distance, who));
    let mut released = std::collections::HashSet::new();
    for (_, _, i, job, order, id, kind, grade) in waiting.into_iter().rev() {
        if released.contains(&order) || world.reserved_unit_in_box(&world.citizens[i], id, kind, grade) { continue; }
        released.insert(order);
        replan_inputs(world, i, job, order);
    }
}

//地面预约绑定实物编号，同一批有几件同时变质也只重配一次。
pub(crate) fn reconcile_ground_pickups(world: &mut GameWorld, lost: &mut HashMap<u32, u32>) {
    let mut affected = Vec::new();
    for job in JobId::crafters(&world.resources) {
        for order in &world.workshops[job.index()].orders {
            let Some(who) = order.assigned_to else { continue };
            let mut missing = false;
            for claim in &order.claims {
                let Some((Source::Ground(id), _)) = claim.physical() else { continue };
                if lost.get(&id) == Some(&who) {
                    lost.remove(&id);
                    missing = true;
                }
            }
            if missing && let Some(i) = world.citizens.iter().position(|c| c.id == who) {
                affected.push((i, job, order.id));
            }
        }
    }
    for (i, job, order) in affected {
        replan_inputs(world, i, job, order);
    }
}

//行进中立即改道，已拿到手的原料继续完成拾取动作，下一趟再为未领部分配料。
fn replan_inputs(world: &mut GameWorld, i: usize, job: JobId, order: u32) {
    if let CitizenTask::WorkSupply(trip) = world.citizens[i].task {
        trip.reroute(world, i);
    } else {
        release_pending(world, job, order);
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }
}

//复核本批预约货源的可用站位，途中箱柜可能搬迁，地面食材也可能腐坏。
fn pickup_goals(
    world: &GameWorld,
    owner: u8,
    who: u32,
    start: IVec3,
    physical: Option<(Source, ResourceId)>,
) -> Option<Vec<IVec3>> {
    let mut goals = match physical {
        None => super::camp_pickup(world, owner)?.1,
        Some((Source::Ground(id), kind)) => {
            let d = world.dropped_items.iter().find(|d| {
                d.id == id && d.kind == kind && d.reserved_by == Some(who)
                    && world.drop_owner(d) == Some(owner) && world.intact_unit(d)
            })?;
            crate::scheduler::adjacent_or_self_cells(&world.terrain, d.cell)
        }
        Some((Source::Container(id, _), _)) => {
            let f = world.furniture.iter().find(|f| {
                f.id == id && f.built && f.owner == owner && !f.should_restock
                    && !world.dismantling_fixture(f) && !world.fixture_relocating(id)
            })?;
            world.installation_stands(f)
        }
    };
    goals.retain(|&p| world.topology.are_connected(start, p));
    (!goals.is_empty()).then_some(goals)
}

//正常取料直接使用派工时配好的批次，发生断路后才重新清点未领部分。
pub(super) fn begin_pickup(world: &mut GameWorld, i: usize, job: JobId, id: u32, row: usize,
    bench: Vec3, budget: &mut usize) -> bool {
    let c = &world.citizens[i];
    let (who, owner, start) = (c.id, c.owner, c.cell_pos());
    let idx = world.workshops[job.index()].orders.iter().position(|o| o.id == id).unwrap();
    let order = &world.workshops[job.index()].orders[idx];
    if order.claims.is_empty() {
        let Some(recipe) = world.workshop_recipe(owner, job, &order.recipe_id) else { return false };
        let mut stock = WorkshopStock::for_batch(world, owner, &recipe.ingredients);
        let Ok(batch) = world.local_inputs(&stock, start, &recipe.ingredients, Some(order)) else { return false };
        let claims = stock.assign(world, start, &recipe.ingredients, batch);
        if !reserve(world, owner, who, &claims) { return false; }
        world.workshops[job.index()].orders[idx].claims = claims;
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }
    let Some(claim) = world.workshops[job.index()].orders[idx].claims.iter().find(|c| c.row == row)
        else { return false };
    let physical = claim.physical();
    let goals = pickup_goals(world, owner, who, start, physical);
    let path = match goals {
        //同柜连续取件仍逐件核销和播放动作，但原地交接无需排队寻路。
        Some(goals) if goals.contains(&start) => Some(Vec::new()),
        Some(_) if *budget == 0 => return true,
        Some(goals) => {
            *budget -= 1;
            find_path_to_any(&world.terrain, start, &goals)
        }
        None => None,
    };
    let Some(path) = path else {
        if let Some((Source::Ground(source) | Source::Container(source, _), _)) = physical {
            world.cooldowns.mark_failed(FailureCooldowns::pack_id(8, source), world.tick_count);
        }
        return false;
    };
    let worker = &mut world.citizens[i];
    worker.task = CitizenTask::WorkSupply(WorkTrip {
        build_voxels: 0, quality: None, physical,
        destination: Destination::Workshop {
            job, order: id, row, bench, carrying_inputs: world.workshops[job.index()].orders[idx].carrying_inputs(),
        },
    });
    worker.path = path.into();
    worker.held_tool = None;
    true
}
