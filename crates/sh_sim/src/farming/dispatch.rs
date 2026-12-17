use std::cmp::Reverse;
use std::collections::HashMap;

use glam::{IVec2, IVec3, Vec3};

use super::{FarmPlotState, FarmWorkKind};
use super::work::work_priority;
use crate::nav::FailureCooldowns;
use crate::scheduler::adjacent_preferred_cells;
use crate::town::MAX_TOWNS;
use crate::harvest::HarvestDemand;
use crate::{GameWorld, ResourceId};

//同一块田的所有候选格共用选种结果和已领任务人数。
struct Field {
    origin: IVec2,
    workers: u32,
    ready: bool,
}

//每轮按城镇收集一次农活，保留同分任务原有的地块顺序。
#[derive(Default)]
pub(crate) struct FieldJobs {
    work: [Vec<(usize, FarmWorkKind)>; MAX_TOWNS],
    fields: HashMap<u32, Field>,
    needs: [HashMap<ResourceId, u32>; MAX_TOWNS],
}

impl FieldJobs {
    //空手派工需要所有工序，带篮续收只找本城能装进这一篮的作物。
    pub(crate) fn collect(world: &GameWorld, basket: Option<(u8, ResourceId)>) -> Self {
        let mut jobs = Self::default();
        let mut levels = [None; MAX_TOWNS];
        for z in &world.farm_zones {
            if basket.is_some_and(|(owner, _)| z.owner != owner) { continue; }
            let ready = basket.is_none() && z.crop.is_some_and(|id| {
                let level = levels[z.owner as usize].get_or_insert_with(|| world.max_farmer_level(z.owner));
                let crop = world.crops.get(id);
                *level >= crop.level_requirement && world.crop_known(z.owner, &crop.key)
            });
            jobs.fields.insert(z.id, Field { origin: z.origin_xz, workers: 0, ready });
        }
        for (idx, plot) in world.farm_plots.iter().enumerate() {
            if matches!(plot.state, FarmPlotState::TilledFurrow | FarmPlotState::Growing { .. }) { continue; }
            let Some(field) = jobs.fields.get_mut(&plot.zone_id) else { continue };
            if plot.reserved_by.is_some() {
                field.workers += 1;
                continue;
            }
            if let Some((_, product)) = basket {
                let FarmPlotState::Mature { crop, .. } = plot.state else { continue };
                if world.crops.get(crop).drop_resource != product { continue; }
            } else if let FarmPlotState::Mature { crop, .. } = plot.state {
                jobs.needs[plot.owner as usize].entry(world.crops.get(crop).drop_resource).or_default();
            }
            if let Some(kind) = plot.pending_work(field.ready, plot.soil_block(world).is_some()) {
                jobs.work[plot.owner as usize].push((idx, kind));
            }
        }
        jobs
    }

    //供调度器判断本轮是否有农活等待分配。
    pub(crate) fn is_empty(&self) -> bool {
        self.work.iter().all(Vec::is_empty)
    }

    //普通派工和提前复工共用本轮的缺货量、仓储限制和田格预约。
    pub(crate) fn offer(&mut self, world: &GameWorld, i: usize, harvest_only: bool,
                        demand: &mut HashMap<u8, HarvestDemand>)
                        -> Option<(usize, FarmWorkKind, Vec<IVec3>)> {
        let worker = &world.citizens[i];
        let owner = worker.owner;
        if self.work[owner as usize].is_empty() { return None; }
        //各地采收能满足的口粮缺口不同，同种产物在本次选田时只查一次。
        let needs = &mut self.needs[owner as usize];
        if needs.len() > 1 && !world.town(owner).inventory_full() {
            let region = world.topology.region_of(worker.cell_pos());
            let demand = demand.entry(owner).or_default();
            for (&id, need) in needs {
                *need = demand.need(world, owner, region, id);
            }
        }
        pick_field(world, worker, self, harvest_only)
    }

    //把此人实际接下的收获同步给后面的农夫和采集工，耕地与播种不占需求。
    pub(crate) fn reserve(&mut self, world: &mut GameWorld, idx: usize, i: usize, demand: &mut HashMap<u8, HarvestDemand>) {
        let plot = &world.farm_plots[idx];
        if let Some(field) = self.fields.get_mut(&plot.zone_id) { field.workers += 1; }
        let worker = &world.citizens[i];
        if matches!(plot.state, FarmPlotState::Mature { .. }) {
            demand.entry(plot.owner).or_default().reserve_plot(world, worker, plot);
        }
        world.farm_plots[idx].reserved_by = Some(worker.id);
    }
}

//临近枯萎先抢收，其余成熟作物按缺口分配，同级再比较农田人手和距离。
pub(crate) fn pick_field(
    world: &GameWorld, worker: &crate::Citizen, jobs: &FieldJobs, harvest_only: bool,
) -> Option<(usize, FarmWorkKind, Vec<IVec3>)> {
    let (owner, start, pos) = (worker.owner, worker.cell_pos(), worker.pos);
    let mut best = None;
    let mut rank = (u8::MAX, f32::INFINITY, Reverse(0), f32::INFINITY, f32::INFINITY);
    let needs = &jobs.needs[owner as usize];
    let limit = u32::from(world.resources.harvesting.demand_limit);
    let full = worker.carrying.is_none() && world.town(owner).inventory_full();
    let plan = world.growth_plan(owner);
    let scoring = &world.crops.scoring;
    for &(idx, kind) in &jobs.work[owner as usize] {
        if harvest_only && kind != FarmWorkKind::Harvest { continue; }
        let p = &world.farm_plots[idx];
        if p.owner != owner || p.reserved_by.is_some()
            || (full && matches!(p.state, FarmPlotState::Mature { .. }))
            || world.cooldowns.is_cooling(FailureCooldowns::pack_cell(3, p.cell), world.tick_count) { continue; }
        let (tier, rot) = work_priority(world, p, kind, &plan);
        if (tier, rot) > (rank.0, rank.1) { continue; }
        let need = if needs.len() > 1 && let FarmPlotState::Mature { crop, .. } = p.state {
            needs[&world.crops.get(crop).drop_resource].min(limit)
        } else { 0 };
        let Field { origin, workers, .. } = jobs.fields[&p.zone_id];
        let field = Vec3::new(origin.x as f32 + 0.5, p.cell.y as f32, origin.y as f32 + 0.5);
        let cost = scoring.cost(workers, field.distance(pos));
        let key = (tier, rot, Reverse(need), cost, p.world_center().distance_squared(pos));
        if key >= rank { continue; }
        let goals = reachable_stands(world, start, p.cell);
        if !goals.is_empty() {
            rank = key;
            best = Some((idx, kind, goals));
        }
    }
    best
}

//站在田格内时可以就地作业，其余情况优先选择能走到的正交邻格。
pub(super) fn reachable_stands(world: &GameWorld, start: IVec3, target: IVec3) -> Vec<IVec3> {
    if start == target && world.terrain.is_walkable(start.x, start.y, start.z) {
        return vec![start];
    }
    let mut goals = adjacent_preferred_cells(&world.terrain, target);
    goals.retain(|&cell| world.topology.are_connected(start, cell));
    if goals.is_empty() && world.topology.are_connected(start, target) { goals.push(target); }
    goals
}
