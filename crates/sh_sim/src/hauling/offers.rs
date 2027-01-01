use super::{Destination, OpenContainer, OpenStockpile, decode_container_idx, is_container_slot,
    open_containers, open_stockpiles, restock_source};
use crate::entity::{CitizenTask, HaulSource, HaulStop};
use crate::pathfinder::FastMap;
use crate::scheduler::adjacent_or_self_cells;
use crate::{GameWorld, ResourceId};
use glam::IVec3;

mod ranking;
mod target;
use ranking::{PickupGrid, Ranking};

//一轮派工使用同一份实物余量，其他工种取料后仅重查受影响的城镇。
#[derive(Default)]
struct BoxStock {
    units: FastMap<HaulSource, usize>,
    dirty: bool,
}

//一次派工可预约的货源。
struct Pickup {
    source: HaulSource,
    index: usize,
    owner: u8,
    kind: ResourceId,
    cell: IVec3,
    accepts_input: bool,
    destination: Destination,
    rating: f32,
    stands: std::cell::OnceCell<Vec<IVec3>>,
}

impl Pickup {
    //同一轮派工中可能已有他人订走这件物资。
    fn available(&self, world: &GameWorld, stock: &FastMap<u8, BoxStock>) -> usize {
        match self.source {
            HaulSource::Ground(id) => usize::from(world.dropped_items.get(self.index)
                .is_some_and(|it| it.id == id && it.reserved_by.is_none())),
            HaulSource::Deployed { id, .. } => usize::from(world.furniture.get(self.index)
                .is_some_and(|f| f.id == id && f.should_restock && f.reserved_by.is_none())),
            key => stock[&self.owner].units.get(&key).copied().unwrap_or(0),
        }
    }

    //从箱柜外沿或散货旁取件，货源和目的地都要与工人连通。
    fn goals<'a>(&'a self, world: &'a GameWorld, region: u32) -> impl Iterator<Item = IVec3> + 'a {
        self.stands.get_or_init(|| match self.source {
            HaulSource::Ground(_) => adjacent_or_self_cells(&world.terrain, self.cell),
            HaulSource::Box { .. } | HaulSource::Deployed { .. } => world.installation_stands(&world.furniture[self.index]),
        }).iter().copied().filter(move |&p| world.topology.region_of(p) == region)
    }
}

//一批工人共享候选货物与空间索引，实际预约按工人所在连通区计算。
#[derive(Default)]
pub(crate) struct HaulOffers {
    zones: Vec<OpenStockpile>,
    containers: Vec<OpenContainer>,
    pickups: Vec<Pickup>,
    grid: PickupGrid,
    distance_sq: f32,
    //每座城普通仓、输入箱尚可分配的货位上限。
    slots: Vec<[usize; 2]>,
    boxes: FastMap<u8, BoxStock>,
    source_cabinets: Vec<bool>,
    //本轮工人共享最近货位和各货位的交接连通域，预约变化按命中时的状态复核。
    destinations: FastMap<(usize, u32, bool), Option<(usize, f32)>>,
    regions: Vec<std::cell::OnceCell<[u32; 5]>>,
    ranking: Ranking,
}

//评分期间不占用物资和货位，确定本次派工后才整趟预约。
pub(crate) struct HaulPlan {
    main: usize,
    slot_idx: usize,
    goals: Vec<IVec3>,
    extras: Vec<(usize, usize)>,
    pub rating: f32,
}

//按最多可带回的轻货数量归一化顺路取件评分。
fn extra_fraction(selected: usize, max_extra: usize) -> f32 {
    (selected as f64 / (max_extra as f64 + 1.0)) as f32
}

impl HaulOffers {
    //统计本城已入公共仓库的件数，收起命令按独立评分参与派工。
    pub(crate) fn new(world: &GameWorld) -> Self {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::new"));
        let closed = world.unavailable_cabinets();
        let containers = open_containers(world, &closed);
        //仓库满载或仅剩工地封住的格子时，无需反复统计全城散货和箱内库存。
        let receiving = world.receiving_slots();
        if containers.is_empty() && !receiving.contains(&true) {
            return Self::default();
        }
        let mut slots = vec![[0; 2]; world.towns.len()];
        for c in &containers {
            slots[c.owner as usize][c.is_input_bin as usize] += world.furniture[c.furn_idx].storage.as_ref().unwrap().free_slots();
        }
        let mut input_filters: Vec<Vec<Option<Destination>>> = slots.iter().map(|free| {
            if free[1] == 0 { Vec::new() } else { vec![None; world.resources.len()] }
        }).collect();
        let mut best_destination = |owner: u8, kind: ResourceId| {
            let filters = &mut input_filters[owner as usize];
            if filters.is_empty() { return Destination::Storage; }
            *filters[usize::from(kind.0)].get_or_insert_with(|| {
                let mut best = Destination::Storage;
                for c in containers.iter().filter(|c| c.owner == owner && c.is_input_bin) {
                    let st = world.furniture[c.furn_idx].storage.as_ref().unwrap();
                    if !st.accepts(kind, &world.resources) { continue; }
                    best = Destination::of(st);
                    if best == Destination::Fuel { break; }
                }
                best
            })
        };
        let constants = world.resources.vanilla.as_ref().map(|v| &v.constants);
        let (novel, plenty, length) = constants.map_or((0, 50, 1000.0), |c|
            (c.restock_novel_max, c.restock_plentiful_min, c.restock_path_length));
        let rules = world.resources.hauling;
        //仓内按组计数，只有能补充输入箱的品种才逐件检查预约。
        let mut stored: Vec<Vec<u32>> = Vec::new();
        let mut add = |owner: u8, kind: ResourceId, units: u32| {
            let owner = usize::from(owner);
            if owner >= stored.len() { stored.resize_with(owner + 1, Vec::new); }
            let counts = &mut stored[owner];
            if counts.is_empty() { counts.resize(world.resources.len(), 0); }
            let n = &mut counts[usize::from(kind.0)];
            *n = n.saturating_add(units);
        };
        let mut loose = vec![0u8; world.stockpile_slots.len()];
        let cargo = world.ground_cargo();
        let mut ground = Vec::with_capacity(cargo.loose.len());
        for &index in &cargo.loose {
            let item = &world.dropped_items[index];
            if let Some(&slot) = world.stockpile_lookup.get(&item.cell) {
                loose[slot] = loose[slot].saturating_add(1);
            }
            if cargo.can_haul_loose(world, index) && !item.food.expired(world.tick_count)
                && let Some(owner) = world.haul_owner(item) {
                ground.push((index, owner, false));
            }
        }
        let loose_len = ground.len();
        for (&(zone, kind), entries) in &cargo.stored {
            let owner = world.drop_owner(&world.dropped_items[*entries.first().unwrap()]).unwrap();
            add(owner, kind, entries.len() as u32);
            let input_only = world.stockpile_accepts(zone, kind);
            if input_only && best_destination(owner, kind) == Destination::Storage { continue; }
            for &index in entries {
                let item = &world.dropped_items[index];
                if item.reserved_by.is_none() && item.haul_retry_at <= world.sim_time && !item.food.expired(world.tick_count) {
                    ground.push((index, owner, input_only));
                }
            }
        }
        //散货和补货同分时保留物品数组的原有顺序。
        if ground.len() != loose_len { ground.sort_unstable_by_key(|&(i, ..)| i); }
        let zones = open_stockpiles(world, &loose, &receiving);
        if zones.is_empty() && containers.is_empty() { return Self::default(); }
        //统计库存时顺便排除整城没有可搬箱货的情况，免去对工单和居民预约的复核。
        let mut box_sources = [false; crate::MAX_TOWNS];
        let mut public = vec![false; world.furniture.len()];
        let mut source_cabinets = vec![false; world.furniture.len()];
        for (idx, f) in world.furniture.iter().enumerate() {
            let Some(st) = f.storage.as_ref().filter(|_| f.built) else { continue; };
            public[idx] = world.public_cabinet(f);
            let owner = f.owner as usize;
            if !public[idx] && !st.is_output_box { continue; }
            let mut source = st.is_output_box && !st.items.is_empty();
            for it in &st.items {
                let kind = it.resource_id();
                if public[idx] { add(f.owner, kind, u32::from(it.stacks_left)); }
                if !source && let Some(dest) = restock_source(public[idx], st, st.accepts(kind, &world.resources))
                    && dest <= best_destination(f.owner, kind) { source = true; }
            }
            source_cabinets[idx] = source && !closed.contains(&f.id);
            box_sources[owner] |= source_cabinets[idx];
        }
        let rating = |owner: u8, kind: ResourceId, loot| {
            let n = stored.get(usize::from(owner)).and_then(|v| v.get(usize::from(kind.0))).copied().unwrap_or(0);
            rules.item_score(n, novel, plenty, loot)
        };
        let mut pickups = Vec::with_capacity(ground.len());
        for (index, owner, input_only) in ground {
            let item = &world.dropped_items[index];
            pickups.push(Pickup { stands: Default::default(), source: HaulSource::Ground(item.id), index, owner, kind: item.kind, cell: item.cell,
                accepts_input: best_destination(owner, item.kind) != Destination::Storage,
                destination: if input_only { Destination::Input } else { Destination::Storage },
                rating: rating(owner, item.kind, item.loot_requested_by.is_some()) });
        }
        //收起家具也要先分配货位，同时排除拆除中、宝箱和地形石等无法取走的实体。
        for (index, f) in world.furniture.iter().enumerate() {
            if !f.should_restock || !f.built || f.reserved_by.is_some() || f.occupant_citizen.is_some()
                || f.treasure.is_some() || f.is_patch_stone(&world.resources)
                || world.dismantling_fixture(f) || world.traveler_has_bed(f.id)
                || world.summoner_locked(f.id) { continue; }
            let Some(kind) = f.packed_kind(&world.resources) else { continue; };
            pickups.push(Pickup { stands: Default::default(),
                source: HaulSource::Deployed { id: f.id, kind }, index, owner: f.owner, kind, cell: f.cell,
                accepts_input: best_destination(f.owner, kind) != Destination::Storage,
                destination: Destination::Storage, rating: rules.undeploy_rating,
            });
        }
        let mut boxes = FastMap::<u8, BoxStock>::default();
        for player in &world.players {
            let owner = player.player_id;
            if !box_sources[owner as usize] { continue; }
            for lot in world.box_items_in(owner, None, None, true, Some(&source_cabinets)) {
                if lot.units == 0 && lot.build_voxels == 0 { continue; }
                let f = &world.furniture[lot.furniture];
                let st = f.storage.as_ref().unwrap();
                let Some(destination) = restock_source(public[lot.furniture], st, st.accepts(lot.kind, &world.resources)) else { continue };
                let best = best_destination(owner, lot.kind);
                if destination > best { continue; }
                let source = HaulSource::Box { id: f.id, kind: lot.kind, voxels: lot.build_voxels, quality: lot.quality };
                let units = boxes.entry(owner).or_default().units.entry(source).or_default();
                let first = *units == 0;
                *units += lot.units as usize + usize::from(lot.build_voxels > 0);
                if !first { continue; }
                pickups.push(Pickup { stands: Default::default(), source, index: lot.furniture, owner, kind: lot.kind, cell: f.cell,
                    accepts_input: best != Destination::Storage, destination, rating: rating(owner, lot.kind, false) });
            }
        }
        for zone in &zones { slots[zone.owner as usize][0] += zone.slots.len(); }
        let regions = (0..world.stockpile_slots.len()).map(|_| std::cell::OnceCell::new()).collect();
        let grid = PickupGrid::build(&pickups, rules.pickup_radius, slots.len());
        for (free, eligible) in slots.iter_mut().zip(&grid.eligible) {
            if !eligible[0] { free[0] = 0; }
            if !eligible[1] { free[1] = 0; }
        }
        sh_assets::profile::count("sim.hauling.number_candidate_files_removed", pickups.len());
        Self { zones, containers, pickups, grid, slots, boxes, source_cabinets, distance_sq: length * length,
            regions, ..Self::default() }
    }

    //工坊、治疗、牧场等任务可在两次搬运派单之间占用箱内物资。
    pub(crate) fn invalidate_boxes(&mut self, owner: u8) {
        if let Some(stock) = self.boxes.get_mut(&owner) { stock.dirty = true; }
    }

    //用与领料相同的预约规则重算可搬件数，完整物品和建材余料分别计数。
    fn refresh_boxes(&mut self, world: &GameWorld, owner: u8) {
        let Some(stock) = self.boxes.get_mut(&owner) else { return; };
        if !std::mem::take(&mut stock.dirty) {
            sh_assets::profile::count("sim.hauling.reuse_cargo_container_inventory", 1);
            return;
        }
        sh_assets::profile::count("sim.hauling.inventory_review_moving_containers", 1);
        stock.units.clear();
        for lot in world.box_items_in(owner, None, None, true, Some(&self.source_cabinets)) {
            let units = lot.units as usize + usize::from(lot.build_voxels > 0);
            if units == 0 { continue; }
            let source = HaulSource::Box { id: world.furniture[lot.furniture].id, kind: lot.kind,
                voxels: lot.build_voxels, quality: lot.quality };
            *stock.units.entry(source).or_default() += units;
        }
    }

    //距离超出搜索长度后不再获得近距离加分。
    fn proximity(&self, distance: f32) -> f32 {
        1.0 - (distance / self.distance_sq).min(1.0)
    }

    //先合并物资、整趟效率与居民路程评分，再分别映射到输入箱和普通补货的优先级。
    pub(crate) fn plan(&mut self, world: &GameWorld, i: usize) -> Option<HaulPlan> {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::plan"));
        let rules = world.resources.hauling;
        let worker = &world.citizens[i];
        let (feet, owner) = (worker.cell_pos(), worker.work_player());
        let free = *self.slots.get(owner as usize)?;
        let region = world.topology.region_of(feet);
        if free == [0, 0] || region == 0 { return None; }
        let room = worker.carry_capacity(world).checked_sub(worker.carry_weight(world))?;
        let limit = room.checked_sub(1)?;
        self.refresh_boxes(world, owner);
        let mut ranking = std::mem::take(&mut self.ranking);
        ranking.start(self, world, feet, owner);
        let mut best = None;
        let mut high = -1.0;
        //一名工人评分期间不会预约货位。多件货指向同一空位时，只找一次相邻空位。
        let mut capacity = FastMap::default();
        for input in [true, false] {
            if free[input as usize] == 0 { continue; }
            let [minimum, maximum] = if input { rules.input_priority } else { rules.storage_priority };
            let priority = |s: f32| minimum + (maximum - minimum) * s;
            let max_fill = extra_fraction(limit, limit);
            let mut n = 0;
            while let Some((idx, base)) = ranking.candidate(self, world, feet, n, |base| {
                priority(base + rules.storage_distance_weight + rules.extra_items_weight * max_fill) > high
            }) {
                n += 1;
                let p = &self.pickups[idx];
                if input && !p.accepts_input || !input && p.destination != Destination::Storage { continue; }
                let Some(remaining) = room.checked_sub(world.resources.carry_weight(p.kind)) else { continue };
                //矿坑分层后先排除不可达的货源，免去逐件遍历整座堆场。
                if p.goals(world, region).next().is_none() { continue; }
                let Some((slot, distance)) = self.destination(world, region, idx, input) else { continue; };
                let p = &self.pickups[idx];
                let score = base + rules.storage_distance_weight * self.proximity(distance);
                if priority(score + rules.extra_items_weight * max_fill) <= high { continue; }
                let slots = if remaining == 0 { &[][..] } else {
                    let slots = capacity.entry(slot).or_insert_with(|| self.extra_slots(world, slot, feet, limit));
                    &slots[..slots.len().min(remaining)]
                };
                if priority(score + rules.extra_items_weight * extra_fraction(slots.len(), limit)) <= high { continue; }
                let extras = if slots.is_empty() { Vec::new() } else { self.nearby(world, region, p, slot, slots, remaining) };
                let rating = priority(score + rules.extra_items_weight * extra_fraction(extras.len(), limit));
                if rating > high {
                    high = rating;
                    best = Some(HaulPlan { main: idx, slot_idx: slot, goals: p.goals(world, region).collect(), extras, rating });
                }
            }
        }
        ranking.report();
        self.ranking = ranking;
        best
    }

    //同一趟的主件和顺路取件一起占位，未被选中的方案没有副作用。
    pub(crate) fn reserve(&mut self, world: &mut GameWorld, i: usize, plan: HaulPlan) -> (HaulSource, usize, Vec<IVec3>) {
        let HaulPlan { main, slot_idx, goals, extras, .. } = plan;
        let main = &self.pickups[main];
        let cid = world.citizens[i].id;
        let mut reserve = |world: &mut GameWorld, p: &Pickup, slot: usize| {
            match p.source {
                HaulSource::Ground(_) => world.dropped_items[p.index].reserved_by = Some(cid),
                HaulSource::Deployed { .. } => world.furniture[p.index].reserved_by = Some(cid),
                HaulSource::Box { .. } => {
                    let stock = self.boxes.get_mut(&p.owner).unwrap();
                    *stock.units.get_mut(&p.source).unwrap() -= 1;
                }
            }
            let input = if is_container_slot(slot) {
                let storage = world.furniture[decode_container_idx(slot)].storage.as_mut().unwrap();
                storage.reserved_slots += 1;
                storage.is_input_bin
            } else {
                world.stockpile_slots[slot].reserved_by = Some(cid);
                false
            };
            self.slots[p.owner as usize][input as usize] -= 1;
        };
        reserve(world, main, slot_idx);
        world.citizens[i].task = CitizenTask::HaulPickup { source: main.source, slot_idx };
        for (idx, slot_idx) in extras {
            let p = &self.pickups[idx];
            reserve(world, p, slot_idx);
            world.citizens[i].haul_stops.push(HaulStop { source: Some(p.source), slot_idx });
        }
        (main.source, slot_idx, goals)
    }
}
