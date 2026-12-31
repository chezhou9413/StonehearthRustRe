use sh_assets::i18n::{self as lang, ExpectText as _};
use crate::entity::HaulSource;
use crate::resources::{StockpileFilter, StockpileSlot, StockpileZone};
use crate::GameWorld;
use glam::{IVec2, IVec3};
use std::collections::HashSet;

impl GameWorld {
    //删区、读档或联机替换货位列表后，重新绑定每一层的仓位下标。
    pub(crate) fn rebuild_stockpile_lookup(&mut self) {
        self.spatial.layout.stockpiles += 1;
        self.spatial.cargo.take();
        self.stockpile_lookup.clear();
        self.stockpile_lookup.extend(self.stockpile_slots.iter().enumerate().map(|(i, s)| (s.cell, i)));
    }

    //堆场可落在地形或已完成的楼板上，不能落在水面、脚手架、门洞和梯段上。
    pub fn stockpile_cell_allowed(&self, cell: IVec3) -> bool {
        let IVec3 { x, y, z } = cell;
        let terrain = &self.terrain;
        if y <= 0 || !terrain.in_bounds(x, y, z) || !terrain.fixture_support_at(cell - IVec3::Y)
            || !terrain.get(x, y, z).is_air() || !terrain.is_walkable(x, y, z)
            || terrain.is_ladder(x, y, z) || terrain.is_portal(x, y, z)
            || self.stockpile_lookup.contains_key(&cell) { return false; }
        if self.animal_zone_at(cell) || self.farm_lookup.contains_key(&cell) { return false; }
        !self.construction_at(cell)
    }

    //起点为货物所在格，拖动方向只改变水平范围。
    pub fn stockpile_endpoint(&self, start: IVec3, end: IVec2) -> Option<IVec2> {
        if !self.terrain.in_bounds(start.x, start.y, start.z) { return None; }
        let a = IVec2::new(start.x, start.z);
        let limit = IVec2::splat(i32::from(self.resources.construction_rules().placement.stockpile_max_side) - 1);
        let b = end.clamp(a - limit, a + limit);
        Self::designation_endpoint(a, b, |x, z| self.stockpile_cell_allowed(IVec3::new(x, start.y, z)))
    }

    //预置场景在平坦地面布置整片仓位，不受玩家框选工具的尺寸限制。
    pub fn create_stockpile_rect(&mut self, a: IVec2, b: IVec2) -> usize {
        let Some(y) = self.terrain.surface_y(a.x, a.y).map(|h| h + 1) else { return 0 };
        if !self.terrain.in_bounds(b.x, y, b.y)
            || Self::designation_endpoint(a, b, |x, z| self.stockpile_cell_allowed(IVec3::new(x, y, z))) != Some(b)
        { return 0; }
        let before = self.stockpile_slots.len();
        self.place_stockpile(0, a, b, y);
        self.stockpile_slots.len() - before
    }

    //房主只接受仍与预览一致的完整矩形，拒绝过大、缺少支撑或已被占用的范围。
    pub(crate) fn create_owned_stockpile(&mut self, owner: u8, a: IVec2, b: IVec2, y: i32) -> Option<u32> {
        if self.stockpile_endpoint(IVec3::new(a.x, y, a.y), b) != Some(b) { return None; }
        Some(self.place_stockpile(owner, a, b, y))
    }

    //先建立全部货位，再接收原地散货，避免搬运者把同件物品从一端搬到另一端。
    fn place_stockpile(&mut self, owner: u8, a: IVec2, b: IVec2, y: i32) -> u32 {
        self.spatial.layout.stockpiles += 1;
        let zone_id = self.alloc_entity_id();
        let filter = StockpileFilter::default();
        let number = self.stockpile_zones.len() + 1;
        self.stockpile_zones.push(StockpileZone {
            owner, id: zone_id, name: lang::trf("sim.storage.stockpile", &[format_args!("{number}")]), filter,
        });
        for z in a.y.min(b.y)..=a.y.max(b.y) {
            for x in a.x.min(b.x)..=a.x.max(b.x) {
                let cell = IVec3::new(x, y, z);
                self.stockpile_lookup.insert(cell, self.stockpile_slots.len());
                self.stockpile_slots.push(StockpileSlot { zone_id, cell, occupied_by: None, reserved_by: None });
            }
        }
        self.restock_ground_in_zone(zone_id);
        self.stockpile_opened(owner, filter);
        self.ledger.mark_dirty();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        zone_id
    }

    //只改变实物与货位之间的关联，制作、取餐等已经持有的预约仍指向原实体。
    pub(crate) fn stock_ground_item(&mut self, index: usize) -> bool {
        let d = &self.dropped_items[index];
        if d.haul_paused || d.stored_slot.is_some() || d.food.expired(self.tick_count) { return false; }
        let Some(&si) = self.stockpile_lookup.get(&d.cell) else { return false };
        let slot = &self.stockpile_slots[si];
        if slot.occupied_by.is_some() { return false; }
        let zone = self.stockpile_zones.iter().find(|z| z.id == slot.zone_id).expect_text("sim.storage.cargo_must_belong_registered_dump");
        if self.drop_owner(d) != Some(zone.owner) || !zone.filter.accepts(d.kind, &self.resources) { return false; }
        let slot = &mut self.stockpile_slots[si];
        slot.occupied_by = Some(d.id);
        slot.reserved_by = None;
        let d = &mut self.dropped_items[index];
        d.stored_slot = Some(si);
        d.loot_requested_by = None;
        d.haul_retry_at = 0.0;
        if let Some(cargo) = self.spatial.cargo.get_mut() { cargo.store(index, zone.id, d.kind); }
        true
    }

    //筛选放宽后直接接收格内货物。已安排普通搬运的居民只跳过失效取货点，输入箱仍能补货。
    pub(crate) fn restock_ground_in_zone(&mut self, zone: u32) {
        let mut claimed = HashSet::new();
        for i in 0..self.dropped_items.len() {
            let d = &self.dropped_items[i];
            if d.stored_slot.is_some() || self.stockpile_zone_at(d.cell) != Some(zone) { continue; }
            if self.stock_ground_item(i) && self.dropped_items[i].reserved_by.is_some() {
                claimed.insert(self.dropped_items[i].id);
            }
        }
        if claimed.is_empty() { return; }
        for i in 0..self.citizens.len() {
            let c = &mut self.citizens[i];
            let affected = c.haul_sources().any(|s| matches!(s, HaulSource::Ground(id) if claimed.contains(&id)));
            if affected && let Some(&mut slot) = c.task.haul_slot_mut() {
                crate::hauling::recheck(self, i, slot);
            }
        }
    }

    //拆除和采矿按失去支撑的格子结算，保留共用楼板上的货位。
    pub(crate) fn settle_opened_floors(&mut self, stands: &HashSet<IVec3>, first_new: u32) {
        self.remove_unsupported_snares(stands);
        self.settle_animals(Some(stands));
        let lost: HashSet<_> = stands.iter().filter_map(|cell| {
            let &index = self.stockpile_lookup.get(cell)?;
            (!self.terrain.fixture_support_at(*cell - IVec3::Y)).then_some(index)
        }).collect();
        if !lost.is_empty() { self.remove_stockpile_slots(|i, _| lost.contains(&i)); }
        let mut moved = false;
        //落入虚空的货物会交换删除，倒序处理以免漏掉尾项。
        for i in (0..self.dropped_items.len()).rev() {
            let d = &mut self.dropped_items[i];
            if d.stored_slot.is_some() || (d.id < first_new && !stands.contains(&d.cell)) { continue; }
            let p = d.cell;
            let y = self.terrain.landing_y(p);
            if y == 0 {
                self.remove_ground_item(i);
                moved = true;
                continue;
            }
            if y == p.y { continue; }
            d.cell.y = y;
            d.pos.y = y as f32;
            d.haul_retry_at = 0.0;
            if !self.stock_ground_item(i) && let Some(owner) = self.haul_owner(&self.dropped_items[i]) {
                self.request_hauling(owner);
            }
            moved = true;
        }
        if moved {
            self.spatial.layout.items += 1;
            self.ledger.mark_dirty();
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }
}
