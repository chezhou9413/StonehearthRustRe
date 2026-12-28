use super::{FarmPlotCell, FarmPlotState, FarmZone, FarmZoneStats, FarmWorkKind, collect_stats};
use crate::{GameWorld, HarvestBlock, ResourceId};
use crate::ai::JobCapabilities;
use crate::nav::FailureCooldowns;
use crate::scheduler::adjacent_preferred_cells;

//工坊可定位野外资源、田格和已经选种的药壶。
pub enum IngredientSource {
    Harvest(u32),
    Transplant(u32),
    Field { zone_id: u32, pos: glam::Vec3 },
    Planter { id: u32, pos: glam::Vec3 },
}

//同一片可通行区域只检查一次。正在处理其他工作的居民忙完仍能接单。
#[derive(Default)]
struct Crew {
    count: usize,
    regions: Vec<u32>,
}

impl Crew {
    //保留能工作但暂时找不到出口的居民人数，方便区分无人和断路。
    fn add(&mut self, region: u32) {
        self.count += 1;
        if region != 0 && !self.regions.contains(&region) { self.regions.push(region); }
    }

    //沿用派工站位和连通域，查看农田时不发起寻路。
    fn reaches(&self, world: &GameWorld, plot: &FarmPlotCell) -> bool {
        self.regions.contains(&world.topology.region_of(plot.cell))
            || adjacent_preferred_cells(&world.terrain, plot.cell).iter()
                .any(|&g| self.regions.contains(&world.topology.region_of(g)))
    }

    //区分暂无可用人手、断路和短时间内等待重试的地块。
    fn inspect(&self, world: &GameWorld, plot: &FarmPlotCell, stats: &mut FarmZoneStats) {
        stats.waiting_cells += 1;
        if self.count == 0 { return; }
        if !self.reaches(world, plot) {
            stats.unreachable_cells += 1;
            stats.first_unreachable.get_or_insert_with(|| plot.world_center());
        } else if world.cooldowns.is_cooling(FailureCooldowns::pack_cell(3, plot.cell), world.tick_count) {
            stats.retry_cells += 1;
        }
    }
}

impl GameWorld {
    //魔像可以帮忙采收，翻土和播种需要具备耕作能力的居民。
    fn farm_crew(&self, owner: u8) -> (Crew, Crew) {
        let (mut tillers, mut harvesters) = (Crew::default(), Crew::default());
        let town = self.town(owner);
        if town.town_alert || !town.work_enabled.job { return (tillers, harvesters); }
        for (i, c) in self.citizens.iter().enumerate() {
            if c.owner != owner || c.is_incapacitated() || self.campaigns.titan.snared(c.id)
                || c.buffs.has(crate::buffs::BuffKind::Lightning) || self.current_order(c).0 != crate::PartyOrder::None {
                continue;
            }
            let caps = JobCapabilities::for_citizen(self, c);
            if !caps.harvest_field && !caps.farm { continue; }
            let region = self.departure_cell(i).map_or(0, |p| self.topology.region_of(p));
            if caps.farm { tillers.add(region); }
            if caps.harvest_field { harvesters.add(region); }
        }
        (tillers, harvesters)
    }

    //积存的实物可以直接取出。自动采收则区分整株和普通产物。
    fn planter_ingredient(&self, owner: u8, choices: &[ResourceId]) -> Option<IngredientSource> {
        let defs = self.crops.planters.as_ref()?;
        self.furniture.iter().filter(|f| f.built && f.owner == owner && !f.should_restock && !f.unclaimed())
            .find(|f| f.planter.as_ref().is_some_and(|s| {
                s.stored.iter().any(|(item, _)| choices.contains(item))
                    || s.harvest && s.selected.is_some_and(|n| {
                        let crop = &defs.crops[n];
                        let product = if s.whole { crop.plant.unwrap_or(crop.item) } else { crop.item };
                        choices.contains(&product)
                    })
            }))
            .map(|f| IngredientSource::Planter { id: f.id, pos: f.pos })
    }

    //优先定位可采收的成熟田格，其次找野生资源和栽培容器，再看在长的作物或已选种的农田。
    pub fn ingredient_source(&self, owner: u8, choices: &[ResourceId]) -> Result<IngredientSource, HarvestBlock> {
        let gather = || self.nearest_ingredient_harvest(owner, choices)
            .or_else(|problem| self.planter_ingredient(owner, choices).ok_or(problem));
        if !self.crops.items.iter().any(|d| choices.contains(&d.drop_resource)) { return gather(); }
        let matches = |crop| choices.contains(&self.crops.get(crop).drop_resource);
        let selected: std::collections::HashSet<_> = self.farm_zones.iter()
            .filter(|z| z.owner == owner && !z.harvest_disabled && z.crop.is_some_and(matches)).map(|z| z.id).collect();
        let (_, harvesters) = self.farm_crew(owner);
        let center = self.player_camp(owner);
        let plan = self.growth_plan(owner);
        let mut best = None;
        for p in self.farm_plots.iter().filter(|p| p.owner == owner && !p.is_furrow) {
            if self.farm_zones.binary_search_by_key(&p.zone_id, |z| z.id)
                .is_ok_and(|idx| self.farm_zones[idx].keeps_crop(p.state)) { continue; }
            let (tier, hours) = match p.state {
                FarmPlotState::Mature { crop, .. } if matches(crop) => {
                    let ready = p.reserved_by.is_some() || (harvesters.reaches(self, p)
                        && !self.cooldowns.is_cooling(FailureCooldowns::pack_cell(3, p.cell), self.tick_count));
                    (if ready { 0 } else { 2 }, self.crop_rot_hours(p, &plan).unwrap_or(f32::INFINITY))
                }
                FarmPlotState::Growing { crop, stage, timer } if matches(crop) && selected.contains(&p.zone_id) => {
                    (if harvesters.reaches(self, p) { 1 } else { 3 }, self.mature_hours(p.zone_id, crop, stage, timer, &plan))
                }
                FarmPlotState::Renewing { crop, timer: Some(timer) } if matches(crop) && selected.contains(&p.zone_id) => {
                    (if harvesters.reaches(self, p) { 1 } else { 3 }, timer.remaining_hours(self.tick_count))
                }
                _ if selected.contains(&p.zone_id) => (4, 0.0),
                _ => continue,
            };
            let pos = p.world_center();
            let rank = (tier, hours, pos.distance_squared(center), p.zone_id);
            if best.as_ref().is_none_or(|(prev, _)| rank < *prev) {
                best = Some((rank, IngredientSource::Field { zone_id: p.zone_id, pos }));
            }
        }
        match best {
            Some(((0, ..), source)) => Ok(source),
            Some((_, field)) => Ok(gather().unwrap_or(field)),
            None => gather(),
        }
    }

    //首次成熟、最早枯萎和障碍位置均按实际地块统计，休耕仍可收获上一茬。
    pub fn farm_status(&self, zone: &FarmZone) -> FarmZoneStats {
        let plan = self.growth_plan(zone.owner);
        let (tillers, harvesters) = self.farm_crew(zone.owner);
        let ready = zone.sowing_crop(self).is_some();
        let mut stats = collect_stats(&self.farm_plots, zone.id, |plot, stats| {
            let cell = plot.cell;
            stats.exposed_cells += usize::from(!plot.is_furrow && !self.terrain.is_sheltered(cell.x, cell.y, cell.z));
            stats.fertilized_cells += usize::from(plot.fertilizer.is_some());
            let block = plot.soil_block(self);
            if !zone.keeps_crop(plot.state) && let Some(kind) = plot.pending_work(ready && zone.can_sow_at(self, cell), block.is_some()) {
                let crew = if kind == FarmWorkKind::Harvest { &harvesters } else { &tillers };
                crew.inspect(self, plot, stats);
            }
            let crop = match plot.state {
                FarmPlotState::Growing { crop, stage, timer } => {
                    let hours = self.mature_hours(zone.id, crop, stage, timer, &plan);
                    if stats.next_mature_hours.is_none_or(|t| hours < t) {
                        stats.next_mature_hours = Some(hours);
                    }
                    crop
                }
                FarmPlotState::Renewing { crop, timer } => {
                    if let Some(clock) = timer {
                        let hours = clock.remaining_hours(self.tick_count);
                        if stats.next_mature_hours.is_none_or(|t| hours < t) {
                            stats.next_mature_hours = Some(hours);
                        }
                    }
                    crop
                }
                FarmPlotState::Mature { crop, .. } => {
                    if let Some(hours) = self.crop_rot_hours(plot, &plan)
                        && stats.first_rot_hours.is_none_or(|t| hours < t) {
                        stats.first_rot_hours = Some(hours);
                        stats.first_rot_pos = Some(plot.world_center());
                    }
                    crop
                }
                FarmPlotState::Withered { crop } => crop,
                FarmPlotState::Untilled | FarmPlotState::TilledEmpty => {
                    if let Some(reason) = block {
                        match reason {
                            super::SoilBlock::Vegetation => stats.obstructed_cells += 1,
                            _ => stats.unusable_cells += 1,
                        }
                        stats.first_soil_issue.get_or_insert_with(|| (plot.world_center(), reason));
                    }
                    return;
                }
                FarmPlotState::TilledFurrow => return,
            };
            stats.previous_cells += usize::from(zone.crop != Some(crop));
        });
        stats.tillers = tillers.count;
        stats.harvesters = harvesters.count;
        stats.blocked_planting = zone.crop.is_some() && !ready;
        stats
    }
}
