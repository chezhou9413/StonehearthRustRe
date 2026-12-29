use sh_assets::i18n as lang;
use super::{Source, WorkshopStock, dispatch::{BenchLoad, workbench}, source::Offer};
use crate::{Citizen, CraftOrder, CraftOrderMode, GameWorld, ResolvedRecipe};
use crate::ai::JobCapabilities;
use glam::IVec3;

//缺少的原料与被挡住的候选品种可以不同，多行配方会互相让料。
pub(super) struct Shortage {
    pub(super) row: usize,
    pub(super) shortage: u32,
    pub(super) offer: Option<Offer>,
}

impl Shortage {
    //只有界面需要展示名称，派工和实际领料只检查能否完成。
    fn issue(self, world: &GameWorld, rec: &ResolvedRecipe) -> Option<PickupIssue> {
        let offer = self.offer?;
        let label = rec.ingredients[self.row].label.clone();
        let name = &world.resources.get(offer.kind).display_name;
        let source = match offer.source {
            Source::Ground(_) => name.clone(),
            Source::Container(..) => lang::trf("sim.work_supplies.storage_cabinet", &[format_args!("{name}")]),
        };
        Some(PickupIssue { label, source, cell: offer.cell, target: offer.source.target(), shortage: self.shortage })
    }
}

//保留实物或箱柜编号，避免同格堆货时选错目标。
#[derive(Clone, Copy)]
pub enum PickupTarget {
    Ground(u32),
    Container(u32),
}

impl Source {
    //工坊、牧场和医护都按实际货源定位。
    pub(crate) fn target(self) -> PickupTarget {
        match self {
            Self::Ground(id) => PickupTarget::Ground(id),
            Self::Container(id, _) => PickupTarget::Container(id),
        }
    }
}

//工单与配方页面共用的断路提示，地图只定位一处实际可补料的位置。
pub struct PickupIssue {
    pub label: String,
    pub source: String,
    pub cell: IVec3,
    pub target: PickupTarget,
    pub shortage: u32,
}

//区分缺少能工作的人、工位受阻、工位缺燃料和整批原料分散在不同区域。
pub(super) enum Access {
    NoWorker,
    NoBench,
    NoFuel,
    NoSupply,
    Blocked(Shortage),
    Preparing,
    Busy,
    Ready,
}

//配方页按工匠分别说明新开一批时的限制，不占用物品或工位。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CraftReadiness {
    Ready,
    Preparing,
    Busy,
    NoSupply,
    NoBench,
    NoFuel,
    Disabled,
    Incapacitated,
    UnderLevel,
    OtherCategory,
    Borrowed,
    Departing,
}

impl WorkshopStock {
    //只在查看工匠时检查可达性，同一连通区复用整批试配结果。
    pub fn craft_workers<'a>(&self, world: &'a GameWorld, rec: &ResolvedRecipe) -> Vec<(&'a Citizen, CraftReadiness)> {
        use CraftReadiness::*;
        let mut areas = std::collections::HashMap::new();
        let mut workers = Vec::new();
        for (i, c) in world.citizens.iter().enumerate() {
            if c.owner != self.owner || c.job != rec.job || c.golem.is_some() { continue; }
            let state = if world.on_expedition(c) { Departing }
                else if c.working_for.is_some() { Borrowed }
                else if c.job_level < rec.min_level { UnderLevel }
                else if c.is_incapacitated() { Incapacitated }
                else if !rec.accepts_worker(world, c) { OtherCategory }
                else if !JobCapabilities::for_citizen(world, c).craft { Disabled }
                else if let Some(start) = world.departure_cell(i)
                    && let region = world.topology.region_of(start) && region != 0 {
                    *areas.entry(region).or_insert_with(|| match world.area_access(self.owner, rec, None, Some(self), start) {
                        Access::Ready => Ready,
                        Access::Preparing => Preparing,
                        Access::Busy => Busy,
                        Access::NoSupply | Access::Blocked(_) => NoSupply,
                        Access::NoFuel => NoFuel,
                        _ => NoBench,
                    })
                } else { NoBench };
            workers.push((c, state));
        }
        workers.sort_by_key(|(c, state)| (*state, c.job_level, c.id));
        workers
    }
}

impl GameWorld {
    //工单交接和新配方预览都使用实际派工的工位、替代原料及可达货位。
    fn area_access(&self, owner: u8, rec: &ResolvedRecipe, order: Option<&CraftOrder>,
                   stock: Option<&WorkshopStock>, start: IVec3) -> Access {
        let plan = stock.filter(|_| rec.workshop_uri.is_some() && order.and_then(CraftOrder::station).is_none())
            .map(|s| s.bench_plan(self));
        let (bench, dry_reachable) = workbench(self, owner, order, rec, start, plan, None);
        let Some(bench) = bench else { return if dry_reachable { Access::NoFuel } else { Access::NoBench }; };
        match bench.load {
            BenchLoad::Expected => return Access::Preparing,
            BenchLoad::Busy => return Access::Busy,
            BenchLoad::Free => {}
        }
        if self.waive_materials(owner, order) { return Access::Ready; }
        let Some(stock) = stock else { return Access::Ready };
        match self.local_inputs(stock, start, rec, order) {
            Ok(_) => Access::Ready,
            Err(lack) if lack.offer.is_some() => Access::Blocked(lack),
            Err(_) => Access::NoSupply,
        }
    }

    //同一连通区的工匠共享货位和设备。已备齐或只等收货时无需清点库存。
    pub(super) fn craft_access(&self, owner: u8, rec: &ResolvedRecipe, order: Option<&CraftOrder>,
        stock: Option<&WorkshopStock>) -> Access {
        let collecting = order.is_some_and(|o| !o.products.is_empty());
        let mut regions = Vec::new();
        let mut result = Access::NoWorker;
        for (i, c) in self.citizens.iter().enumerate() {
            if c.owner != owner || c.job != rec.job || !rec.accepts_worker(self, c) || (!collecting && c.job_level < rec.min_level)
                || c.is_incapacitated() || !JobCapabilities::for_citizen(self, c).craft { continue; }
            if matches!(result, Access::NoWorker) { result = Access::NoBench; }
            let Some(start) = self.departure_cell(i) else { continue; };
            let region = self.topology.region_of(start);
            if region == 0 || regions.contains(&region) { continue; }
            regions.push(region);
            match self.area_access(owner, rec, order, stock.filter(|_| !collecting), start) {
                Access::Ready => return Access::Ready,
                //有空台时优先提示缺少的原料，只有所有可达台面都有人时才提示等待。
                Access::Preparing if matches!(result, Access::NoBench | Access::NoFuel | Access::Busy) => result = Access::Preparing,
                Access::Busy if matches!(result, Access::NoBench | Access::NoFuel) => result = Access::Busy,
                Access::NoFuel if matches!(result, Access::NoBench) => result = Access::NoFuel,
                Access::NoBench | Access::NoFuel | Access::Preparing | Access::Busy => {}
                found if !matches!(result, Access::Blocked(_)) => result = found,
                _ => {}
            }
        }
        result
    }

    //未下单的配方也可查看取货位置。库存本身不够时仍优先提供采集与上游制作入口。
    pub fn workshop_pickup_issue(&self, rec: &ResolvedRecipe, order: Option<&CraftOrder>,
                                 stock: &WorkshopStock) -> Option<PickupIssue> {
        if let Some(o) = order {
            if !o.products.is_empty() || o.fulfilled() || o.unattended_period().is_some() || o.has_expired_items(self.tick_count)
                || o.paused && !o.on_bench() && o.assigned_to.is_none()
                || o.assigned_to.is_some() && o.ingredient_wait.is_none() { return None; }
            if !o.on_bench() && let CraftOrderMode::Maintain(n) = o.mode
                && stock.output(self, rec).additional_batches(rec, n) == 0 { return None; }
        }
        if self.ingredient_shortages(stock.owner, &rec.ingredients, order, &stock.totals).iter().any(|&n| n > 0) {
            return None;
        }
        match self.craft_access(stock.owner, rec, order, Some(stock)) {
            Access::Blocked(lack) => lack.issue(self, rec),
            _ => None,
        }
    }
}
