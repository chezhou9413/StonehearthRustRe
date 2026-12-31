use sh_assets::i18n::ExpectText as _;
use crate::pathfinder::FastMap;
use crate::resources::{DroppedItem, StockpileSlot};
use crate::entity::{CitizenTask, HaulSource};
use crate::{GameWorld, ResourceId};
use std::collections::{BTreeMap, BTreeSet};

//散货按原数组顺序派发，堆场物资按区域和品种分组。预约、过期和失败冷却在派工时核对。
#[derive(Default)]
pub(crate) struct GroundCargo {
    pub(super) loose: BTreeSet<usize>,
    feed: BTreeSet<usize>,
    pub(super) clearing: BTreeMap<u32, usize>,
    pub(super) stored: FastMap<(u32, ResourceId), BTreeSet<usize>>,
}

impl GroundCargo {
    //同一堆场的实物归属随区域变化，索引不保存城镇编号。
    pub(crate) fn add(&mut self, i: usize, item: &DroppedItem, slots: &[StockpileSlot], resources: &sh_assets::defs::ResourceCatalog) {
        if item.clear_requested_by.is_some() { self.clearing.insert(item.id, i); }
        if let Some(s) = item.stored_slot {
            self.stored.entry((slots[s].zone_id, item.kind)).or_default().insert(i);
        } else {
            self.loose.insert(i);
            if resources.get(item.kind).meta.material_mask.0 & sh_assets::vanilla::MaterialMask::ANIMAL_FEED != 0 {
                self.feed.insert(i);
            }
        }
    }

    //原地入库时转移原有下标，不改变实物编号。
    pub(crate) fn store(&mut self, i: usize, zone: u32, kind: ResourceId) {
        self.loose.remove(&i);
        self.feed.remove(&i);
        self.stored.entry((zone, kind)).or_default().insert(i);
    }

    //留在对应牧场的饲料先给牲畜，玩家指定搬运或清除时仍执行指令。
    pub(super) fn can_haul_loose(&self, world: &GameWorld, i: usize) -> bool {
        let item = &world.dropped_items[i];
        item.ready_for_haul(world.sim_time) && (!self.feed.contains(&i) || world.feed_zone(item).is_none())
    }

    //清掉最后一件货时也撤销整个品种的记录。
    fn remove(&mut self, i: usize, item: &DroppedItem, slots: &[StockpileSlot]) {
        if item.clear_requested_by.is_some() { self.clearing.remove(&item.id); }
        if let Some(s) = item.stored_slot {
            let key = (slots[s].zone_id, item.kind);
            let entries = self.stored.get_mut(&key).expect_text("sim.hauling.stacked_cargo_should_registered");
            entries.remove(&i);
            if entries.is_empty() { self.stored.remove(&key); }
        } else {
            self.loose.remove(&i);
            self.feed.remove(&i);
        }
    }
}

impl GameWorld {
    //营地物资遵循原有拾取限制，本城暂停的散货也能直接恢复。
    pub fn can_loot_directly(&self, owner: u8, item: &DroppedItem) -> bool {
        item.stored_slot.is_none() && item.reserved_by.is_none() && item.loot_requested_by.is_none()
            && item.clear_requested_by.is_none() && match item.camp_loot {
                Some(loot) => loot.lootable,
                None => item.haul_paused && self.drop_owner(item) == Some(owner),
            }
    }

    //只允许撤销本城普通搬运和顺路取件，不打断制作、用餐或清除等预约。
    pub fn can_cancel_item_haul(&self, owner: u8, item: &DroppedItem) -> bool {
        if item.stored_slot.is_some() || item.clear_requested_by.is_some()
            || item.loot_requested_by.is_some_and(|player| player != owner)
            || self.haul_owner(item) != Some(owner) { return false; }
        let Some(worker) = item.reserved_by else { return true };
        let Some(c) = self.citizens.by_id(worker) else { return false };
        let ground = HaulSource::Ground(item.id);
        c.work_player() == owner && (matches!(c.task,
            CitizenTask::HaulPickup { source, .. } | CitizenTask::PickingUp { source, .. } if source == ground)
            || c.haul_stops.iter().any(|s| s.source == Some(ground)))
    }

    //暂停后立即复核工人的行程，释放这件货的取货点和目的地，保留同趟其他货物。
    pub(crate) fn cancel_item_haul(&mut self, owner: u8, id: u32) {
        let Some(i) = self.dropped_items.index_of(id) else { return };
        let item = &self.dropped_items[i];
        if !self.can_cancel_item_haul(owner, item) || !self.terrain_explored_for(owner, item.pos) { return; }
        let worker = item.reserved_by;
        let item = &mut self.dropped_items[i];
        item.loot_requested_by = None;
        item.haul_paused = true;
        self.spatial.layout.items += 1;
        if let Some(w) = worker.and_then(|id| self.citizens.index_of(id))
            && let Some(&mut slot) = self.citizens[w].task.haul_slot_mut() {
            super::recheck(self, w, slot);
        }
    }

    //读档、删区或联机替换物品后，第一次查询才建立目录。普通掉落和取件只改动相关下标。
    pub(super) fn ground_cargo(&self) -> &GroundCargo {
        self.spatial.cargo.get_or_init(|| {
            let mut cargo = GroundCargo::default();
            for (i, item) in self.dropped_items.iter().enumerate() {
                cargo.add(i, item, &self.stockpile_slots, &self.resources);
            }
            sh_assets::profile::count("sim.hauling.number_moving_index_reconstructions", self.dropped_items.len());
            cargo
        })
    }

    //只检查未入库的饲料袋，倒序取件时交换删除不会改变尚未处理的下标。
    pub(crate) fn loose_feed(&self) -> impl Iterator<Item = usize> + '_ {
        self.ground_cargo().feed.iter().rev().copied()
    }

    //仍符合源堆场筛选的物资只允许补给输入箱。
    pub(super) fn stockpile_accepts(&self, zone: u32, kind: ResourceId) -> bool {
        self.stockpile_zones.iter().any(|z| z.id == zone && z.filter.accepts(kind, &self.resources))
    }

    //散货和被原堆场排除的货物均可转入普通仓库。
    pub(crate) fn has_ground_cargo(&self, input: bool) -> bool {
        let cargo = self.ground_cargo();
        cargo.loose.iter().any(|&i| cargo.can_haul_loose(self, i))
            || cargo.stored.iter().any(|(&(zone, kind), entries)| {
                (input || !self.stockpile_accepts(zone, kind)) && entries.iter().any(|&i| {
                    let item = &self.dropped_items[i];
                    item.reserved_by.is_none() && item.haul_retry_at <= self.sim_time
                })
            })
    }

    //按掉落物编号定位，取件前复核归属、预约和物品状态。
    pub(crate) fn ground_index_if(&self, id: u32, accepts: impl FnOnce(&DroppedItem) -> bool) -> Option<usize> {
        self.dropped_items.index_of(id).filter(|&i| accepts(&self.dropped_items[i]))
    }

    //取件、消耗和劫掠共用交换删除，同步尾项的新下标并释放原货位。
    pub(crate) fn remove_ground_item(&mut self, i: usize) -> DroppedItem {
        let item = self.dropped_items.swap_remove(i);
        if let Some(cargo) = self.spatial.cargo.get_mut() {
            cargo.remove(i, &item, &self.stockpile_slots);
            if let Some(last) = self.dropped_items.get(i) {
                cargo.remove(self.dropped_items.len(), last, &self.stockpile_slots);
                cargo.add(i, last, &self.stockpile_slots, &self.resources);
            }
        }
        if let Some(s) = item.stored_slot {
            self.stockpile_slots[s].occupied_by = None;
            self.request_hauling(self.drop_owner(&item).unwrap());
        } else if let Some(loot) = item.camp_loot
            && let Some(camp) = self.enemy_camps.iter_mut().find(|c| c.id == loot.camp)
            && let Some(slot) = camp.store_slots.iter_mut().find(|s| s.item == Some(item.id)) {
            slot.item = None;
        }
        self.spatial.layout.items += 1;
        item
    }
}
