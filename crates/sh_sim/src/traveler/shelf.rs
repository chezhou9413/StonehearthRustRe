use crate::resources::SimEvent;
use crate::shop::affordable_quantity;
use crate::storage::ItemQuality;
use crate::{GameWorld, ResourceId};

//同一货位的可售整件与单价。
struct ShelfLot {
    slot: usize,
    kind: ResourceId,
    quality: ItemQuality,
    price: u32,
    units: u32,
}

//预选本次成交的货位，倒序取货时移除整堆不会打乱剩余下标。
fn pick_lots(rows: impl Iterator<Item = (usize, u32)>, count: u32) -> Vec<(usize, u32)> {
    let mut picked = Vec::new();
    let mut remaining = count;
    if remaining == 0 {
        return picked;
    }

    for (slot, available) in rows {
        let take = available.min(remaining);
        picked.push((slot, take));
        remaining -= take;
        if remaining == 0 {
            break;
        }
    }

    picked.reverse();
    picked
}

impl GameWorld {
    //停用、搬迁或正在拆除的货架不再接单。
    fn sale_shelf(&self, id: u32) -> Option<usize> {
        let fi = self.furniture.iter().position(|f| f.id == id && f.built && !f.should_restock && f.storage.is_some())?;
        let f = &self.furniture[fi];
        let rid = self.resources.find(&f.uri)?;
        (self.resources.get(rid).meta.player_market_stall && !self.fixture_relocating(id)
            && !self.dismantling_fixture(f)).then_some(fi)
    }

    //陈列货架由玩家直接出售货物，召唤商人的摊位不属于这类实体。
    pub fn is_sale_shelf(&self, id: u32) -> bool {
        self.sale_shelf(id).is_some()
    }

    //清单和成交共用本货架的整件余量，先扣除工坊、施工和用餐等预约。
    fn shelf_lots(&self, fi: usize) -> impl Iterator<Item = ShelfLot> + '_ {
        let f = &self.furniture[fi];
        let storage = f.storage.as_ref().unwrap();
        self.available_container_units(f.owner, f.id).filter_map(move |(slot, units)| {
            let item = &storage.items[slot];
            let kind = item.resource_id();
            let quality = item.quality;
            let price = quality.net_worth(&self.resources, self.resources.get(kind).meta.net_worth_gold);
            (price > 0).then_some(ShelfLot { slot, kind, quality, price, units })
        })
    }

    //同种商品按品质分档计价，保留首次陈列顺序。
    pub fn shelf_offers(&self, id: u32) -> Vec<(ResourceId, ItemQuality, u32, u32)> {
        let Some(fi) = self.sale_shelf(id) else { return Vec::new() };
        let mut rows: Vec<(ResourceId, ItemQuality, u32, u32)> = Vec::new();
        for lot in self.shelf_lots(fi) {
            if let Some(row) = rows.iter_mut().find(|r| r.0 == lot.kind && r.1 == lot.quality) {
                row.3 = row.3.saturating_add(lot.units);
            } else {
                rows.push((lot.kind, lot.quality, lot.price, lot.units));
            }
        }
        rows
    }

    //旅客每次点头购买陈列顺序中的第一件可售商品。
    pub(super) fn sell_to_traveler(&mut self, fi: usize) -> bool {
        let Some(fi) = self.sale_shelf(self.furniture[fi].id) else { return false };
        self.settle_shelf_sale(fi, None, 1)
    }

    //联机结算由主机确认买家已落旗，且不能买回自己的商品。
    pub(crate) fn buy_from_shelf(&mut self, buyer: u8, id: u32, kind: ResourceId, quality: ItemQuality, quantity: u16) {
        let Some(fi) = self.sale_shelf(id) else { return };
        if quantity == 0 || self.furniture[fi].owner == buyer
            || !self.players.iter().any(|p| p.player_id == buyer && p.is_camp_placed) { return; }
        self.settle_shelf_sale(fi, Some((buyer, kind, quality)), u32::from(quantity));
    }

    //按同一份货位快照结算，买方能收到的整件数决定实际扣款。
    fn settle_shelf_sale(&mut self, fi: usize, order: Option<(u8, ResourceId, ItemQuality)>, requested: u32) -> bool {
        let owner = self.furniture[fi].owner;
        let seller_gold = self.player_gold(owner);
        let budget = order.map_or(u32::MAX, |(buyer, ..)| self.player_gold(buyer));
        let mut lots = self.shelf_lots(fi).filter(|lot|
            order.is_none_or(|(_, kind, grade)| lot.kind == kind && lot.quality == grade));
        let Some(first) = lots.next() else { return false };
        let limit = affordable_quantity(requested, first.price, budget, seller_gold);
        let rows = std::iter::once((first.slot, first.units)).chain(lots.map(|lot| (lot.slot, lot.units)));
        let plan = pick_lots(rows, limit);
        if plan.is_empty() { return false; }
        let mut sold = Vec::new();
        let storage = self.furniture[fi].storage.as_mut().unwrap();
        for (slot, count) in plan {
            for _ in 0..count { sold.push(storage.take_unit_at(slot, &self.resources)); }
        }
        let cost = sold.len() as u32 * first.price;
        if let Some((buyer, ..)) = order {
            let cells = self.landing_cells(buyer, self.resources.shop_rules().settings.shelf_delivery_radius);
            for (item, cell) in sold.into_iter().zip(cells.into_iter().cycle()) {
                self.place_trade_item(buyer, cell, item);
            }
            self.set_player_gold(buyer, budget - cost);
        }
        self.set_player_gold(owner, seller_gold + cost);
        self.workshop_item_used(owner, first.kind);
        self.ledger.mark_dirty();
        self.equipment_dirty = true;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        self.refresh_player_summaries();
        self.events.push(SimEvent::ShelfSale { pos: self.furniture[fi].pos });
        true
    }
}
