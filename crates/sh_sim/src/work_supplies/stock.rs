use std::collections::{HashMap, HashSet};

use crate::entity::{CitizenTask, HaulSource};
use crate::resources::DroppedItem;
use crate::{GameWorld, ResourceId};
use super::Source;

mod food;

//同一堆可按整件用于生产，也可按份供居民用餐。
pub(crate) struct BoxLot {
    pub quality: crate::storage::ItemQuality,
    pub furniture: usize,
    pub slot: usize,
    pub kind: ResourceId,
    pub units: u32,
    pub portions: u32,
    pub opened_reserved: bool,
    pub build_voxels: u16,
}

//只从完整的篮子里扣除工坊和搬运的预约，余下的散份仍可用餐。
fn available_portions(total: u32, size: u32, claims: Option<&mut u32>) -> (u32, u32) {
    let mut units = total / size;
    if let Some(left) = claims {
        let reserved = units.min(*left);
        *left -= reserved;
        units -= reserved;
    }
    (units, units * size + total % size)
}

impl BoxLot {
    //首篮有人预订时，实际可取得的是后面未动过的一整篮。
    pub(crate) fn meal_food(&self, world: &GameWorld) -> crate::storage::FoodState {
        let mut food = world.furniture[self.furniture].storage.as_ref().unwrap().items[self.slot].food;
        if self.opened_reserved {
            food.portions = food.full_portions(world.resources.get(self.kind).meta.food.as_ref().unwrap());
        }
        food
    }
}

impl GameWorld {
    //未装满的收获篮也算整件。取过餐的食物仍供用餐，不能再作为新货交付。
    pub fn intact_unit(&self, item: &DroppedItem) -> bool {
        item.build_voxels == 0 && !item.food.expired(self.tick_count)
            && self.resources.get(item.kind).meta.food.as_ref().is_none_or(|spec| item.food.portions == item.food.full_portions(spec))
    }

    //供派工和生产遍历本城所有可领物品。
    pub(crate) fn free_box_items(&self, owner: u8) -> impl Iterator<Item = BoxLot> + '_ {
        //空柜无需逐人核对搬运、用餐和工坊预约。
        self.furniture.iter().any(|f| f.built && f.owner == owner
            && f.storage.as_ref().is_some_and(|st| !st.items.is_empty()))
            .then(|| self.box_items(owner, None, None, true)).into_iter().flatten()
    }

    //箱柜标识全图唯一，同轮搬运的货源和收货点共用这组停用箱柜。
    pub(crate) fn unavailable_cabinets(&self) -> HashSet<u32> {
        self.furniture.iter().filter_map(|f| match f.delivery {
            crate::installation::Delivery::Relocating(id) if !f.built => Some(id),
            _ if f.storage.is_some() && (f.unclaimed() || f.should_restock || self.dismantling_fixture(f)) => Some(f.id),
            _ => None,
        }).collect()
    }

    //成交和家具摆放只能从仍在使用的箱柜取出完整物品。
    pub(crate) fn ready_box_units(&self, owner: u8) -> impl Iterator<Item = BoxLot> + '_ {
        let closed = self.unavailable_cabinets();
        self.free_box_items(owner).filter(move |lot| lot.units > 0 && !closed.contains(&self.furniture[lot.furniture].id))
    }

    //居民、宠物和余粮统计共用实际可领餐的箱柜和剩余份数。
    pub(crate) fn free_box_meals(&self, owner: u8) -> impl Iterator<Item = BoxLot> + '_ {
        let closed = self.unavailable_cabinets();
        self.free_box_items(owner).filter(move |lot| lot.portions > 0 && !closed.contains(&self.furniture[lot.furniture].id))
    }

    //复核原料、药品、饲料和转职信物的品质及余量，只忽略领取者自己的这一份。
    pub(crate) fn reserved_unit_in_box(&self, c: &crate::Citizen, id: u32, kind: ResourceId,
        grade: crate::storage::ItemQuality) -> bool {
        !self.fixture_relocating(id) && self.box_items(c.owner, Some(id), Some(c.id), true).any(|lot| {
            let f = &self.furniture[lot.furniture];
            lot.kind == kind && lot.quality == grade && lot.units > 0 && !f.should_restock && !self.dismantling_fixture(f)
        })
    }

    //查看单个箱柜时只返回该箱各货位尚可领取的整件数。
    pub fn available_container_units(&self, owner: u8, id: u32) -> impl Iterator<Item = (usize, u32)> + '_ {
        self.box_items(owner, Some(id), None, true).filter(|lot| lot.units > 0).map(|lot| (lot.slot, lot.units))
    }

    //组内预约只统计一次，同时返回实物所在箱号，界面领用时仍从那只箱子取货。
    pub fn available_storage_units(&self, owner: u8, id: u32, group: Option<u32>)
        -> impl Iterator<Item = (u32, &crate::storage::CarriedItem, u32)> {
        self.box_items(owner, group.is_none().then_some(id), None, true).filter_map(move |lot| {
            let f = &self.furniture[lot.furniture];
            let st = f.storage.as_ref()?;
            (lot.units > 0 && (f.id == id || st.link_group == group)).then(|| (f.id, &st.items[lot.slot], lot.units))
        })
    }

    //到柜前复核剩余实物，只排除本次领餐者自己的预约。先取开封的，其次取较早到期的。
    pub(crate) fn meal_slot(&self, owner: u8, id: u32, kind: ResourceId, grade: crate::storage::ItemQuality,
                            collector: Option<u32>) -> Option<BoxLot> {
        let spec = self.resources.get(kind).meta.food.as_ref()?;
        if self.fixture_relocating(id) { return None; }
        let lot = self.box_items(owner, Some(id), collector, true)
            .filter(|lot| lot.kind == kind && lot.quality == grade && lot.portions > 0)
            //宠物只能直接吃首篮，居民可以从预约篮后面取走完整的一篮。
            .filter(|lot| collector.is_some() || !lot.opened_reserved)
            .min_by_key(|lot| lot.meal_food(self).meal_order(spec))?;
        let f = &self.furniture[lot.furniture];
        (!f.should_restock && !self.dismantling_fixture(f)).then_some(lot)
    }

    //领餐者会将整篮取出放在地上。预约随任务释放，不用货位下标跨步记录。
    //食物变质时先留出用餐、工坊等用途，再逐个确认原有搬运预约。
    pub(crate) fn haul_balance(&self, owner: u8, id: u32) -> impl Iterator<Item = (HaulSource, u32)> + '_ {
        self.box_items(owner, Some(id), None, false).filter(|lot| lot.units > 0).map(move |lot|
            (HaulSource::Box { id, kind: lot.kind, quality: lot.quality, voxels: 0 }, lot.units))
    }

    //按用途归并同一批货的预约。复核搬运时由调用方根据居民到货距离分配可搬件数。
    fn box_items(&self, owner: u8, container: Option<u32>, collector: Option<u32>,
        include_hauls: bool) -> impl Iterator<Item = BoxLot> + '_ {
        self.box_items_in(owner, container, collector, include_hauls, None)
    }

    //搬运只清点确实存在货源的箱柜。每份预约都带箱号，跳过其他柜不会改变扣减顺序。
    pub(crate) fn box_items_in<'a>(&'a self, owner: u8, container: Option<u32>, collector: Option<u32>,
        include_hauls: bool, cabinets: Option<&'a [bool]>) -> impl Iterator<Item = BoxLot> + 'a {
        let mut meals = HashMap::new();
        let mut graded = HashMap::new();
        let mut partial = HashMap::new();
        //复核某件原料时只让出本人同柜、同品种和同品质的一件，跨配方行也只扣一次。
        let mut checked = HashSet::new();
        for order in self.workshops.iter().flat_map(|q| &q.orders).filter(|o| o.owner == owner && !o.claims.is_empty()) {
            for claim in &order.claims {
                let (Source::Container(id, q), kind) = claim.source.item else { continue };
                if container.is_some_and(|target| target != id) { continue; }
                let key = (id, kind, q);
                let mut units = claim.units;
                if collector.is_some() && order.assigned_to == collector && checked.insert(key) {
                    units -= 1;
                }
                *graded.entry(key).or_insert(0u32) += units;
            }
        }
        for c in self.citizens.iter().filter(|c| c.owner == owner || c.working_for == Some(owner)) {
            if include_hauls {
                for source in c.haul_sources() {
                    if let HaulSource::Box { id, kind, voxels, quality } = source {
                        if container.is_some_and(|target| target != id) { continue; }
                        if voxels > 0 { *partial.entry((id, kind, voxels, quality)).or_insert(0u32) += 1; }
                        else { *graded.entry((id, kind, quality)).or_insert(0u32) += 1; }
                    }
                }
            }
            let pickup = match c.task {
                CitizenTask::SeekFood { container: Some((id, q)), resource: Some(kind), .. } => {
                    if Some(c.id) != collector && container.is_none_or(|target| target == id) {
                        *meals.entry((id, kind, q)).or_insert(0u32) += 1;
                    }
                    continue;
                }
                CitizenTask::CollectTool(p) if Some(c.id) != collector => p.source.box_pickup(p.kind),
                CitizenTask::ModWork { activity, .. } if Some(c.id) != collector => activity.box_pickup(),
                CitizenTask::ConsumeNeed(work) if Some(c.id) != collector => work.box_pickup(),
                CitizenTask::CollectGear(p) if Some(c.id) != collector => p.box_pickup(),
                CitizenTask::HealPatient { pickup: Some(p), .. } if Some(c.id) != collector => p.source.box_pickup(p.kind),
                CitizenTask::WorkSupply(trip) if trip.is_building() && c.carrying.is_none() => {
                    let pickup = trip.box_pickup();
                    if trip.build_voxels > 0 && let Some((id, kind, q)) = pickup {
                        *partial.entry((id, kind, trip.build_voxels, q)).or_default() += 1;
                        continue;
                    }
                    pickup
                }
                CitizenTask::AnimalWork(work) if Some(c.id) != collector => work.box_pickup(),
                CitizenTask::Planter(crate::planters::PlanterWork { pickup, .. })
                | CitizenTask::Activity(crate::activities::Work { pickup, .. })
                | CitizenTask::Alter(crate::alterations::Work { pickup, .. }) if Some(c.id) != collector => {
                    pickup.and_then(|(source, kind)| source.box_pickup(kind))
                }
                CitizenTask::Fertilize(work) if Some(c.id) != collector => work.box_pickup(),
                CitizenTask::LightFire(work) => work.box_pickup(),
                _ => None,
            };
            if let Some(key) = pickup {
                *graded.entry(key).or_default() += 1;
            }
        }
        let held_food = food::food_holds(self, owner, container, meals, &mut graded);
        self.furniture.iter().enumerate()
            .filter(move |(i, f)| cabinets.is_none_or(|mask| mask[*i]) && f.built && f.owner == owner && !f.unclaimed()
                && container.is_none_or(|id| id == f.id))
            .filter_map(|(fi, f)| Some((fi, f.id, f.storage.as_ref()?)))
            .flat_map(|(fi, id, st)| st.items.iter().enumerate().map(move |(si, it)| (fi, id, si, it)))
            .filter_map(move |(furniture, id, slot, it)| {
                if it.stacks_left == 0 || it.food.expired(self.tick_count) { return None; }
                let kind = it.resource_id();
                if it.build_voxels > 0 {
                    if let Some(n) = partial.get_mut(&(id, kind, it.build_voxels, it.quality)) && *n > 0 {
                        *n -= 1;
                        return None;
                    }
                    return Some(BoxLot {
                        quality: it.quality, furniture, slot, kind,
                        units: 0, portions: 0, opened_reserved: false, build_voxels: it.build_voxels,
                    });
                }
                let food = self.resources.get(kind).meta.food.as_ref();
                let size = food.map_or(1, |f| u32::from(it.food.full_portions(f)));
                let hold = if held_food.is_empty() { None } else { held_food.get(&(id, slot)) };
                let opened_reserved = hold.is_some_and(|h| h.opened);
                let first = if opened_reserved { 0 } else { food.map_or(1, |_| u32::from(it.food.portions)) };
                let total = u32::from(it.stacks_left - 1) * size + first - hold.map_or(0, |h| h.units) * size;
                let (units, free) = available_portions(total, size, graded.get_mut(&(id, kind, it.quality)));
                (free > 0).then(|| BoxLot {
                    quality: it.quality,
                    furniture, slot, kind, units, opened_reserved, build_voxels: 0,
                    portions: if food.is_some() { free } else { 0 },
                })
            })
    }

    //设计器按品质分格，已预约或正在搬运的配件不再计入。
    pub fn fixture_stock_by_quality(&self, owner: u8) -> Vec<[u32; 4]> {
        let mut counts = vec![[0; 4]; self.resources.len()];
        for item in &self.dropped_items {
            if item.reserved_by.is_none() && self.drop_owner(item) == Some(owner) && self.intact_unit(item) {
                counts[item.kind.0 as usize][item.quality as usize - 1] += 1;
            }
        }
        for lot in self.ready_box_units(owner) {
            counts[lot.kind.0 as usize][lot.quality as usize - 1] += lot.units;
        }
        counts
    }

    //查询一项可领实物时只累计该品种，牧场不把在途饲料或账本余额算作库存。
    pub fn physical_units(&self, owner: u8, kind: ResourceId) -> u32 {
        let mut count = 0u32;
        super::visit_sources(self, owner, false, |id, _| id == kind, |offer| {
            count = count.saturating_add(offer.units);
            false
        });
        count
    }

    //一次汇总本城可领的实物，配方共用同一份余额，不混入虚拟账本。
    pub fn physical_stock(&self, owner: u8) -> Vec<u32> {
        let mut counts = vec![0; self.resources.len()];
        super::visit_sources(self, owner, false, |_, _| true, |offer| {
            counts[offer.kind.0 as usize] += offer.units;
            false
        });
        counts
    }

    //大批物料按与库存预览相同的规则逐批核验，整单齐全后倒序扣除货位。
    pub(crate) fn pay_physical_items(&mut self, owner: u8, items: &[(ResourceId, u32)]) -> bool {
        let mut needed = vec![0u32; self.resources.len()];
        for &(kind, count) in items { needed[kind.0 as usize] += count; }
        let mut lots = Vec::new();
        super::visit_sources(self, owner, false, |_, _| true, |offer| {
            let left = &mut needed[offer.kind.0 as usize];
            let take = offer.units.min(*left);
            if take > 0 {
                lots.push((offer.lot, take));
                *left -= take;
            }
            false
        });
        if needed.iter().any(|n| *n > 0) { return false; }
        lots.sort_unstable_by_key(|&(lot, _)| lot);
        for (lot, count) in lots.into_iter().rev() { self.withdraw_lot(lot, count); }
        self.ledger.mark_dirty();
        true
    }
}
