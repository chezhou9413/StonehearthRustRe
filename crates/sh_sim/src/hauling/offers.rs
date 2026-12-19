use super::{OpenContainer, OpenStockpile, decode_container_idx, encode_container_slot, is_container_slot,
    open_containers, open_stockpiles, restock_source};
use crate::entity::{CitizenTask, HaulSource, HaulStop};
use crate::nav::FailureCooldowns;
use crate::pathfinder::FastMap;
use crate::scheduler::adjacent_preferred_cells;
use crate::{GameWorld, ResourceId};
use glam::IVec3;
use std::collections::{HashMap, HashSet};

//一次派工可预约的货源。
struct Pickup {
    source: HaulSource,
    index: usize,
    owner: u8,
    kind: ResourceId,
    cell: IVec3,
    input_only: bool,
    rating: f32,
}

impl Pickup {
    //同一轮派工中可能已有他人订走这件物资。
    fn available(&self, world: &GameWorld, stock: &HashMap<HaulSource, usize>) -> usize {
        match self.source {
            HaulSource::Ground(id) => usize::from(world.dropped_items.get(self.index)
                .is_some_and(|it| it.id == id && it.reserved_by.is_none())),
            HaulSource::Deployed { id, .. } => usize::from(world.furniture.get(self.index)
                .is_some_and(|f| f.id == id && f.should_restock && f.reserved_by.is_none())),
            key => stock.get(&key).copied().unwrap_or(0),
        }
    }

    //从箱柜外沿或散货旁取件，货源和目的地都要与工人连通。
    fn goals(&self, world: &GameWorld, feet: IVec3) -> Vec<IVec3> {
        let mut goals = match self.source {
            HaulSource::Ground(_) => adjacent_preferred_cells(&world.terrain, self.cell),
            HaulSource::Box { .. } | HaulSource::Deployed { .. } => world.installation_stands(&world.furniture[self.index]),
        };
        goals.retain(|p| world.topology.are_connected(feet, *p));
        goals
    }
}

//一批工人共享候选货物与空间索引，实际预约按工人所在连通区计算。
#[derive(Default)]
pub(crate) struct HaulOffers {
    zones: Vec<OpenStockpile>,
    containers: Vec<OpenContainer>,
    pickups: Vec<Pickup>,
    buckets: std::cell::OnceCell<FastMap<(u8, i32, i32), Vec<usize>>>,
    distance_sq: f32,
    max_extra: usize,
    input_owners: HashSet<u8>,
    box_owners: HashSet<u8>,
    //本轮工人共享最近货位和各货位的交接连通域，预约变化按命中时的状态复核。
    destinations: FastMap<(usize, u32), Option<(usize, f32)>>,
    regions: Vec<std::cell::OnceCell<[u32; 4]>>,
    ranked: Vec<(usize, f32)>,
}

//评分期间不占用物资和货位，确定本次派工后才整趟预约。
pub(crate) struct HaulPlan {
    main: usize,
    slot_idx: usize,
    goals: Vec<IVec3>,
    extras: Vec<(usize, usize)>,
    pub rating: f32,
}

//按实体、品质和实际余料区分箱内可搬走的件数。
fn box_stock(world: &GameWorld, owner: u8) -> HashMap<HaulSource, usize> {
    let mut stock = HashMap::new();
    for lot in world.free_box_items(owner) {
        let units = lot.units as usize + usize::from(lot.build_voxels > 0);
        if units == 0 { continue; }
        let source = HaulSource::Box { id: world.furniture[lot.furniture].id, kind: lot.kind,
            voxels: lot.build_voxels, quality: lot.quality };
        *stock.entry(source).or_default() += units;
    }
    stock
}

//按全城搬运规则比较一趟可带回的件数，背包较小的居民不会额外加分。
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
        if containers.is_empty() && !world.stockpile_slots.iter().any(|s| super::can_receive(world, s)) {
            return Self::default();
        }
        let input_owners: HashSet<_> = containers.iter().filter(|c| c.is_input_bin).map(|c| c.owner).collect();
        let constants = world.resources.vanilla.as_ref().map(|v| &v.constants);
        let (novel, plenty, length) = constants.map_or((0, 50, 1000.0), |c|
            (c.restock_novel_max, c.restock_plentiful_min, c.restock_path_length));
        let rules = world.resources.hauling;
        let public: Vec<_> = world.furniture.iter().map(|f|
            f.built && f.storage.is_some() && world.public_cabinet(f)).collect();
        //一趟遍历完成库存计数、散货占位与货源收集。按物品编号直接读写各城的计数。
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
        let mut ground = Vec::new();
        for (index, item) in world.dropped_items.iter().enumerate() {
            let owner = world.drop_owner(item);
            if item.stored_slot.is_some() {
                add(owner, item.kind, 1);
                if !input_owners.contains(&owner) { continue; }
            } else if let Some(&slot) = world.stockpile_lookup.get(&item.cell) {
                loose[slot] = loose[slot].saturating_add(1);
            }
            if item.reserved_by.is_none() && item.haul_retry_at <= world.sim_time && !item.food.expired(world.tick_count) {
                ground.push((index, owner));
            }
        }
        let zones = open_stockpiles(world, &loose);
        if zones.is_empty() && containers.is_empty() { return Self::default(); }
        for (idx, f) in world.furniture.iter().enumerate() {
            if !public[idx] { continue; }
            for it in &f.storage.as_ref().unwrap().items {
                add(f.owner, it.resource_id(), u32::from(it.stacks_left));
            }
        }
        let rating = |owner: u8, kind: ResourceId, loot| {
            let n = stored.get(usize::from(owner)).and_then(|v| v.get(usize::from(kind.0))).copied().unwrap_or(0);
            rules.item_score(n, novel, plenty, loot)
        };
        let mut pickups = Vec::with_capacity(ground.len());
        for (index, owner) in ground {
            let item = &world.dropped_items[index];
            pickups.push(Pickup { source: HaulSource::Ground(item.id), index, owner, kind: item.kind, cell: item.cell,
                input_only: item.stored_slot.is_some(), rating: rating(owner, item.kind, item.marked_for_loot) });
        }
        //收起家具也要先分配货位，同时排除拆除中、宝箱和地形石等无法取走的实体。
        for (index, f) in world.furniture.iter().enumerate() {
            if !f.should_restock || !f.built || f.reserved_by.is_some() || f.occupant_citizen.is_some()
                || f.treasure.is_some() || f.is_patch_stone(&world.resources)
                || world.dismantling_fixture(f) || world.traveler_has_bed(f.id)
                || world.summoner_locked(f.id) { continue; }
            let Some(kind) = world.resources.find(&f.uri) else { continue; };
            pickups.push(Pickup {
                source: HaulSource::Deployed { id: f.id, kind }, index, owner: f.owner, kind, cell: f.cell,
                input_only: false, rating: rules.undeploy_rating,
            });
        }
        let mut seen = HashSet::new();
        let mut box_owners = HashSet::new();
        for player in &world.players {
            let owner = player.player_id;
            for lot in world.free_box_items(owner) {
                if lot.units == 0 && lot.build_voxels == 0 { continue; }
                let f = &world.furniture[lot.furniture];
                if closed.contains(&f.id) { continue; }
                let st = f.storage.as_ref().unwrap();
                let Some(input_only) = restock_source(public[lot.furniture], st.is_output_box, st.is_input_bin,
                    st.accepts(lot.kind, &world.resources)) else { continue };
                if input_only && !input_owners.contains(&owner) { continue; }
                box_owners.insert(owner);
                let source = HaulSource::Box { id: f.id, kind: lot.kind, voxels: lot.build_voxels, quality: lot.quality };
                if !seen.insert(source) { continue; }
                pickups.push(Pickup { source, index: lot.furniture, owner, kind: lot.kind, cell: f.cell, input_only, rating: rating(owner, lot.kind, false) });
            }
        }
        let regions = (0..world.stockpile_slots.len()).map(|_| std::cell::OnceCell::new()).collect();
        Self { zones, containers, pickups, input_owners, box_owners, distance_sq: length * length,
            regions, max_extra: constants.map_or(3, |c| c.restock_max_extra), ..Self::default() }
    }

    //每个货位至多四个正交交接点，四邻均受阻时使用格子本身。
    fn reachable(&self, world: &GameWorld, slot: usize, region: u32) -> bool {
        region != 0 && self.regions[slot].get_or_init(|| {
            let mut ids = [0; 4];
            for (id, pos) in ids.iter_mut().zip(adjacent_preferred_cells(&world.terrain, world.stockpile_slots[slot].cell)) {
                *id = world.topology.region_of(pos);
            }
            ids
        }).contains(&region)
    }

    //输入箱的空位和过滤器会变动，单独检查。堆场按货源和工人所在连通域复用候选。
    fn destination(&mut self, world: &GameWorld, feet: IVec3, idx: usize, input: bool) -> Option<(usize, f32)> {
        let p = &self.pickups[idx];
        let mut best = None;
        let mut nearest = f32::INFINITY;
        for oc in &self.containers {
            if oc.owner != p.owner || oc.is_input_bin != input
                || !matches!(p.source, HaulSource::Ground(_)) && oc.furn_idx == p.index { continue; }
            let dist = (oc.cell - p.cell).length_squared() as f32;
            if dist >= nearest { continue; }
            let st = world.furniture[oc.furn_idx].storage.as_ref().unwrap();
            if st.free_slots() == 0 || !st.accepts(p.kind, &world.resources)
                || !world.topology.any_connected(feet, &oc.stands) { continue; }
            nearest = dist;
            best = Some(encode_container_slot(oc.furn_idx));
        }
        if !input {
            let region = world.topology.region_of(feet);
            if let Some(&cached) = self.destinations.get(&(idx, region)) {
                match cached {
                    Some((s, d)) if world.stockpile_slots[s].is_available() => {
                        if d < nearest { return Some((s, d)); }
                        return best.map(|slot| (slot, nearest));
                    }
                    None => return best.map(|slot| (slot, nearest)),
                    _ => {}
                }
            }
            let mut stock = None;
            let pos = p.cell.as_vec3() + glam::Vec3::new(0.5, 0.0, 0.5);
            for zone in &self.zones {
                if zone.owner != p.owner || !zone.filter.accepts(p.kind, &world.resources)
                    || stock.is_some_and(|(_, d)| pos.distance_squared(pos.clamp(zone.min, zone.max)) >= d) { continue; }
                for &(idx, loose) in &zone.slots {
                    let s = &world.stockpile_slots[idx];
                    if !s.is_available() || loose == 1
                        && (s.cell != p.cell || !matches!(p.source, HaulSource::Ground(_))) { continue; }
                    let dist = (s.cell - p.cell).length_squared() as f32;
                    if stock.is_some_and(|(_, d)| dist >= d) || !self.reachable(world, idx, region) { continue; }
                    stock = Some((idx, dist));
                }
            }
            self.destinations.insert((idx, region), stock);
            if let Some((slot, d)) = stock && d < nearest { return Some((slot, d)); }
        }
        best.map(|slot| (slot, nearest))
    }

    //同一趟只往同一箱柜或堆场送货，每件都要先取得独立容量并核对交接站位连通性。
    fn extra_slots(&self, world: &GameWorld, slot: usize, feet: IVec3, limit: usize) -> Vec<usize> {
        if limit == 0 { return Vec::new(); }
        if is_container_slot(slot) {
            let st = world.furniture[decode_container_idx(slot)].storage.as_ref().unwrap();
            return vec![slot; limit.min(st.free_slots().saturating_sub(1))];
        }
        let region = world.topology.region_of(feet);
        let main = &world.stockpile_slots[slot];
        let zone = self.zones.iter().find(|zone| zone.zone_id == main.zone_id).unwrap();
        zone.nearest(world, slot, limit, |i| self.reachable(world, i, region))
    }

    //原版先查地面，再查公共箱柜。只在最初货源周围搜索，不随每次拾取继续扩张范围。
    fn nearby(&self, world: &GameWorld, feet: IVec3, main: &Pickup, slot: usize,
              stock: &HashMap<HaulSource, usize>, slots: &[usize]) -> Vec<(usize, usize)> {
        let dest = is_container_slot(slot).then(|| &world.furniture[decode_container_idx(slot)]);
        let target = dest.and_then(|f| f.storage.as_ref());
        let filter = if target.is_none() {
            world.stockpile_zones.iter().find(|z| z.id == world.stockpile_slots[slot].zone_id).map(|z| z.filter)
        } else { None };
        let mut candidates = Vec::new();
        let radius = world.resources.hauling.pickup_radius;
        //首个能顺路取货的任务才建立索引，本轮后续工人共享。
        let buckets = self.buckets.get_or_init(|| {
            let mut buckets = FastMap::<_, Vec<_>>::default();
            for (i, p) in self.pickups.iter().enumerate() {
                buckets.entry((p.owner, p.cell.x.div_euclid(radius), p.cell.z.div_euclid(radius))).or_default().push(i);
            }
            buckets
        });
        let origin = main.cell;
        for x in origin.x.div_euclid(radius)-1..=origin.x.div_euclid(radius)+1 {
            for z in origin.z.div_euclid(radius)-1..=origin.z.div_euclid(radius)+1 {
                let Some(entries) = buckets.get(&(main.owner, x, z)) else { continue; };
                for &idx in entries {
                    let p = &self.pickups[idx];
                    let d = (p.cell - origin).length_squared();
                    if d > radius * radius || p.input_only && !target.is_some_and(|s| s.is_input_bin)
                        || dest.is_some_and(|f| f.id == p.source.id())
                        || world.cooldowns.is_cooling(FailureCooldowns::pack_id(2, p.source.id()), world.tick_count) { continue; }
                    if !target.is_some_and(|s| s.accepts(p.kind, &world.resources))
                        && !filter.is_some_and(|f| f.accepts(p.kind, &world.resources)) { continue; }
                    let units = p.available(world, stock).saturating_sub(usize::from(p.source == main.source));
                    if units > 0 { candidates.push((matches!(p.source, HaulSource::Box { .. }), d, idx, units)); }
                }
            }
        }
        if candidates.is_empty() { return Vec::new(); }
        //先检查能装下的最近几件。只有遇到断路，才给剩余候选排序。
        let nearest = slots.len().min(candidates.len());
        if nearest < candidates.len() { candidates.select_nth_unstable(nearest); }
        candidates[..nearest].sort_unstable();
        let mut extra = Vec::new();
        for pos in 0..candidates.len() {
            if pos == nearest { candidates[nearest..].sort_unstable(); }
            let (_, _, idx, units) = candidates[pos];
            if self.pickups[idx].goals(world, feet).is_empty() { continue; }
            for _ in 0..units {
                extra.push((idx, slots[extra.len()]));
                if extra.len() == slots.len() { return extra; }
            }
        }
        extra
    }

    //原版先合并物资、整趟效率与居民路程评分，再分别映射到输入箱和普通补货的优先级。
    pub(crate) fn plan(&mut self, world: &GameWorld, i: usize) -> Option<HaulPlan> {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::plan"));
        let rules = world.resources.hauling;
        let worker = &world.citizens[i];
        let (feet, owner) = (worker.cell_pos(), worker.work_player());
        if !self.zones.iter().any(|z| z.owner == owner) && !self.containers.iter().any(|c| c.owner == owner) {
            return None;
        }
        let limit = worker.extra_pickups(world)?;
        //只有本轮能从箱柜出货的城镇，需要逐人复核工匠和其他搬运者新占用的份额。
        let stock = if self.box_owners.contains(&owner) { box_stock(world, owner) } else { HashMap::new() };
        let distance_sq = self.distance_sq;
        let proximity = |dist: f32| 1.0 - (dist / distance_sq).min(1.0);
        let mut ranked = std::mem::take(&mut self.ranked);
        ranked.clear();
        for (idx, p) in self.pickups.iter().enumerate() {
            if p.owner != owner || p.available(world, &stock) == 0
                || world.cooldowns.is_cooling(FailureCooldowns::pack_id(2, p.source.id()), world.tick_count) { continue; }
            let score = rules.item_weight * p.rating + rules.worker_distance_weight * proximity((p.cell - feet).length_squared() as f32);
            ranked.push((idx, score));
        }
        //先取高分的一小批。评分上界还不足以结束搜索时才排序余下部分，候选总数不截断。
        let compare = |a: &(usize, f32), b: &(usize, f32)| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0));
        let mut sorted = 32.min(ranked.len());
        if sorted < ranked.len() { ranked.select_nth_unstable_by(sorted, compare); }
        ranked[..sorted].sort_unstable_by(compare);
        let mut best = None;
        let mut high = -1.0;
        //一名工人评分期间不会预约货位。多件货指向同一空位时，只找一次相邻空位。
        let mut capacity = FastMap::default();
        for input in [true, false] {
            if input && !self.input_owners.contains(&owner) { continue; }
            let [minimum, maximum] = if input { rules.input_priority } else { rules.storage_priority };
            let priority = |s: f32| minimum + (maximum - minimum) * s;
            let max_fill = extra_fraction(limit, self.max_extra);
            for n in 0..ranked.len() {
                if n == sorted {
                    if priority(ranked[n].1 + rules.storage_distance_weight + rules.extra_items_weight * max_fill) <= high { break; }
                    ranked[n..].sort_unstable_by(compare);
                    sorted = ranked.len();
                }
                let (idx, base) = ranked[n];
                if priority(base + rules.storage_distance_weight + rules.extra_items_weight * max_fill) <= high { break; }
                if !input && self.pickups[idx].input_only { continue; }
                let Some((slot, distance)) = self.destination(world, feet, idx, input) else { continue; };
                let p = &self.pickups[idx];
                let score = base + rules.storage_distance_weight * proximity(distance);
                if priority(score + rules.extra_items_weight * max_fill) <= high { continue; }
                let slots = if limit == 0 { &[][..] } else {
                    capacity.entry(slot).or_insert_with(|| self.extra_slots(world, slot, feet, limit)).as_slice()
                };
                if priority(score + rules.extra_items_weight * extra_fraction(slots.len(), self.max_extra)) <= high { continue; }
                let goals = p.goals(world, feet);
                if goals.is_empty() { continue; }
                let extras = if slots.is_empty() { Vec::new() } else { self.nearby(world, feet, p, slot, &stock, slots) };
                let rating = priority(score + rules.extra_items_weight * extra_fraction(extras.len(), self.max_extra));
                if rating > high {
                    high = rating;
                    best = Some(HaulPlan { main: idx, slot_idx: slot, goals, extras, rating });
                }
            }
        }
        self.ranked = ranked;
        best
    }

    //同一趟的主件和顺路取件一起占位，未被选中的方案没有副作用。
    pub(crate) fn reserve(&self, world: &mut GameWorld, i: usize, plan: HaulPlan) -> (HaulSource, usize, Vec<IVec3>) {
        let HaulPlan { main, slot_idx, goals, extras, .. } = plan;
        let main = &self.pickups[main];
        let cid = world.citizens[i].id;
        let reserve = |world: &mut GameWorld, p: &Pickup, slot: usize| {
            match p.source {
                HaulSource::Ground(_) => world.dropped_items[p.index].reserved_by = Some(cid),
                HaulSource::Deployed { .. } => world.furniture[p.index].reserved_by = Some(cid),
                HaulSource::Box { .. } => {}
            }
            if is_container_slot(slot) {
                world.furniture[decode_container_idx(slot)].storage.as_mut().unwrap().reserved_slots += 1;
            } else { world.stockpile_slots[slot].reserved_by = Some(cid); }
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
