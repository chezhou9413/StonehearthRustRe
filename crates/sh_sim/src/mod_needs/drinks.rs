use crate::{CitizenTask, GameWorld, ResourceId, shop::StoredLot, storage::ItemQuality, work_supplies::{Offer, Source}};

impl GameWorld {
    //开瓶后不再计作可交易、可配料的整件，仍在原货位供居民取用。
    pub(super) fn open_drinks(&self, owner: u8, accepts: impl Fn(ResourceId) -> bool, mut visit: impl FnMut(Offer) -> bool) {
        for (idx, d) in self.dropped_items.iter().enumerate() {
            if d.food.portions == 0 || d.reserved_by.is_some() || d.food.expired(self.tick_count)
                || !accepts(d.kind) || self.drop_owner(d) != Some(owner) { continue; }
            visit(Offer { source: Source::Ground(d.id), kind: d.kind, grade: d.quality, cell: d.cell,
                expiry_order: d.food.expiry_order(), units: 0, voxels: 0, lot: StoredLot::Ground(idx) });
        }
        let closed = self.unavailable_cabinets();
        let reserved: std::collections::HashSet<_> = self.citizens.iter().filter_map(|c| {
            if let CitizenTask::ConsumeNeed(work) = c.task { work.box_pickup() } else { None }
        }).collect();
        for (idx, f) in self.furniture.iter().enumerate() {
            let Some(storage) = &f.storage else { continue };
            if f.owner != owner || !f.built || closed.contains(&f.id) { continue; }
            for (slot, item) in storage.items.iter().enumerate() {
                let kind = item.resource_id();
                if item.food.portions == 0 || item.food.expired(self.tick_count) || !accepts(kind) { continue; }
                if reserved.contains(&(f.id, kind, item.quality)) { continue; }
                visit(Offer { source: Source::Container(f.id, item.quality), kind, grade: item.quality, cell: f.cell,
                    expiry_order: item.food.expiry_order(), units: 0, voxels: 0, lot: StoredLot::Box(idx, slot) });
            }
        }
    }

    //动作完成才开瓶，同柜同品质先喝开封的，再按保质期选择整瓶。
    pub(super) fn pour_drink(&mut self, i: usize, source: Source, kind: ResourceId, count: u16) -> Option<ItemQuality> {
        let c = &self.citizens[i];
        let owner = c.owner;
        let (quality, opened) = match source {
            Source::Ground(id) => {
                let at = self.dropped_items.index_of(id)?;
                let d = &mut self.dropped_items[at];
                if d.kind != kind || d.reserved_by != Some(c.id) || d.food.expired(self.tick_count) { return None; }
                let result = (d.quality, d.food.portions == 0);
                if result.1 { d.food.portions = count; }
                d.food.portions -= 1;
                if d.food.portions == 0 { self.remove_ground_item(at); }
                result
            }
            Source::Container(id, grade) => {
                let idx = self.furniture.iter().position(|f| f.id == id)?;
                let storage = self.furniture[idx].storage.as_ref()?;
                let (slot, item) = storage.items.iter().enumerate().filter(|(_, item)|
                    item.resource_id() == kind && item.quality == grade && item.stacks_left > 0 && !item.food.expired(self.tick_count))
                    .min_by_key(|(_, item)| (item.food.portions == 0, item.food.expiry_order()))?;
                let opened = item.food.portions == 0;
                if opened && !self.reserved_unit_in_box(c, id, kind, grade) { return None; }
                let items = &mut self.furniture[idx].storage.as_mut()?.items;
                let item = &mut items[slot];
                if opened { item.food.portions = count; }
                item.food.portions -= 1;
                if item.food.portions == 0 {
                    item.stacks_left -= 1;
                    if item.stacks_left == 0 { items.swap_remove(slot); }
                }
                (grade, opened)
            }
        };
        self.ledger.mark_dirty();
        if opened { self.workshop_item_used(owner, kind); }
        Some(quality)
    }
}
