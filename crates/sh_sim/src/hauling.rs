use std::collections::{HashMap, HashSet};

use glam::{IVec3, Vec3};
use rayon::prelude::*;
use sh_assets::defs::ResourceId;

use crate::building::PlacedFurniture;
use crate::entity::{AnimState, Citizen, CitizenTask, HaulSource, HaulStop};
use crate::work_supplies::CraftDelivery;
mod loose;
pub(crate) mod clearing;
mod ground;
mod offers;
mod reopen;
mod spoilage;
pub(crate) use spoilage::reconcile_haul_stock;
pub(crate) use loose::advance_loose;
mod transfer;
pub(crate) use offers::HaulOffers;
pub(crate) use ground::GroundCargo;
pub(crate) use transfer::{advance_pickup, advance_delivery, finish_pickup, finish_delivery, hold, recheck, release_trip,
    reroute, skip_pickup};
use crate::resources::{StockpileFilter, StockpileSlot};
use crate::scheduler::{adjacent_or_self_cells, within_reach};
use crate::world::GameWorld;

// 用高位标志区分家具箱柜/输入箱目标与普通堆场格（低位存储 world.furniture 下标）
pub(crate) const CONTAINER_DEST_FLAG: usize = 1 << 30;

#[inline]
pub(crate) fn is_container_slot(slot_idx: usize) -> bool {
    (slot_idx & CONTAINER_DEST_FLAG) != 0
}

#[inline]
pub(crate) fn encode_container_slot(furn_idx: usize) -> usize {
    CONTAINER_DEST_FLAG | furn_idx
}

#[inline]
pub(crate) fn decode_container_idx(slot_idx: usize) -> usize {
    slot_idx & !CONTAINER_DEST_FLAG
}

//展示层使用稳定的实体编号，不向玩家界面暴露内部货位下标。
pub enum DeliveryLocation {
    Cabinet(u32),
    Stockpile(u32),
    Ground,
}

impl GameWorld {
    //燃料仓只向所属工位供能，这一趟已指定送去的货物不能再分给制作订单。
    pub(crate) fn delivering_fuel(&self, c: &Citizen) -> bool {
        let slot = match c.task {
            CitizenTask::HaulPickup { slot_idx, .. } | CitizenTask::PickingUp { slot_idx, .. }
            | CitizenTask::HaulDeliver { slot_idx } | CitizenTask::PuttingDown { slot_idx, .. }
            | CitizenTask::CraftDelivery(CraftDelivery::Storage(slot_idx)) => slot_idx,
            _ => return false,
        };
        is_container_slot(slot) && self.furniture.get(decode_container_idx(slot))
            .and_then(|f| f.storage.as_ref()).is_some_and(|st| st.fuel.is_some())
    }

    //普通搬运和工匠送货都只使用公开仓储。输出箱只允许工匠投递。
    pub(crate) fn public_cabinet(&self, f: &PlacedFurniture) -> bool {
        if f.storage.as_ref().is_some_and(|st| st.fuel.is_some()) { return true; }
        self.resources.find(&f.uri).and_then(|id| self.resources.get(id).meta.storage.as_ref())
            .is_some_and(|s| s.public)
    }

    //按在途货物和当前预约定位交货点，改送期间不沿用上一次的目的地。
    pub fn delivery_location(&self, c: &Citizen) -> Option<(Vec3, DeliveryLocation)> {
        let kind = c.displayed_item(&self.resources, c.anim_time)?;
        let center = |cell: IVec3| cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        let (slot, owner) = match c.task {
            CitizenTask::HaulDeliver { slot_idx } | CitizenTask::PuttingDown { slot_idx, .. } => (slot_idx, c.work_player()),
            CitizenTask::CraftDelivery(CraftDelivery::Storage(slot)) => (slot, c.owner),
            CitizenTask::DropHarvest { target: Some(cell) } | CitizenTask::HaulLoose { target: Some(cell) }
            | CitizenTask::CraftDelivery(CraftDelivery::Ground(cell)) =>
                return Some((center(cell), DeliveryLocation::Ground)),
            _ => return None,
        };
        let crafter = matches!(c.task, CitizenTask::CraftDelivery(_)).then_some(c.job);
        let cell = reserved_destination(self, slot, c.id, owner, kind, crafter)?;
        if is_container_slot(slot) {
            let f = &self.furniture[decode_container_idx(slot)];
            Some((f.pos, DeliveryLocation::Cabinet(f.id)))
        } else {
            Some((center(cell), DeliveryLocation::Stockpile(self.stockpile_slots[slot].zone_id)))
        }
    }
}

//同一个堆场的空货位共享收货规则和距离下界。
struct OpenStockpile {
    zone_id: u32,
    owner: u8,
    filter: StockpileFilter,
    min: Vec3,
    max: Vec3,
    slots: Vec<(usize, u8)>,
}

impl OpenStockpile {
    //只维护背包还能装下的最近货位，确定更远的格子无需生成站位或检查连通性。
    fn nearest(&self, world: &GameWorld, main: usize, limit: usize, reachable: impl Fn(usize) -> bool) -> Vec<usize> {
        if limit == 0 { return Vec::new(); }
        let center = world.stockpile_slots[main].cell;
        let mut nearest = std::collections::BinaryHeap::new();
        for &(idx, loose) in &self.slots {
            let slot = &world.stockpile_slots[idx];
            if idx == main || loose != 0 || !slot.is_available() { continue; }
            let key = ((slot.cell - center).length_squared(), idx);
            if nearest.len() == limit && key >= *nearest.peek().unwrap() { continue; }
            if !reachable(idx) { continue; }
            if nearest.len() == limit { nearest.pop(); }
            nearest.push(key);
        }
        nearest.into_sorted_vec().into_iter().map(|(_, i)| i).collect()
    }
}

impl crate::storage::ContainerStorage {
    //工位缺燃料时也要检查输入箱内的库存。
    pub(crate) fn can_supply_haul(&self, world: &GameWorld, input: bool, fuel: bool) -> bool {
        !self.items.is_empty() && (self.is_output_box || input && !self.is_input_bin || fuel
            || self.categories.is_some() && self.items.iter().any(|it| !self.accepts(it.resource_id(), &world.resources)))
    }
}

//按堆场收集这一轮可用的货位。同格有多件散货时，搬起其中一件也不能原地入库。
fn open_stockpiles(world: &GameWorld, loose: &[u8], receiving: &[bool]) -> Vec<OpenStockpile> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::open_stockpiles"));
    let zone_indices: crate::pathfinder::FastMap<_, _> = world
        .stockpile_zones
        .iter()
        .enumerate()
        .map(|(idx, zone)| (zone.id, idx))
        .collect();
    let mut zones: Vec<_> = world
        .stockpile_zones
        .iter()
        .map(|zone| OpenStockpile {
            zone_id: zone.id,
            owner: zone.owner,
            filter: zone.filter,
            min: Vec3::splat(f32::INFINITY),
            max: Vec3::splat(f32::NEG_INFINITY),
            slots: Vec::new(),
        })
        .collect();
    for (idx, slot) in world.stockpile_slots.iter().enumerate() {
        if loose[idx] > 1 || !receiving[idx] { continue; }
        let zone = &mut zones[zone_indices[&slot.zone_id]];
        let pos = slot.cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        zone.min = zone.min.min(pos);
        zone.max = zone.max.max(pos);
        zone.slots.push((idx, loose[idx]));
    }
    zones.retain(|zone| !zone.slots.is_empty());
    zones
}


//普通库可给输入箱补货，已匹配的输入箱只向消耗燃料的工位送料，避免在两个货架间来回搬运。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Destination {
    Storage,
    Input,
    Fuel,
}

impl Destination {
    //派工、顺路取件和到场复核使用相同的仓位用途。
    fn of(st: &crate::storage::ContainerStorage) -> Self {
        if st.fuel.is_some() { Self::Fuel } else if st.is_input_bin { Self::Input } else { Self::Storage }
    }
}

//输出箱和筛选已变更的货物可退回普通仓库，私有箱不参与补给。
fn restock_source(public: bool, st: &crate::storage::ContainerStorage, matches: bool) -> Option<Destination> {
    if st.is_output_box { return Some(Destination::Storage); }
    if !public || st.fuel.is_some() { return None; }
    Some(if !matches { Destination::Storage } else if st.is_input_bin { Destination::Fuel } else { Destination::Input })
}

//可接收物资的已建成箱柜和输入箱。
struct OpenContainer {
    owner: u8,
    furn_idx: usize,
    cell: IVec3,
    stands: std::cell::OnceCell<Vec<IVec3>>,
    is_input_bin: bool,
}

impl OpenContainer {
    //只有能接收本批货物的箱柜才需要计算交接位置，同批工人共享结果。
    fn stands(&self, world: &GameWorld) -> &[IVec3] {
        self.stands.get_or_init(|| world.installation_stands(&world.furniture[self.furn_idx]))
    }
}

//按货位和用途收集可用箱柜。
fn open_containers(world: &GameWorld, closed: &HashSet<u32>) -> Vec<OpenContainer> {
    world
        .furniture
        .iter()
        .enumerate()
        .filter_map(|(furn_idx, f)| {
            let st = f.storage.as_ref()?;
            if !f.built || closed.contains(&f.id) || st.is_output_box || st.free_slots() == 0
                || !st.receiving() || !world.public_cabinet(f) {
                return None;
            }
            Some(OpenContainer {
                owner: f.owner,
                furn_idx,
                cell: f.cell,
                stands: std::cell::OnceCell::new(),
                is_input_bin: st.is_input_bin,
            })
        })
        .collect()
}

impl Citizen {
    //沿用居民和魔像各自的背包规格，将容量换算成负重。
    pub fn carry_capacity(&self, world: &GameWorld) -> usize {
        let constants = world.resources.vanilla.as_ref().map(|v| &v.constants);
        let capacity = self.golem_spec(world).map_or_else(
            || constants.map_or(4, |c| c.backpack_capacity), |spec| spec.backpack_capacity);
        capacity * usize::from(world.resources.hauling.weights.capacity_per_slot.get())
    }

    //手持主件和包内顺路件共用负重，工坊代管的成品单独结算。
    pub fn carry_weight(&self, world: &GameWorld) -> usize {
        self.backpack.iter().map(|it| it.resource_id()).chain(self.carrying)
            .map(|id| world.resources.carry_weight(id)).sum()
    }

    //改派时重新核对源物品，已经消失的散货不能跟着旧预约转交。
    pub(crate) fn haul_fits(&self, world: &GameWorld, mut room: usize) -> bool {
        self.haul_sources().all(|source| {
            let kind = match source {
                HaulSource::Ground(id) => {
                    let Some(item) = world.dropped_items.by_id(id) else { return false };
                    item.kind
                }
                HaulSource::Deployed { kind, .. } | HaulSource::Box { kind, .. } => kind,
            };
            let Some(left) = room.checked_sub(world.resources.carry_weight(kind)) else { return false };
            room = left;
            true
        })
    }

    //已拿到手的物品不再占用货源。顺路物资在转成当前目标前保持独立预约。
    pub(crate) fn haul_sources(&self) -> impl Iterator<Item = HaulSource> + '_ {
        let current = match self.task {
            CitizenTask::HaulPickup { source, .. } | CitizenTask::PickingUp { source, .. }
                if self.carrying.is_none() => Some(source),
            _ => None,
        };
        current.into_iter().chain(self.haul_stops.iter().filter_map(|s| s.source))
    }
}

//箱柜的装卸范围按实际轮廓计算，地面货位用正交相邻格。
pub(crate) fn destination_stands(world: &GameWorld, slot: usize, target: IVec3) -> Vec<IVec3> {
    if is_container_slot(slot) {
        world.furniture.get(decode_container_idx(slot))
            .map_or_else(Vec::new, |f| world.installation_stands(f))
    } else { adjacent_or_self_cells(&world.terrain, target) }
}

//到达和交付瞬间都必须能在当前位置接触目标。
pub(crate) fn reaches_destination(world: &GameWorld, slot: usize, stand: IVec3, target: IVec3) -> bool {
    if is_container_slot(slot) {
        destination_stands(world, slot, target).contains(&stand)
    } else { within_reach(stand, target) }
}

//普通搬运和工坊送货都要核对目标城镇、货位预约与当前过滤器。
pub(crate) fn reserved_destination(world: &GameWorld, idx: usize, cid: u32, owner: u8, kind: ResourceId,
    crafter: Option<crate::JobId>) -> Option<IVec3> {
    if is_container_slot(idx) {
        let f = world.furniture.get(decode_container_idx(idx))?;
        let st = f.storage.as_ref()?;
        let accepts = if st.is_output_box {
            let filters = world.job_definition(owner, crafter?).map_or(&[][..], |j| j.output_filters.as_slice());
            st.accepts_product(kind, &world.resources, filters)
        } else { st.accepts(kind, &world.resources) };
        return (f.owner == owner && f.built && !f.should_restock && world.public_cabinet(f) && !world.dismantling_fixture(f)
            && !world.fixture_relocating(f.id) && st.reserved_slots > 0 && st.used_slots() < st.capacity
            && accepts).then_some(f.cell);
    }
    let slot = world.stockpile_slots.get(idx)?;
    (slot.reserved_by == Some(cid)
        && slot.occupied_by.is_none()
        && world.terrain.is_walkable(slot.cell.x, slot.cell.y, slot.cell.z)
        && !world.construction_at(slot.cell)
        && world
            .stockpile_zones
            .iter()
            .any(|z| z.id == slot.zone_id && z.owner == owner && z.filter.accepts(kind, &world.resources)))
    .then_some(slot.cell)
}

pub(crate) fn release_dest_lock(
    slots: &mut [StockpileSlot],
    furniture: &mut [PlacedFurniture],
    idx: usize,
    cid: u32,
) {
    if is_container_slot(idx) {
        if let Some(st) = furniture
            .get_mut(decode_container_idx(idx))
            .and_then(|f| f.storage.as_mut())
        {
            st.reserved_slots = st.reserved_slots.saturating_sub(1);
        }
    } else if let Some(slot) = slots.get_mut(idx)
        && slot.reserved_by == Some(cid)
    {
        slot.reserved_by = None;
    }
}


//按站位反查可接收货物的货位或箱柜，供失去原目的地的搬运工重新寻路。
#[derive(Default)]
struct ReceivingStands {
    goals: Vec<IVec3>,
    slots: HashMap<IVec3, Vec<usize>>,
    bounds: (IVec3, IVec3),
}

impl ReceivingStands {
    //同类物资共享一次站位枚举。已有散货的格子不能再接收手上的物资。
    fn new(world: &GameWorld, zones: &[OpenStockpile], containers: &[OpenContainer], kind: ResourceId, owner: u8) -> Self {
        let mut stands = Self::default();
        for oc in containers.iter().filter(|oc| oc.owner == owner) {
            if let Some(st) = &world.furniture[oc.furn_idx].storage
                && st.free_slots() > 0
                && st.accepts(kind, &world.resources)
            {
                let enc = encode_container_slot(oc.furn_idx);
                for &cell in oc.stands(world) {
                    let slots = stands.slots.entry(cell).or_default();
                    if slots.is_empty() {
                        stands.goals.push(cell);
                    }
                    slots.push(enc);
                }
            }
        }
        for zone in zones.iter().filter(|zone| zone.owner == owner && zone.filter.accepts(kind, &world.resources)) {
            for &(idx, has_loose_item) in &zone.slots {
                if has_loose_item != 0 {
                    continue;
                }
                for cell in adjacent_or_self_cells(&world.terrain, world.stockpile_slots[idx].cell) {
                    let slots = stands.slots.entry(cell).or_default();
                    if slots.is_empty() {
                        stands.goals.push(cell);
                    }
                    slots.push(idx);
                }
            }
        }
        stands.bounds = stands.goals.iter().fold((IVec3::MAX, IVec3::MIN), |(lo, hi), &p| (lo.min(p), hi.max(p)));
        stands
    }

    //普通退料直接查询本批已有的站位表，跨层和远距离任务仍使用工地通道与分层寻路。
    fn route(&self, world: &GameWorld, owner: u8, start: IVec3) -> Option<Vec<IVec3>> {
        let (lo, hi) = self.bounds;
        if self.goals.len() > 16 && lo.y >= start.y - 1 && hi.y <= start.y + 1 {
            return crate::pathfinder::receiving_path(world, owner, start, self.bounds, &self.goals,
                |cell| self.slots.contains_key(&cell));
        }
        world.site_path(owner, start, &self.goals)
    }
}

//为改送主货位同仓或同箱的背包货物补充独立预约，不匹配品种留待下一轮改送。
fn reserve_extra_for_pack(
    world: &mut GameWorld,
    zones: &[OpenStockpile],
    idx: usize,
    slot_idx: usize,
    dest_stand: IVec3,
) {
    if world.citizens[idx].backpack.is_empty() {
        return;
    }
    if is_container_slot(slot_idx) {
        let fidx = decode_container_idx(slot_idx);
        let extra = world.furniture.get(fidx).and_then(|f| f.storage.as_ref()).map_or(0, |st| {
            let wanted = world.citizens[idx]
                .backpack
                .iter()
                .filter(|it| st.accepts(it.resource_id(), &world.resources))
                .count();
            wanted.min(st.free_slots())
        });
        if extra > 0 {
            world.furniture[fidx].storage.as_mut().unwrap().reserved_slots += extra;
            for _ in 0..extra {
                world.citizens[idx].haul_stops.push(HaulStop { source: None, slot_idx });
            }
        }
        return;
    }
    let zone_id = world.stockpile_slots[slot_idx].zone_id;
    let Some(zone) = zones.iter().find(|z| z.zone_id == zone_id) else {
        return;
    };
    let wanted = world.citizens[idx]
        .backpack
        .iter()
        .filter(|it| zone.filter.accepts(it.resource_id(), &world.resources))
        .count();
    let extra = zone.nearest(world, slot_idx, wanted, |s| {
        let stands = adjacent_or_self_cells(&world.terrain, world.stockpile_slots[s].cell);
        world.topology.any_connected(dest_stand, &stands)
    });
    let cid = world.citizens[idx].id;
    for s in extra {
        world.stockpile_slots[s].reserved_by = Some(cid);
        world.citizens[idx].haul_stops.push(HaulStop { source: None, slot_idx: s });
    }
}

//优先为已经抱起物资的居民找可达货位或箱柜，多人同到一个站位时逐个确认预约。
pub(crate) fn reroute_cargo(world: &mut GameWorld, carriers: &[(usize, ResourceId)], budget: &mut usize) {
    let _timing = sh_assets::profile::subsystem("sim.hauling.discharge_distribution", concat!(module_path!(), "::reroute_cargo"));
    if carriers.is_empty() || *budget == 0 { return; }
    let mut loose = vec![0u8; world.stockpile_slots.len()];
    for &i in &world.ground_cargo().loose {
        if let Some(&slot) = world.stockpile_lookup.get(&world.dropped_items[i].cell) {
            loose[slot] = loose[slot].saturating_add(1);
        }
    }
    let zones = open_stockpiles(world, &loose, &world.receiving_slots());
    let containers = open_containers(world, &world.unavailable_cabinets());
    let mut targets = HashMap::new();
    let mut requests = Vec::with_capacity(carriers.len().min(*budget));
    let mut undeliverable = Vec::new();
    for &(idx, kind) in carriers {
        if requests.len() == *budget { break; }
        let owner = world.citizens[idx].work_player();
        let stands = targets
            .entry((owner, kind))
            .or_insert_with(|| ReceivingStands::new(world, &zones, &containers, kind, owner));
        //没有可收货的仓位时直接安排就近放下，不消耗建造和接梯的寻路名额。
        if stands.goals.is_empty() { undeliverable.push(idx); }
        else { requests.push((idx, kind)); }
    }
    let paths: Vec<_> = requests
        .par_iter()
        .map(|&(idx, kind)| {
            let stands = &targets[&(world.citizens[idx].work_player(), kind)];
            let _resident = sh_assets::profile::citizen(world.citizens[idx].id, "sim.hauling.we_re_looking_way_out");
            stands.route(world, world.citizens[idx].owner, world.citizens[idx].cell_pos())
        })
        .collect();
    *budget -= requests.len();
    let mut assigned = Vec::new();
    for ((idx, kind), path) in requests.into_iter().zip(paths) {
        if let Some(path) = path {
            let stand = path.last().copied().unwrap_or_else(|| world.citizens[idx].cell_pos());
            let slots = &targets[&(world.citizens[idx].work_player(), kind)].slots[&stand];
            let found_slot = slots.iter().copied().find(|&s| {
                if is_container_slot(s) {
                    world
                        .furniture
                        .get(decode_container_idx(s))
                        .and_then(|f| f.storage.as_ref())
                        .is_some_and(|st| st.free_slots() > 0)
                } else {
                    world.stockpile_slots[s].is_available()
                }
            });
            if let Some(slot_idx) = found_slot {
                let cid = world.citizens[idx].id;
                if is_container_slot(slot_idx) {
                    if let Some(st) = world
                        .furniture
                        .get_mut(decode_container_idx(slot_idx))
                        .and_then(|f| f.storage.as_mut())
                    {
                        st.reserved_slots += 1;
                    }
                } else {
                    world.stockpile_slots[slot_idx].reserved_by = Some(cid);
                }
                let citizen = &mut world.citizens[idx];
                citizen.path = path.into();
                citizen.task = CitizenTask::HaulDeliver { slot_idx };
                citizen.path_fail_streak = 0;
                citizen.idle_rounds = 0;
                assigned.push((idx, slot_idx, stand));
            }
        } else {
            undeliverable.push(idx);
        }
    }
    //先落实每名改送者的主货位，再把同仓或同箱余量分给背包中的匹配货物。
    for (idx, slot_idx, stand) in assigned {
        reserve_extra_for_pack(world, &zones, idx, slot_idx, stand);
    }
    //所有货位都不可达时保留手中物资，由居民本人寻找空地并逐件放下。
    for idx in undeliverable {
        let c = &mut world.citizens[idx];
        c.task = CitizenTask::HaulLoose { target: None };
        c.held_tool = None;
        c.set_anim(AnimState::CarryIdle, false);
    }
}

//重试延时使用游戏分钟，倍速不改变再次补货的日历时刻。
pub(crate) fn retry_at(world: &GameWorld) -> f32 {
    let minutes = world.resources.vanilla.as_ref().map_or(10.0, |v| v.constants.restock_failed_delay_mins);
    world.sim_time + minutes * crate::calendar::SIM_SECONDS_PER_HOUR / 60.0
}

//筛选变化或收起箱柜时，普通搬运按件核对预约与货源，工匠只核对当前一件成品。
pub(crate) fn filter_changed(world: &mut GameWorld, id: u32) {
    for i in 0..world.citizens.len() {
        match world.citizens[i].task {
            CitizenTask::CraftDelivery(dest @ crate::work_supplies::CraftDelivery::Storage(slot)) => {
                if is_container_slot(slot) && world.furniture[decode_container_idx(slot)].id == id {
                    dest.recheck(world, i);
                }
            }
            CitizenTask::HaulPickup { slot_idx, .. } | CitizenTask::PickingUp { slot_idx, .. }
            | CitizenTask::HaulDeliver { slot_idx } | CitizenTask::PuttingDown { slot_idx, .. } => {
                let destination = is_container_slot(slot_idx)
                    && world.furniture[decode_container_idx(slot_idx)].id == id;
                if destination || world.citizens[i].haul_sources()
                    .any(|s| matches!(s, HaulSource::Box { id: from, .. } if from == id)) {
                    recheck(world, i, slot_idx);
                }
            }
            _ => {}
        }
    }
    if let Some(index) = world.furniture.iter().position(|f| f.id == id) {
        world.cabinet_opened(index);
    }
}
