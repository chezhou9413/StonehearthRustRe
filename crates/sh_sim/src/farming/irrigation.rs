use sh_assets::i18n::ExpectText as _;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use glam::{IVec2, IVec3};
use sh_assets::{defs::CropId, native::Point, water::Catalog};
use super::{FarmPlotState, FarmZone, GameWorld, plot_indices};
use crate::{hydrology::stored_mass, SimEvent};

//水量按离田界的距离累计。换种期间，旧株仍可使用原作物的观测半径。
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FieldWater {
    pub volume: [u32; 9],
    pub flooded: u32,
    pub modifiers: BTreeMap<String, u16>,
}

impl FieldWater {
    //多个包的局部倍率按命名空间稳定叠乘，限制总倍率避免浮点溢出。
    pub fn factor(&self, catalog: &Catalog, crop: Option<CropId>) -> f32 {
        let mut rate = crop.and_then(|id| catalog.crops.get(&id)).map_or(1.0, |rule| {
            let permille = if self.flooded > 0 { rule.flooded }
                else if self.volume[rule.radius as usize] >= rule.minimum { rule.irrigated }
                else { rule.dry };
            f32::from(permille) / 1000.0
        });
        for &v in self.modifiers.values() { rate = (rate * f32::from(v) / 1000.0).clamp(0.001, 10.0); }
        rate
    }
}

//只索引田边八格和作物、土层两层高度。按区块标记受影响的田，水文步结束时统一结算。
#[derive(Default)]
pub(crate) struct IrrigationIndex {
    layout: Option<u64>,
    by_chunk: HashMap<IVec3, Vec<(usize, IVec3, IVec3)>>,
    dirty: BTreeSet<usize>,
}

impl IrrigationIndex {
    //水位多次变化也只安排一次检查。
    pub(crate) fn changed(&mut self, cell: IVec3) {
        if self.by_chunk.is_empty() { return; }
        if let Some(zones) = self.by_chunk.get(&(cell >> 4)) {
            for &(i, lo, hi) in zones {
                if cell.cmpge(lo).all() && cell.cmple(hi).all() { self.dirty.insert(i); }
            }
        }
    }

    //仅在增删田块时重建，移除田块也会清理其待处理记录。
    fn refresh(&mut self, revision: u64, zones: &[FarmZone]) {
        if self.layout == Some(revision) { return; }
        self.layout = Some(revision);
        self.by_chunk.clear();
        self.dirty.clear();
        for (i, z) in zones.iter().enumerate() {
            self.dirty.insert(i);
            let a = z.origin_xz - IVec2::splat(8);
            let b = z.origin_xz + z.size_xz + IVec2::splat(7);
            let lo = IVec3::new(a.x, z.y - 1, a.y);
            let hi = IVec3::new(b.x, z.y, b.y);
            let min: IVec2 = a >> 4;
            let max: IVec2 = b >> 4;
            for y in ((z.y - 1) >> 4)..=(z.y >> 4) {
                for x in min.x..=max.x {
                    for k in min.y..=max.y {
                        self.by_chunk.entry(IVec3::new(x, y, k)).or_default().push((i, lo, hi));
                    }
                }
            }
        }
    }
}

impl GameWorld {
    //成熟后的腐坏计时不受灌溉影响。
    pub(super) fn plot_rate(&self, index: usize) -> f32 {
        let plot = &self.farm_plots[index];
        match plot.state {
            FarmPlotState::Growing { crop, .. } => self.farm_rate(plot.zone_id, crop),
            _ => 1.0,
        }
    }

    //田格只保存区域编号，按序查找对应的生长修正。
    pub(super) fn farm_rate(&self, zone: u32, crop: CropId) -> f32 {
        let i = self.farm_zones.binary_search_by_key(&zone, |z| z.id).expect_text("sim.farming.field_must_belong_existing_fields");
        self.farm_zones[i].water.factor(&self.resources.water, Some(crop))
    }

    //水面或土层的水量按方形环带求和；田内只要作物层进水就计为淹水。
    fn measure_field(&self, zone: &FarmZone) -> ([u32; 9], u32) {
        let mut volumes = [0; 9];
        let mut flooded = 0;
        let lo = zone.origin_xz;
        let hi = lo + zone.size_xz - IVec2::ONE;
        for z in lo.y - 8..=hi.y + 8 {
            for x in lo.x - 8..=hi.x + 8 {
                let distance = (lo.x - x).max(x - hi.x).max(lo.y - z).max(z - hi.y).max(0) as usize;
                let p = IVec3::new(x, zone.y, z);
                let top = stored_mass(self, p);
                if top > 0 && distance == 0 { flooded += 1; }
                volumes[distance] += u32::from(top) + u32::from(stored_mass(self, p - IVec3::Y));
            }
        }
        for i in 1..volumes.len() { volumes[i] += volumes[i - 1]; }
        (volumes, flooded)
    }

    //一次水文步合并水闸、泵、地形和自然流动产生的变化。
    pub(crate) fn refresh_irrigation(&mut self) {
        let subscribed = !self.resources.native.hooks(Point::FarmWaterChanged).is_empty();
        if !subscribed && self.resources.water.crops.is_empty() { return; }
        let state = &mut self.water_work.irrigation;
        state.refresh(self.spatial.layout.plots, &self.farm_zones);
        while let Some(i) = self.water_work.irrigation.dirty.pop_first() {
            let z = &self.farm_zones[i];
            let (volume, flooded) = self.measure_field(z);
            if z.water.volume == volume && z.water.flooded == flooded { continue; }
            if subscribed {
                let pos = IVec3::new(z.origin_xz.x, z.y, z.origin_xz.y).as_vec3();
                self.events.push(SimEvent::FarmWaterChanged { owner: z.owner, zone: z.id, pos, volume: volume[8], flooded });
            }
            let mut next = z.water.clone();
            next.volume = volume;
            next.flooded = flooded;
            self.replace_environment(i, next);
        }
    }

    //每个包只能设置自己的修正系数，恢复到一倍即移除。
    pub fn set_farm_modifier(&mut self, owner: u8, zone: u32, ns: String, rate: u16) {
        let Some(i) = self.farm_zones.iter().position(|z| z.id == zone && z.owner == owner) else { return };
        let mut next = self.farm_zones[i].water.clone();
        if rate == 1000 { next.modifiers.remove(&ns); } else { next.modifiers.insert(ns, rate); }
        if next != self.farm_zones[i].water { self.replace_environment(i, next); }
    }

    //按田重算剩余时长并同步到期队列，避免未受影响的田块反复重排。
    fn replace_environment(&mut self, i: usize, next: FieldWater) {
        let z = &mut self.farm_zones[i];
        for index in plot_indices(&self.farm_plots, z.id) {
            let plot = &mut self.farm_plots[index];
            let old = plot.state;
            let (FarmPlotState::Growing { crop, timer, .. }
                | FarmPlotState::Renewing { crop, timer: Some(timer) }) = &mut plot.state else { continue };
            let previous = z.water.factor(&self.resources.water, Some(*crop));
            let rate = next.factor(&self.resources.water, Some(*crop));
            if rate != previous {
                timer.adjust_rate(self.tick_count, previous, rate);
                self.crop_growth.replace(index, old, plot.state);
            }
        }
        z.water = next;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
