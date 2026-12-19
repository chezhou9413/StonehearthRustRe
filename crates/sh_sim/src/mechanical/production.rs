use std::collections::BTreeMap;
use sh_assets::{mechanical::Process, native::abi};
use crate::{GameWorld, ResourceId, scheduler::fresh_food, storage::{CarriedItem, ItemQuality}};
use super::{Circuit, PERIOD, process};

//只在本轮借用货位，提交前不改变物品下标。已由居民预约的数量不进入余量表。
struct Lot {
    slot: usize,
    free: u32,
    consumed: u32,
}

#[derive(Default)]
struct Bin {
    inputs: BTreeMap<ResourceId, Vec<Lot>>,
    room: usize,
    outputs: Vec<(ResourceId, u16)>,
}

//一个城镇共用一次可领取实物盘点，各连通组独立使用所属的柜子。
#[derive(Default)]
pub(super) struct Stock {
    bins: BTreeMap<usize, Bin>,
    targets: Vec<u32>,
}

impl Stock {
    //只有设了维持库存的配方才统计全城同类成品。
    pub(super) fn new(world: &GameWorld, owner: u8, circuits: &[Circuit]) -> Self {
        let mut stock = Self::default();
        for net in circuits.iter().filter(|c| !c.processors.is_empty()) {
            for &i in net.sources.iter().chain(&net.sinks) {
                let room = world.furniture[i].storage.as_ref().unwrap().free_slots();
                stock.bins.entry(i).or_default().room = room;
            }
            if stock.targets.is_empty() && net.processors.iter().any(|&i|
                process(world, i).maintain.is_some()) {
                stock.targets = world.physical_stock(owner);
            }
        }
        if !stock.bins.is_empty() {
            for lot in world.free_box_items(owner).filter(|lot| lot.units != 0) {
                if let Some(bin) = stock.bins.get_mut(&lot.furniture) {
                    bin.inputs.entry(lot.kind).or_default().push(Lot {
                        slot: lot.slot, free: lot.units, consumed: 0,
                    });
                }
            }
        }
        stock
    }

    //设备有料、有出货位才分配动力。高优先级设备受阻时允许下一台工作。
    pub(super) fn allocate(&mut self, world: &mut GameWorld, net: &Circuit, supply: u64, changed: &mut bool) -> u64 {
        let mut used = 0;
        for &i in &net.processors {
            let f = &world.furniture[i];
            let p = process(world, i);
            let d = f.mechanical.as_ref().unwrap();
            let mut progress = d.progress;
            let mut partial = d.partial;
            let mut received = 0;
            let mut completed = false;
            let status = if f.reserved_by.is_some() || world.bench_order(f.id).is_some() {
                abi::MACHINE_BUSY
            } else if p.maintain.is_some_and(|n| self.targets[p.product.0.0 as usize] >= n) {
                abi::MACHINE_SATISFIED
            } else if u64::from(p.min_power) > supply - used {
                abi::MACHINE_NO_POWER
            } else if !self.has_inputs(net, p) {
                abi::MACHINE_NO_INPUT
            } else if !self.has_room(world, net, p) {
                abi::MACHINE_NO_SPACE
            } else {
                received = u64::from(p.power).min(supply - used) as u16;
                used += u64::from(received);
                //按实际功率折算工时，未满一步的余量保留到下轮。
                let work = u32::from(partial) + PERIOD * u32::from(received);
                progress = progress.saturating_add(work / u32::from(p.power));
                partial = (work % u32::from(p.power)) as u16;
                completed = progress >= p.ticks;
                if completed { progress = 0; partial = 0; }
                self.reserve(world, net, p, completed);
                abi::MACHINE_RUNNING
            };
            let d = world.furniture[i].mechanical.as_mut().unwrap();
            *changed |= completed || d.progress != progress || d.status != status
                || d.received != received || d.partial != partial;
            d.received = received;
            d.partial = partial;
            d.progress = progress;
            d.status = status;
            d.completed += u64::from(completed);
        }
        used
    }

    //定义中同一物品仅一行，可分摊到同网的多个输入箱。
    fn has_inputs(&self, net: &Circuit, p: &Process) -> bool {
        p.inputs.iter().all(|(kind, count)| {
            let mut left = u32::from(*count);
            for &i in &net.sources {
                if let Some(lots) = self.bins[&i].inputs.get(kind) {
                    for lot in lots {
                        left = left.saturating_sub(lot.free);
                        if left == 0 { return true; }
                    }
                }
            }
            false
        })
    }

    //输出保留已有的筛选条件和在途货位。不能利用尚未消耗的输入提前腾空。
    fn has_room(&self, world: &GameWorld, net: &Circuit, p: &Process) -> bool {
        let (kind, count) = p.product;
        let mut left = usize::from(count);
        for &i in &net.sinks {
            if world.furniture[i].storage.as_ref().unwrap().accepts(kind, &world.resources) {
                left = left.saturating_sub(self.bins[&i].room);
                if left == 0 { return true; }
            }
        }
        false
    }

    //仅预占本轮额度，下一轮重新核对居民的实际预约。完工时才记入本轮提交清单。
    fn reserve(&mut self, world: &GameWorld, net: &Circuit, p: &Process, completed: bool) {
        for &(kind, count) in &p.inputs {
            let mut left = u32::from(count);
            for i in &net.sources {
                let Some(lots) = self.bins.get_mut(i).unwrap().inputs.get_mut(&kind) else { continue };
                for lot in lots {
                    let used = lot.free.min(left);
                    lot.free -= used;
                    left -= used;
                    if completed { lot.consumed += used; }
                    if left == 0 { break; }
                }
                if left == 0 { break; }
            }
        }
        let (kind, mut left) = p.product;
        if let Some(n) = self.targets.get_mut(kind.0 as usize) { *n = n.saturating_add(left.into()); }
        for &i in &net.sinks {
            let bin = self.bins.get_mut(&i).unwrap();
            if bin.room == 0 || !world.furniture[i].storage.as_ref().unwrap().accepts(kind, &world.resources) { continue; }
            let count = bin.room.min(usize::from(left)) as u16;
            bin.room -= usize::from(count);
            if completed { bin.outputs.push((kind, count)); }
            left -= count;
            if left == 0 { break; }
        }
    }

    //倒序取件避免交换删除影响待扣货位。成品沿用原料保鲜、单件组件和仓库通知机制。
    pub(super) fn commit(self, world: &mut GameWorld, owner: u8) {
        for (i, bin) in self.bins {
            let mut spent: Vec<_> = bin.inputs.into_values().flatten().filter(|lot| lot.consumed != 0).collect();
            spent.sort_unstable_by_key(|lot| std::cmp::Reverse(lot.slot));
            let refill = !spent.is_empty();
            for lot in spent {
                for _ in 0..lot.consumed {
                    let item = world.furniture[i].storage.as_mut().unwrap().take_unit_at(lot.slot, &world.resources);
                    world.workshop_item_used(owner, item.resource_id());
                }
            }
            if !bin.outputs.is_empty() { world.request_hauling(owner); }
            for (kind, count) in bin.outputs {
                for _ in 0..count {
                    let mut item = CarriedItem::new(kind, ItemQuality::Normal, 1);
                    item.food = fresh_food(world, kind);
                    if world.resources.get(kind).tracked_object {
                        item.component_id = std::num::NonZeroU32::new(world.alloc_entity_id());
                    }
                    world.furniture[i].storage.as_mut().unwrap().items.push(item);
                }
                if world.resources.get(kind).meta.equipment.is_some() { world.equipment_dirty = true; }
                world.workshop_stock_added(owner, kind);
                world.ledger.mark_dirty();
            }
            if refill {
                world.ledger.mark_dirty();
                world.cabinet_opened(i);
            }
        }
    }
}
