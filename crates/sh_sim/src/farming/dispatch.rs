use std::cmp::Reverse;
use std::collections::HashMap;

use glam::IVec3;

use super::{FarmPlotState, FarmWorkKind};
use super::work::work_priority;
use crate::nav::FailureCooldowns;
use crate::pathfinder::FastMap;
use crate::scheduler::adjacent_preferred_cells;
use crate::harvest::HarvestDemand;
use crate::{GameWorld, ResourceId};

//同一块田的所有候选格共用选种结果和已领任务人数。
struct Field {
    workers: u32,
    zone: usize,
    ready: Option<bool>,
}

//这一轮的天气预报和枯萎优先级不随农夫改变。
struct Offer {
    index: usize,
    kind: FarmWorkKind,
    priority: (u8, f32),
}

//每轮按城镇收集一次农活，保留同分任务原有的地块顺序。
pub(crate) struct FieldJobs {
    work: Vec<Vec<Offer>>,
    fertilizer: Vec<Option<Vec<(usize, usize)>>>,
    harvest: Vec<usize>,
    soil_ready: bool,
    fields: FastMap<u32, Field>,
    needs: Vec<HashMap<ResourceId, u32>>,
}

impl FieldJobs {
    //只为世界中实际分配的城镇建表。
    fn empty(towns: usize) -> Self {
        Self {
            work: (0..towns).map(|_| Vec::new()).collect(),
            fertilizer: vec![None; towns],
            harvest: vec![0; towns],
            soil_ready: false,
            fields: Default::default(),
            needs: (0..towns).map(|_| HashMap::new()).collect(),
        }
    }

    //排序只需知道是否有抢收工作，实际轮到农活再计算每格的天气、土壤和缺货量。
    pub(crate) fn can_harvest(world: &GameWorld, owner: u8) -> bool {
        world.crop_growth.harvest.iter().any(|&i| {
            let plot = &world.farm_plots[i];
            plot.owner == owner && plot.reserved_by.is_none()
                && world.farm_zones.binary_search_by_key(&plot.zone_id, |z| z.id)
                    .is_ok_and(|idx| !world.farm_zones[idx].keeps_crop(plot.state))
        })
    }

    //只有具备施肥能力且没有更紧急农活的农夫才需要检查启用施肥的田。
    pub(crate) fn fertilizer(&mut self, world: &GameWorld, owner: u8) -> &[(usize, usize)] {
        self.fertilizer[owner as usize].get_or_insert_with(|| {
            let mut choices = Vec::new();
            if world.crops.fertilizers.is_empty() { return choices; }
            for (zone, z) in world.farm_zones.iter().enumerate() {
                if z.owner != owner || z.fertilizer == super::FertilizerChoice::Off { continue; }
                for idx in super::plot_indices(&world.farm_plots, z.id) {
                    let p = &world.farm_plots[idx];
                    if p.reserved_by.is_none() && p.fertilizer.is_none()
                        && matches!(p.state, FarmPlotState::Growing { crop, .. } if z.crop == Some(crop)) {
                        choices.push((idx, zone));
                    }
                }
            }
            choices
        })
    }

    //采收工和带篮续收都不需要查看待耕格。
    pub(crate) fn collect(world: &GameWorld, basket: Option<(u8, ResourceId)>) -> Self {
        let _timing = sh_assets::profile::subsystem("sim.farming.movement_agricultural_land", concat!(module_path!(), "::collect"));
        let mut jobs = Self::empty(world.towns.len());
        for (zone, z) in world.farm_zones.iter().enumerate() {
            if basket.is_some_and(|(owner, _)| z.owner != owner) { continue; }
            jobs.fields.insert(z.id, Field { workers: 0, zone, ready: None });
        }
        jobs.collect_plots(world, &world.crop_growth.harvest, basket);
        for (end, work) in jobs.harvest.iter_mut().zip(&jobs.work) { *end = work.len(); }
        jobs
    }

    //同一轮先存采收候选，轮到农夫时才在后面追加整地和播种候选。
    fn collect_plots(&mut self, world: &GameWorld, indices: &std::collections::BTreeSet<usize>, basket: Option<(u8, ResourceId)>) {
        let mut plans = HashMap::new();
        for &idx in indices {
            let plot = &world.farm_plots[idx];
            let Some(field) = self.fields.get_mut(&plot.zone_id) else { continue };
            if world.farm_zones[field.zone].keeps_crop(plot.state) { continue; }
            if plot.reserved_by.is_some() {
                field.workers += 1;
                continue;
            }
            if let Some((_, product)) = basket {
                let FarmPlotState::Mature { crop, .. } = plot.state else { continue };
                if world.crops.get(crop).drop_resource != product { continue; }
            } else if let FarmPlotState::Mature { crop, .. } = plot.state {
                self.needs[plot.owner as usize].entry(world.crops.get(crop).drop_resource).or_default();
            }
            //有空垄时才查本田选种，一轮派工只查一次。
            if matches!(plot.state, FarmPlotState::TilledEmpty) {
                if plot.is_furrow { continue; }
                let zone = &world.farm_zones[field.zone];
                if !zone.can_sow_at(world, plot.cell) || !*field.ready.get_or_insert_with(|| zone.sowing_crop(world).is_some()) { continue; }
            }
            if let Some(kind) = plot.pending_work(true, plot.soil_block(world).is_some()) {
                let owner = plot.owner as usize;
                let plan = plans.entry(plot.owner).or_insert_with(|| world.growth_plan(plot.owner));
                let priority = work_priority(world, plot, kind, plan);
                self.work[owner].push(Offer { index: idx, kind, priority });
            }
        }
    }

    //普通派工和提前复工共用本轮的缺货量、仓储限制和田格预约。
    pub(crate) fn offer(&mut self, world: &GameWorld, i: usize, harvest_only: bool,
                        demand: &mut HashMap<u8, HarvestDemand>)
                        -> Option<(usize, FarmWorkKind, Vec<IVec3>)> {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::offer"));
        let worker = &world.citizens[i];
        let owner = worker.owner;
        if !harvest_only && !self.soil_ready {
            self.collect_plots(world, &world.crop_growth.soil, None);
            self.soil_ready = true;
        }
        if self.work[owner as usize].is_empty() || harvest_only && self.harvest[owner as usize] == 0 { return None; }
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

//抢收和口粮缺口优先。翻土播种先选伸手可及的格子，再按续作步数逐圈比较人手和距离。
pub(crate) fn pick_field(
    world: &GameWorld, worker: &crate::Citizen, jobs: &FieldJobs, harvest_only: bool,
) -> Option<(usize, FarmWorkKind, Vec<IVec3>)> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::pick_field"));
    let (owner, start, pos) = (worker.owner, worker.cell_pos(), worker.pos);
    let mut best = None;
    let mut rank = (u8::MAX, f32::INFINITY, Reverse(0), i32::MAX, f32::INFINITY, f32::INFINITY);
    let steps = i32::from(world.resources.farming.row_steps);
    let needs = &jobs.needs[owner as usize];
    let limit = u32::from(world.resources.harvesting.demand_limit);
    let full = worker.carrying.is_none() && world.town(owner).inventory_full();
    let scoring = &world.crops.scoring;
    let mut last_field = None;
    let work = &jobs.work[owner as usize];
    let end = if harvest_only { jobs.harvest[owner as usize] } else { work.len() };
    for &Offer { index: idx, kind, priority: (tier, rot) } in &work[..end] {
        if (tier, rot) > (rank.0, rank.1) { continue; }
        let p = &world.farm_plots[idx];
        if p.owner != owner || p.reserved_by.is_some()
            || (full && matches!(p.state, FarmPlotState::Mature { .. }))
            || world.cooldowns.is_cooling(FailureCooldowns::pack_cell(3, p.cell), world.tick_count) { continue; }
        let need = if needs.len() > 1 && let FarmPlotState::Mature { crop, .. } = p.state {
            needs[&world.crops.get(crop).drop_resource].min(limit)
        } else { 0 };
        let band = if kind == FarmWorkKind::Harvest { 0 } else {
            let d = (p.cell - start).abs();
            let walk = (d.x + d.z - 1).max(d.y - 1).max(0);
            (walk + steps - 1) / steps
        };
        if (tier, rot, Reverse(need), band) > (rank.0, rank.1, rank.2, rank.3) { continue; }
        let workers = match last_field {
            Some((id, workers)) if id == p.zone_id => workers,
            _ => {
                let workers = jobs.fields[&p.zone_id].workers;
                last_field = Some((p.zone_id, workers));
                workers
            }
        };
        let distance = p.world_center().distance_squared(pos);
        let key = (tier, rot, Reverse(need), band, scoring.cost(workers, distance.sqrt()), distance);
        if key >= rank { continue; }
        let goals = reachable_stands(world, start, p.cell);
        if !goals.is_empty() {
            rank = key;
            best = Some((idx, kind, goals));
        }
    }
    best
}

//已经够得到就留在原地，否则只选择连通的作业站位。
pub(super) fn reachable_stands(world: &GameWorld, start: IVec3, target: IVec3) -> Vec<IVec3> {
    if crate::scheduler::within_reach(start, target) && world.terrain.is_walkable(start.x, start.y, start.z) {
        return vec![start];
    }
    let mut goals = adjacent_preferred_cells(&world.terrain, target);
    goals.retain(|&cell| world.topology.are_connected(start, cell));
    if goals.is_empty() && world.topology.are_connected(start, target) { goals.push(target); }
    goals
}
