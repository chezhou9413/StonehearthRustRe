use crate::storage::{CarriedItem, ItemAuthor, ItemQuality};
use crate::{BulletinKind, GameWorld, ResourceId};

impl GameWorld {
    //首次打开取消来访倒计时。关窗后移除会话，使重复的关闭消息不会再交货。
    pub(crate) fn set_shop_open(&mut self, owner: u8, id: u32, open: bool) {
        let Some(ti) = self.traders.iter().position(|t| t.id == id && t.owner == owner) else { return };
        if self.traders[ti].opened == open { return; }
        if open {
            if !self.valid_merchant(&self.traders[ti]) { return; }
            if self.traders.iter().any(|t| t.owner == owner && t.opened) { return; }
            self.traders[ti].opened = true;
        } else {
            self.finish_visit(ti);
        }
    }

    //商队来访后未获接待才会自行离开。
    pub(crate) fn step_trader_visits(&mut self, hours: f32) {
        for ti in (0..self.traders.len()).rev() {
            if !self.valid_merchant(&self.traders[ti]) {
                self.finish_visit(ti);
                continue;
            }
            let trader = &mut self.traders[ti];
            if trader.opened { continue; }
            trader.remaining_hours -= hours;
            if trader.remaining_hours <= 0.0 { self.finish_visit(ti); }
        }
    }

    //付款时就创建独立物品，保质期和产地都从这一刻算起。
    pub(super) fn store_purchase(&mut self, ti: usize, kind: ResourceId, quality: ItemQuality, count: u32) {
        let data = self.resources.vanilla.clone();
        for _ in 0..count {
            let mut item = CarriedItem::new(kind, quality, 1);
            if quality != ItemQuality::Normal && let Some(v) = &data {
                let kingdoms = &v.ecology.kingdoms;
                let origin = &kingdoms[self.next_rand_u32() as usize % kingdoms.len()];
                let town = crate::embark::generate_town_name(origin, || self.next_rand_u32());
                item.maker = Some(self.record_author(ItemAuthor::Town(town)));
            }
            item.food = crate::scheduler::fresh_food(self, kind);
            self.traders[ti].escrow.push(item);
        }
    }

    //移除商队公告，将尚未卖回的实物及宠物放到买方营地。
    fn finish_visit(&mut self, ti: usize) {
        let trader = self.traders.remove(ti);
        self.bulletins.retain(|b| b.kind != BulletinKind::Shop || b.ref_id != Some(trader.id));
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        if trader.escrow.is_empty() { return; }
        let [near, far] = self.resources.shop_rules().settings.caravan_delivery_radius;
        self.deliver_trader_goods(trader.owner, trader.escrow, near..=far);
    }

    //交接整件货物时按收货方登记所有权，保留品质、署名和剩余保质期。
    pub(crate) fn place_trade_item(&mut self, owner: u8, cell: glam::IVec3, item: CarriedItem) {
        let at = crate::scheduler::place_owned_resource(self, item.resource_id(), cell, None, Some(owner));
        let drop = &mut self.dropped_items[at];
        drop.quality = item.quality;
        drop.maker = item.maker;
        drop.component_id = item.component_id.or(drop.component_id);
        drop.food = item.food;
        drop.build_voxels = item.build_voxels;
    }

    //商店、回访成交和退货各自在指定范围内分散交付，宠物单独安置。
    pub(super) fn deliver_trader_goods(&mut self, owner: u8, items: Vec<CarriedItem>, radius: std::ops::RangeInclusive<i32>) {
        let cells = self.landing_cells(owner, [*radius.start(), *radius.end()]);
        for (item, cell) in items.into_iter().zip(cells.into_iter().cycle()) {
            let kind = item.resource_id();
            if self.resources.get(kind).meta.pet.is_some() {
                self.deliver_shop_pet(owner, kind, cell);
            } else {
                self.place_trade_item(owner, cell, item);
            }
        }
        self.ledger.mark_dirty();
        self.equipment_dirty = true;
        self.refresh_player_summaries();
    }
}
