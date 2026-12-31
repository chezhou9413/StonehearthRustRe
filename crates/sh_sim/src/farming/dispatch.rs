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
    soil: Option<Vec<(usize, FarmWorkKind)>>,
}

//这一轮的天气预报和枯萎优先级不随农夫改变。
struct Offer {
    index: usize,
    priority: (u8, f32),
}

//每轮按城镇收集一次农活，保留同分任务原有的地块顺序。
pub(crate) struct FieldJobs {
    work: Vec<Vec<Offer>>,
    fertilizer: Vec<Option<Vec<(usize, usize)>>>,
    counted_soil: bool,
    nearby: Vec<(i32, usize)>,
    fields: FastMap<u32, Field>,
    needs: Vec<HashMap<ResourceId, u32>>,
}

impl FieldJobs {
    //只为世界中实际分配的城镇建表。
    fn empty(towns: usize) -> Self {
        Self {
            work: (0..towns).map(|_| Vec::new()).collect(),
            fertilizer: vec![None; towns],
            counted_soil: false,
            nearby: Vec::new(),
            fields: Default::default(),
            needs: (0..towns).map(|_| HashMap::new()).collect(),
        }
    }

    //派工和满篮卸货都只考虑本城尚未预约且允许采收的田格。
    pub(super) fn unclaimed_harvest(world: &GameWorld, owner: u8) -> impl Iterator<Item = &super::FarmPlotCell> {
        world.crop_growth.harvest.iter().map(|&i| &world.farm_plots[i]).filter(move |plot| {
            plot.owner == owner && plot.reserved_by.is_none()
                && world.farm_zones.binary_search_by_key(&plot.zone_id, |z| z.id)
                    .is_ok_and(|idx| !world.farm_zones[idx].keeps_crop(plot.state))
        })
    }

    //排序只需知道是否有抢收工作，实际轮到农活再计算每格的天气、土壤和缺货量。
    pub(crate) fn can_harvest(world: &GameWorld, owner: u8) -> bool {
        Self::unclaimed_harvest(world, owner).next().is_some()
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
            jobs.fields.insert(z.id, Field { workers: 0, zone, soil: None });
        }
        jobs.collect_harvest(world, basket);
        jobs
    }

    //成熟作物和枯株总是先于整地与播种。
    fn collect_harvest(&mut self, world: &GameWorld, basket: Option<(u8, ResourceId)>) {
        let mut plans = HashMap::new();
        for &idx in &world.crop_growth.harvest {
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
            let plan = plans.entry(plot.owner).or_insert_with(|| world.growth_plan(plot.owner));
            let priority = work_priority(world, plot, FarmWorkKind::Harvest, plan);
            self.work[plot.owner as usize].push(Offer { index: idx, priority });
        }
    }

    //普通派工和提前复工共用本轮的缺货量、仓储限制和田格预约。
    pub(crate) fn offer(&mut self, world: &GameWorld, i: usize, harvest_only: bool,
                        demand: &mut HashMap<u8, HarvestDemand>)
                        -> Option<(usize, FarmWorkKind, Vec<IVec3>)> {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::offer"));
        let worker = &world.citizens[i];
        let owner = worker.owner;
        //从在岗农夫统计翻土和播种预约，不为计算竞争人数扫描所有空田。
        if !harvest_only && !self.counted_soil {
            self.counted_soil = true;
            for c in &world.citizens {
                if let crate::CitizenTask::FarmWork { plot_idx, kind: FarmWorkKind::Till | FarmWorkKind::Plant, .. } = c.task {
                    let p = &world.farm_plots[plot_idx];
                    if p.reserved_by == Some(c.id) {
                        self.fields.get_mut(&p.zone_id).unwrap().workers += 1;
                    }
                }
            }
        }
        //各地采收能满足的口粮缺口不同，同种产物在本次选田时只查一次。
        let needs = &mut self.needs[owner as usize];
        if needs.len() > 1 && !world.town(owner).inventory_full() {
            let region = world.topology.region_of(worker.cell_pos());
            let demand = demand.entry(owner).or_default();
            for (&id, need) in needs {
                *need = demand.need(world, owner, region, id);
            }
        }
        let harvest = pick_field(world, worker, self);
        if harvest_only || harvest.is_some() || world.crop_growth.soil.is_empty() { return harvest; }
        self.pick_soil(world, worker)
    }

    //按田界到农夫的最短步数逐圈查找。只为本轮实际访问的田检查土壤、屋顶和种子。
    fn pick_soil(&mut self, world: &GameWorld, worker: &crate::Citizen) -> Option<(usize, FarmWorkKind, Vec<IVec3>)> {
        let start = worker.cell_pos();
        let steps = i32::from(world.resources.farming.row_steps);
        let band = |cell: IVec3| {
            let d = (cell - start).abs();
            ((d.x + d.z - 1).max(d.y - 1).max(0) + steps - 1) / steps
        };
        self.nearby.clear();
        for (i, zone) in world.farm_zones.iter().enumerate() {
            if zone.owner != worker.owner { continue; }
            let lo = IVec3::new(zone.origin_xz.x, zone.y, zone.origin_xz.y);
            let hi = lo + IVec3::new(zone.size_xz.x - 1, 0, zone.size_xz.y - 1);
            self.nearby.push((band(start.clamp(lo, hi)), i));
        }
        self.nearby.sort_unstable();
        let mut best = None;
        let mut rank = (i32::MAX, f32::INFINITY, f32::INFINITY, usize::MAX);
        for &(lower, i) in &self.nearby {
            if lower > rank.0 { break; }
            let zone = &world.farm_zones[i];
            let field = self.fields.get_mut(&zone.id).unwrap();
            let cells = field.soil.get_or_insert_with(|| {
                let mut ready = None;
                world.crop_growth.soil.range(super::plot_indices(&world.farm_plots, zone.id)).filter_map(|&idx| {
                    let p = &world.farm_plots[idx];
                    if p.reserved_by.is_some() { return None; }
                    if matches!(p.state, FarmPlotState::TilledEmpty)
                        && (p.is_furrow || !*ready.get_or_insert_with(|| zone.sowing_crop(world).is_some())
                            || !zone.can_sow_at(world, p.cell)) { return None; }
                    p.pending_work(true, p.soil_block(world).is_some()).map(|kind| (idx, kind))
                }).collect()
            });
            for &(idx, kind) in cells.iter() {
                let p = &world.farm_plots[idx];
                if p.reserved_by.is_some() || world.cooldowns.is_cooling(FailureCooldowns::pack_cell(3, p.cell), world.tick_count) { continue; }
                let distance = p.world_center().distance_squared(worker.pos);
                let key = (band(p.cell), world.crops.scoring.cost(field.workers, distance.sqrt()), distance, idx);
                if key >= rank { continue; }
                let goals = reachable_stands(world, start, p.cell);
                if goals.is_empty() { continue; }
                rank = key;
                best = Some((idx, kind, goals));
            }
        }
        best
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

//先抢收，再按口粮缺口、同田人手与距离选择可达的作物。
pub(crate) fn pick_field(
    world: &GameWorld, worker: &crate::Citizen, jobs: &FieldJobs,
) -> Option<(usize, FarmWorkKind, Vec<IVec3>)> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::pick_field"));
    let (owner, start, pos) = (worker.owner, worker.cell_pos(), worker.pos);
    let mut best = None;
    let mut rank = (u8::MAX, f32::INFINITY, Reverse(0), f32::INFINITY, f32::INFINITY);
    let needs = &jobs.needs[owner as usize];
    let limit = u32::from(world.resources.harvesting.demand_limit);
    let full = worker.carrying.is_none() && world.town(owner).inventory_full();
    let scoring = &world.crops.scoring;
    let mut last_field = None;
    let work = &jobs.work[owner as usize];
    for &Offer { index: idx, priority: (tier, rot) } in work {
        if (tier, rot) > (rank.0, rank.1) { continue; }
        let p = &world.farm_plots[idx];
        if p.owner != owner || p.reserved_by.is_some()
            || (full && matches!(p.state, FarmPlotState::Mature { .. }))
            || world.cooldowns.is_cooling(FailureCooldowns::pack_cell(3, p.cell), world.tick_count) { continue; }
        let need = if needs.len() > 1 && let FarmPlotState::Mature { crop, .. } = p.state {
            needs[&world.crops.get(crop).drop_resource].min(limit)
        } else { 0 };
        if (tier, rot, Reverse(need)) > (rank.0, rank.1, rank.2) { continue; }
        let workers = match last_field {
            Some((id, workers)) if id == p.zone_id => workers,
            _ => {
                let workers = jobs.fields[&p.zone_id].workers;
                last_field = Some((p.zone_id, workers));
                workers
            }
        };
        let distance = p.world_center().distance_squared(pos);
        let key = (tier, rot, Reverse(need), scoring.cost(workers, distance.sqrt()), distance);
        if key >= rank { continue; }
        let goals = reachable_stands(world, start, p.cell);
        if !goals.is_empty() {
            rank = key;
            best = Some((idx, FarmWorkKind::Harvest, goals));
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
