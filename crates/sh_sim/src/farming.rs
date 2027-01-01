pub(crate) mod dispatch;
mod fertilizer;
pub use fertilizer::{FertilizeWork, FertilizerBag, FertilizerChoice};
mod growth;
mod pollination;
pub use pollination::Pollination;
mod renewal;
mod irrigation;
pub use irrigation::FieldWater;
pub(crate) use irrigation::IrrigationIndex;
mod forecast;
pub use growth::GrowthDeadline;
pub(crate) use growth::GrowthIndex;
pub(crate) mod harvest;
mod status;
pub use status::IngredientSource;
pub(crate) mod work;

use glam::{IVec2, IVec3, Vec3};
use sh_assets::defs::CropId;
use sh_assets::i18n::ExpectText as _;
use crate::world::GameWorld;
use crate::resources::HarvestPlan;

//选种时以房主收到指令时的农田、种子和职业状态为准。
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub enum FarmChangeError {
    MissingField,
    MissingCrop,
    SeedRequired,
    LevelRequired(u8),
    WrongField,
}

//单个地块的开垦与生长状态。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum FarmPlotState {
    Untilled,
    TilledFurrow,
    TilledEmpty,
    Growing {
        crop: CropId,
        stage: u8,
        timer: GrowthDeadline,
    },
    Mature { crop: CropId, stage: u8, rot_remaining: Option<GrowthDeadline> },
    Withered { crop: CropId },
    //采果后保留植株，休眠季没有到期任务。
    Renewing { crop: CropId, timer: Option<GrowthDeadline> },
}

// 居民在农田地块上执行的农活类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum FarmWorkKind {
    Till,
    Plant,
    Harvest,
}

//翻土格分为种植垄和沟渠，图案内留空的格子不派工。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FarmPlotCell {
    pub owner: u8,
    pub zone_id: u32,
    pub cell: IVec3,
    pub is_furrow: bool,
    pub pollinated: bool,
    pub fertilizer: Option<crate::ResourceId>,
    pub giant_roll: Option<f32>,
    pub quality: crate::storage::ItemQuality,
    pub mature_model: u8,
    pub giant_scale: f32,
    pub state: FarmPlotState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserved_by: Option<u32>,
}

//空田的受阻原因可随地形和水位恢复，不改变已播种的作物。
#[derive(Clone, Copy, Debug)]
pub enum SoilBlock {
    Vegetation,
    Flooded,
    MissingSoil,
    Occupied,
}

impl FarmPlotCell {
    //已预约的格子不再派人，翻土和播种都要求田格可以耕作。
    fn pending_work(&self, can_sow: bool, obstructed: bool) -> Option<FarmWorkKind> {
        if self.reserved_by.is_some() { return None; }
        match self.state {
            FarmPlotState::Untilled if !obstructed => Some(FarmWorkKind::Till),
            FarmPlotState::TilledEmpty if !self.is_furrow && can_sow && !obstructed => Some(FarmWorkKind::Plant),
            FarmPlotState::Mature { .. } | FarmPlotState::Withered { .. } => Some(FarmWorkKind::Harvest),
            _ => None,
        }
    }

    //水田作物可在一格浅水里翻土、播种，深水和普通作物仍按淹没处理。
    fn soil_block(&self, world: &GameWorld) -> Option<SoilBlock> {
        if !matches!(self.state, FarmPlotState::Untilled | FarmPlotState::TilledEmpty) { return None; }
        let IVec3 { x, y, z } = self.cell;
        let terrain = &world.terrain;
        if terrain.get(x, y, z).is_water() {
            let index = world.farm_zones.binary_search_by_key(&self.zone_id, |z| z.id)
                .expect_text("sim.farming.field_must_belong_existing_fields");
            if !terrain.is_shallow_water_stand(x, y, z)
                || !world.farm_zones[index].crop.and_then(|id| world.resources.water.crops.get(&id)).is_some_and(|r| r.prefers_flooding()) {
                return Some(SoilBlock::Flooded);
            }
        }
        if !world.farm_soil_at(self.cell) { return Some(SoilBlock::MissingSoil); }
        if world.is_plot_blocked_by_obstacle(self.cell) { return Some(SoilBlock::Vegetation); }
        terrain.is_blocked(x, y, z).then_some(SoilBlock::Occupied)
    }

    //地块中心也是农夫转向和事件定位的目标。
    pub fn world_center(&self) -> Vec3 {
        Vec3::new(
            self.cell.x as f32 + 0.5,
            self.cell.y as f32,
            self.cell.z as f32 + 0.5,
        )
    }
}

// 独立农田区域实体
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FarmZone {
    #[serde(default)]
    pub owner: u8,
    pub id: u32,
    pub name: String,
    pub crop: Option<CropId>,
    //主动休耕的农田再次选中时不再自动弹出作物列表。
    pub has_set_crop: bool,
    pub origin_xz: IVec2,
    pub size_xz: IVec2,
    pub y: i32,
    pub underground: bool,
    pub layout: u8,
    pub harvest_disabled: bool,
    pub fertilizer: FertilizerChoice,
    pub water: FieldWater,
}

impl FarmZone {
    //恢复占地前检查矩形，避免无效快照把留空区扩张到地图外。
    pub(crate) fn valid_bounds(&self, world: &GameWorld) -> bool {
        let lo = self.origin_xz;
        if !world.terrain.in_bounds(lo.x, self.y, lo.y) || self.size_xz.min_element() < 1
            || self.size_xz.x > world.terrain.size_x() - lo.x || self.size_xz.y > world.terrain.size_z() - lo.y {
            return false;
        }
        if self.underground {
            return self.layout == 0 && world.crops.underfarm.as_ref()
                .is_some_and(|u| self.size_xz.max_element() <= i32::from(u.max_side));
        }
        if world.crops.layouts.is_empty() { return self.layout == 0 && self.size_xz.max_element() <= 11; }
        let (x, z) = (self.size_xz.x, self.size_xz.y);
        world.crops.layouts.get(self.layout as usize)
            .is_some_and(|s| [false, true].into_iter().any(|r| s.snap(x, z, r) == Some((x, z))))
    }

    //按地表布局或地下农田的许可表选种。
    pub fn allows(&self, world: &GameWorld, crop: CropId) -> bool {
        if self.underground {
            return world.crops.underfarm.as_ref().is_some_and(|u| u.allowed[crop.0 as usize]);
        }
        world.crops.layouts.is_empty() || world.crops.layouts.get(self.layout as usize)
            .is_some_and(|layout| layout.allowed[crop.0 as usize])
    }

    //固定观赏用途的地块没有自动采收开关。
    pub fn can_toggle_harvest(&self, world: &GameWorld) -> bool {
        if self.underground {
            return world.crops.underfarm.as_ref().is_some_and(|u| u.allow_disable_harvest);
        }
        world.crops.layouts.get(self.layout as usize).is_some_and(|layout| layout.allow_disable_harvest)
    }

    //改种后允许采完田里剩下的成熟作物。
    fn keeps_crop(&self, state: FarmPlotState) -> bool {
        self.harvest_disabled && matches!(state, FarmPlotState::Mature { crop, .. } if Some(crop) == self.crop)
    }

    //等级只限制选种。确定品种后，本城的其他农夫也能接手播种和补种。
    fn sowing_crop(&self, world: &GameWorld) -> Option<CropId> {
        self.crop.filter(|&id| world.crop_known(self.owner, &world.crops.get(id).key))
    }

    //冬季只限制露天地块落种，保留已选作物和现有植株。
    pub fn winter_exposed(&self, world: &GameWorld) -> bool {
        !self.underground && world.resources.farming.winter_requires_shelter
            && world.season == sh_assets::palette::Season::Winter
    }

    //按格检查屋顶，半覆盖农田只在棚下补种。
    fn can_sow_at(&self, world: &GameWorld, cell: IVec3) -> bool {
        !self.winter_exposed(world) || world.terrain.is_sheltered(cell.x, cell.y, cell.z)
    }
}

//农田管理面板同时展示当前选种和田里仍在生长的作物。
#[derive(Debug, Clone, Copy, Default)]
pub struct FarmZoneStats {
    pub total_cells: usize,
    pub tilled_cells: usize,
    pub plantable_total: usize,
    pub exposed_cells: usize,
    pub fertilized_cells: usize,
    pub growing_cells: usize,
    pub renewing_cells: usize,
    pub dormant_cells: usize,
    pub mature_cells: usize,
    pub pollinated_cells: usize,
    pub giant_cells: usize,
    pub withered_cells: usize,
    pub reserved_cells: usize,
    pub tillers: usize,
    pub harvesters: usize,
    pub waiting_cells: usize,
    pub unreachable_cells: usize,
    pub retry_cells: usize,
    pub first_unreachable: Option<Vec3>,
    pub obstructed_cells: usize,
    pub unusable_cells: usize,
    pub first_soil_issue: Option<(Vec3, SoilBlock)>,
    pub previous_cells: usize,
    pub blocked_planting: bool,
    pub next_mature_hours: Option<f32>,
    pub first_rot_hours: Option<f32>,
    pub first_rot_pos: Option<Vec3>,
    pub center_pos: Vec3,
}

impl GameWorld {
    //整块田通过归属检查后才登记清障。手动安排的清除和收起仍由原指令管理。
    pub(crate) fn prepare_farm_clearance(&mut self, owner: u8, min: IVec3, max: IVec3) -> Option<u32> {
        let mut blocked = Vec::new();
        for (i, node) in self.harvest_nodes.iter().enumerate() {
            let (lo, hi) = node.occupied_bounds();
            if !lo.cmple(max).all() || !hi.cmpgt(min).all() { continue; }
            if !node.can_clear(owner) { return None; }
            if !node.clear_permanently && !node.uproot {
                blocked.push((i, node.harvest_owner.is_some()));
            }
        }
        let zone = self.alloc_entity_id();
        for (i, resume) in blocked {
            self.mark_for_clearing(i, owner);
            self.harvest_nodes[i].plan = Some(HarvestPlan::Farm { zone, resume });
        }
        Some(zone)
    }

    //撤田仅撤回依赖这块田的清障，正在赶路的居民也立即释放预约。
    pub(crate) fn release_farm_clearance(&mut self, zone: u32) {
        let marked: Vec<_> = self.harvest_index.marked_indices().filter_map(|i| {
            let HarvestPlan::Farm { zone: id, resume } = self.harvest_nodes[i].plan? else { return None };
            (id == zone).then_some((i, resume))
        }).collect();
        for (i, resume) in marked {
            let node = &mut self.harvest_nodes[i];
            node.plan = None;
            let worker = node.reserved_by;
            node.clear_permanently = false;
            if !resume { self.harvest_index.set_marked(node, None); }
            if let Some(id) = worker && let Some(ci) = self.citizens.index_of(id) {
                if resume { self.interrupt_disabled_work(ci); }
                else { crate::scheduler::interrupt_citizen_task(self, ci, false); }
            }
        }
    }

    //处理本城改种、休耕和撤田，拒绝时保留之前的选择和派工。
    pub(crate) fn configure_farm(&mut self, owner: u8, id: u32, key: Option<&str>, delete: bool)
        -> Result<(), FarmChangeError>
    {
        let Some(idx) = self.farm_zones.iter().position(|z| z.id == id && z.owner == owner) else {
            return Err(FarmChangeError::MissingField);
        };
        if delete {
            self.remove_farm_zone(id);
            return Ok(());
        }
        let crop = match key {
            Some(key) => Some(self.crops.find(key).ok_or(FarmChangeError::MissingCrop)?),
            None => None,
        };
        self.set_field_choice(idx, crop)
    }

    //关闭自动采收仅保留当前品种，换种或休耕后仍会清理上一茬。
    pub(crate) fn set_farm_harvest(&mut self, owner: u8, id: u32, enabled: bool) {
        let Some(idx) = self.farm_zones.iter().position(|z| z.id == id && z.owner == owner) else { return };
        if !self.farm_zones[idx].can_toggle_harvest(self) { return; }
        self.farm_zones[idx].harvest_disabled = !enabled;
        self.farm_requests[owner as usize] = true;
    }

    //稀疏种植的空隙仍属于整块农田，读档和联机同步都从区域边界恢复占用。
    pub(crate) fn rebuild_farm_lookup(&mut self) {
        self.farm_lookup.clear();
        for zone in &self.farm_zones {
            for z in 0..zone.size_xz.y {
                for x in 0..zone.size_xz.x {
                    let cell = IVec3::new(zone.origin_xz.x + x, zone.y, zone.origin_xz.y + z);
                    self.farm_lookup.insert(cell, zone.id);
                }
            }
        }
    }

    //按布局限制收窄画框，画框预览和房主创建使用相同的边界。
    pub fn farm_layout_endpoint(&self, start: IVec3, end: IVec2, layout: u8, rotated: bool) -> Option<IVec2> {
        let underground = self.farm_cell(start)?;
        let shape = self.crops.layouts.get(layout as usize).filter(|_| !underground);
        if layout != 0 && shape.is_none() { return None; }
        let max = if underground { i32::from(self.crops.underfarm.as_ref()?.max_side) }
            else { shape.map_or(11, |s| i32::from(s.size.max)) };
        let a = IVec2::new(start.x, start.z);
        let span = IVec2::splat(max - 1);
        Self::fitted_endpoint(a, end.clamp(a - span, a + span), |x, z| {
            self.farm_cell(IVec3::new(x, start.y, z)) == Some(underground)
        }, |width, depth| {
            if let Some(s) = shape { s.snap(width, depth, rotated) } else { Some((width, depth)) }
        })
    }

    //农田和堆场都按首格所在平面扩张，遇障碍时保留离拖动终点最近的完整矩形。
    pub(crate) fn designation_endpoint(start: IVec2, end: IVec2, valid: impl Fn(i32, i32) -> bool) -> Option<IVec2> {
        Self::fitted_endpoint(start, end, valid, |w, d| Some((w, d)))
    }

    //逐行缩小宽度，只比较满足尺寸约束的候选矩形。
    fn fitted_endpoint(start: IVec2, end: IVec2, valid: impl Fn(i32, i32) -> bool,
        fit: impl Fn(i32, i32) -> Option<(i32, i32)>) -> Option<IVec2> {
        let step = (end - start).signum();
        let span = (end - start).abs();
        let mut width = span.x + 1;
        let mut closest = None;
        let mut distance = i32::MAX;
        for dz in 0..=span.y {
            let z = start.y + step.y * dz;
            for dx in 0..width {
                if !valid(start.x + step.x * dx, z) {
                    width = dx;
                    break;
                }
            }
            if width == 0 { break; }
            let Some((w, d)) = fit(width, dz + 1) else { continue };
            let candidate = start + step * IVec2::new(w - 1, d - 1);
            let score = (candidate - end).length_squared();
            if score < distance {
                distance = score;
                closest = Some(candidate);
            }
        }
        closest
    }
}

//划田时按递增的区域编号整块追加，撤田只移除整块，续作和面板都只查当前田的地块。
pub(crate) fn plot_indices(plots: &[FarmPlotCell], zone_id: u32) -> std::ops::Range<usize> {
    let first = plots.partition_point(|p| p.zone_id < zone_id);
    let len = plots[first..].partition_point(|p| p.zone_id == zone_id);
    first..first + len
}

//选中农田时在同一次遍历中收集生长和阻塞情况。
fn collect_stats(plots: &[FarmPlotCell], zone_id: u32, mut inspect: impl FnMut(&FarmPlotCell, &mut FarmZoneStats)) -> FarmZoneStats {
    let mut stats = FarmZoneStats::default();
    let mut sum = Vec3::ZERO;
    for plot in &plots[plot_indices(plots, zone_id)] {
        stats.total_cells += 1;
        stats.reserved_cells += usize::from(plot.reserved_by.is_some());
        if matches!(plot.state, FarmPlotState::Growing { .. } | FarmPlotState::Mature { .. } | FarmPlotState::Renewing { .. }) {
            stats.pollinated_cells += usize::from(plot.pollinated);
        }
        inspect(plot, &mut stats);
        sum += plot.world_center();
        if !plot.is_furrow {
            stats.plantable_total += 1;
        }
        match plot.state {
            FarmPlotState::Untilled => {}
            FarmPlotState::TilledFurrow | FarmPlotState::TilledEmpty => {
                stats.tilled_cells += 1;
            }
            FarmPlotState::Growing { .. } => {
                stats.tilled_cells += 1;
                stats.growing_cells += 1;
            }
            FarmPlotState::Renewing { timer, .. } => {
                stats.tilled_cells += 1;
                stats.growing_cells += 1;
                stats.renewing_cells += 1;
                stats.dormant_cells += usize::from(timer.is_none());
            }
            FarmPlotState::Mature { .. } => {
                stats.tilled_cells += 1;
                stats.mature_cells += 1;
                stats.giant_cells += usize::from(plot.giant_scale != 1.0);
            }
            FarmPlotState::Withered { .. } => {
                stats.tilled_cells += 1;
                stats.withered_cells += 1;
            }
        }
    }
    if stats.total_cells > 0 {
        stats.center_pos = sum / stats.total_cells as f32;
    }
    stats
}
