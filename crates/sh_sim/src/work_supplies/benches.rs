use super::dispatch::{BenchLoad, bench_goals};
use super::{Destination, WorkshopStock};
use crate::ai::JobCapabilities;
use crate::building::PlacedFurniture;
use crate::crafting::workshop_matches;
use crate::nav::FailureCooldowns;
use crate::{CitizenTask, GameWorld, JobId, ResolvedRecipe};
use glam::IVec3;
use std::collections::{HashMap, HashSet};

//派工期间记录准备前往的台面，已在使用的设备按家具编号识别。
#[derive(Default)]
pub struct BenchPlan {
    incoming: HashMap<(u8, IVec3), u32>,
    claimed: HashMap<u32, Option<u32>>,
}

//配方查看的工位数量与可直接定位的台面。
#[derive(Default)]
pub struct BenchOverview {
    pub unfueled: usize,
    pub free: usize,
    pub preparing: usize,
    pub busy: usize,
    pub unreachable: usize,
    pub target: Option<(u32, IVec3)>,
    pub worker: Option<u32>,
}

impl BenchOverview {
    //无法到达的工作台单独计数，不计入空闲台面。
    pub fn total(&self) -> usize {
        self.free + self.preparing + self.busy + self.unreachable + self.unfueled
    }
}

impl GameWorld {
    //等效工位和搬迁、拆除条件在派工及预览时一致。
    pub(super) fn workshop_fixtures<'a>(&'a self, owner: u8, uri: &'a str) -> impl Iterator<Item = &'a PlacedFurniture> {
        let cat = self.resources.vanilla.as_ref().map(|v| &v.recipes);
        self.furniture.iter().filter(move |f| f.owner == owner && f.built && !f.should_restock
            && workshop_matches(&f.uri, uri, cat) && !self.fixture_relocating(f.id) && !self.dismantling_fixture(f))
    }

    //普通工作允许等效设备。装填会改变底座本身，必须严格匹配原物品。
    pub fn mod_stations(&self, owner: u8, slot: usize) -> impl Iterator<Item = &PlacedFurniture> {
        let plan = &self.resources.mod_work[slot];
        plan.station.into_iter().flat_map(move |kind| self.workshop_fixtures(owner, &self.resources.get(kind).uri))
            .filter(move |f| plan.load_gizmo.is_none() || self.resources.find(&f.uri) == plan.station)
    }

    //模组与普通工单共用等效工位和操作区。并列时按实体编号排序。
    pub(crate) fn mod_station(&self, owner: u8, slot: usize, start: IVec3, pending: &[u32], target: Option<u32>) -> Result<u32, crate::WorkIssue> {
        use crate::WorkIssue;
        let plan = BenchPlan::collect(self);
        let mut failure = WorkIssue::NoStation;
        let mut best = None;
        for f in self.mod_stations(owner, slot) {
            if target.is_some_and(|id| id != f.id) { continue; }
            //未指定具体底座时只为耗尽的同型号机关补货，避免擅自消耗其他种类的弹药。
            if target.is_none() && let Some(load) = self.resources.mod_work[slot].load_gizmo
                && f.last_load != Some(load) { continue; }
            if matches!(failure, WorkIssue::NoStation) { failure = WorkIssue::Blocked; }
            let rank = ((f.cell - start).length_squared(), f.id);
            if best.is_some_and(|old| old <= rank) || self.bench_cooling(f.id)
                || !self.topology.any_connected(start, &bench_goals(self, f, None).0) { continue; }
            if plan.load(f) != BenchLoad::Free || pending.contains(&f.id) || f.occupant_citizen.is_some() {
                if !matches!(failure, WorkIssue::MissingFuel) { failure = WorkIssue::Busy; }
                continue;
            }
            if !f.has_fuel(&self.resources) {
                failure = WorkIssue::MissingFuel;
                continue;
            }
            best = Some(rank);
        }
        best.map(|(_, id)| id).ok_or(failure)
    }

    //寻路失败后的短暂冷却也会影响下一批取料。
    pub(super) fn bench_cooling(&self, id: u32) -> bool {
        self.cooldowns.is_cooling(FailureCooldowns::pack_id(11, id), self.tick_count)
    }

    //批次上限只计已安装的设备，无需逐台查订单或寻路。
    pub fn workshop_count(&self, owner: u8, uri: &str) -> usize {
        self.workshop_fixtures(owner, uri).count()
    }
}

impl WorkshopStock {
    //同一帧的订单、工匠和配方详情共用一次统计。
    pub fn bench_plan(&self, world: &GameWorld) -> &BenchPlan {
        self.benches.get_or_init(|| BenchPlan::collect(world))
    }
}

impl BenchPlan {
    //只记录确实需要设备的批次，徒手制作的临时位置不占工作台。
    pub fn collect(world: &GameWorld) -> Self {
        let mut plan = Self::default();
        let mut gathering = HashMap::new();
        for job in JobId::crafters(&world.resources) {
            for order in &world.workshops[job.index()].orders {
                if let Some(id) = order.bench_id {
                    if order.assigned_to.is_some() || order.on_bench() {
                        plan.claimed.insert(id, order.assigned_to);
                    }
                } else if let Some(worker) = order.assigned_to && !order.on_bench()
                    && world.workshop_recipe(order.owner, job, &order.recipe_id).is_some_and(|r| r.workshop_uri.is_some())
                {
                    gathering.insert(worker, order.id);
                }
            }
        }
        if gathering.is_empty() { return plan; }
        for c in &world.citizens {
            let (id, pos) = match c.task {
                CitizenTask::CraftWork { order_id, workbench_pos, .. } => (order_id, workbench_pos),
                CitizenTask::CraftHandling(action) => {
                    let Some(pos) = action.gathering_for() else { continue };
                    (action.order_id, pos)
                }
                CitizenTask::WorkSupply(trip) => match trip.destination {
                    Destination::Workshop { order, bench, .. } => (order, bench),
                    _ => continue,
                },
                _ => continue,
            };
            if gathering.get(&c.id) == Some(&id) { plan.expect(c.owner, pos.floor().as_ivec3(), c.id); }
        }
        plan
    }

    //同一轮派工锁定原料后，后续工匠立刻看到这张台子已有备料人选。
    pub(super) fn expect(&mut self, owner: u8, cell: IVec3, worker: u32) {
        self.incoming.insert((owner, cell), worker);
    }

    //正式占用优先于途中的取料意向。
    pub(super) fn load(&self, f: &PlacedFurniture) -> BenchLoad {
        if f.reserved_by.is_some() || self.claimed.contains_key(&f.id) { BenchLoad::Busy }
        else if self.incoming.contains_key(&(f.owner, f.pos.floor().as_ivec3())) { BenchLoad::Expected }
        else { BenchLoad::Free }
    }

    //只对已有合格工匠的配方判断通路。没有合格工匠时仍可定位已放置的设备。
    pub fn overview(&self, world: &GameWorld, owner: u8, recipe: &ResolvedRecipe) -> BenchOverview {
        let mut result = BenchOverview::default();
        let Some(uri) = recipe.workshop_uri.as_deref() else { return result };
        let mut regions = HashSet::new();
        let mut staffed = false;
        for (i, c) in world.citizens.iter().enumerate() {
            if c.owner != owner || c.job != recipe.job || c.job_level < recipe.min_level || c.is_incapacitated()
                || !JobCapabilities::for_citizen(world, c).craft { continue; }
            staffed = true;
            if let Some(start) = world.departure_cell(i) {
                let region = world.topology.region_of(start);
                if region != 0 { regions.insert(region); }
            }
        }
        let mut rank = None;
        for f in world.workshop_fixtures(owner, uri) {
            let load = self.load(f);
            let blocked = world.bench_cooling(f.id) || staffed && !bench_goals(world, f, None).0.iter()
                .any(|&p| regions.contains(&world.topology.region_of(p)));
            let dry = !f.has_fuel(&world.resources);
            match (blocked, load) {
                (true, _) => result.unreachable += 1,
                (_, BenchLoad::Free) if dry => result.unfueled += 1,
                (_, BenchLoad::Free) => result.free += 1,
                (_, BenchLoad::Expected) => result.preparing += 1,
                (_, BenchLoad::Busy) => result.busy += 1,
            }
            let score = (blocked, dry, load, f.id);
            if rank.is_some_and(|best| best <= score) { continue; }
            rank = Some(score);
            result.target = Some((f.id, f.cell));
            result.worker = match load {
                BenchLoad::Expected => self.incoming.get(&(owner, f.pos.floor().as_ivec3())).copied(),
                BenchLoad::Busy => f.reserved_by.or_else(|| self.claimed.get(&f.id).copied().flatten()),
                BenchLoad::Free => None,
            };
        }
        result
    }
}
