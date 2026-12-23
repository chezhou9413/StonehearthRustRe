use crate::resources::DroppedItem;
use crate::storage::CarriedItem;
use glam::Vec3;
use sh_assets::defs::ResourceId;

use crate::multiplayer::PlayerId;
use crate::world::GameWorld;

impl GameWorld {
    //以最近的已扎营城镇划分地表领地，等距边界稳定归属较小的玩家编号。
    pub fn territory_at(&self, pos: Vec3) -> PlayerId {
        if self.players.len() <= 1 {
            return 0;
        }
        self.players
            .iter()
            .filter(|p| p.is_camp_placed)
            .min_by_key(|p| {
                let dx = pos.x - p.camp_center[0];
                let dz = pos.z - p.camp_center[2];
                ((dx * dx + dz * dz).to_bits(), p.player_id)
            })
            .map_or(0, |p| p.player_id)
    }

    //先排除敌营物资，再按仓区、采收指令或领地划分玩家库存。
    pub fn drop_owner(&self, item: &DroppedItem) -> Option<PlayerId> {
        if item.camp_loot.is_some() { return None; }
        if self.players.len() <= 1 {
            return Some(0);
        }
        let owner = item.stored_slot
            .and_then(|idx| self.stockpile_slots.get(idx))
            .and_then(|slot| self.stockpile_zones.iter().find(|z| z.id == slot.zone_id))
            .map(|z| z.owner)
            .or(item.harvest_owner);
        Some(owner.unwrap_or_else(|| self.territory_at(item.pos)))
    }

    //拾取标记只授予搬运权，工坊和工地仍需等工人取回实物。
    pub fn haul_owner(&self, item: &DroppedItem) -> Option<PlayerId> {
        self.drop_owner(item).or(item.loot_requested_by)
    }

    //模拟每步只读取等级，避免为移动和生产复制祝福文字。
    pub fn city_tier(&self, owner: u8) -> u8 {
        if owner == 0 { return self.town_progression.tier; }
        self.players.iter().find(|p| p.player_id == owner).map_or(1, |p| p.town_tier)
    }

    //账本物品归属各自城镇，实体货物使用仓区或箱柜的所有者。
    pub(crate) fn reserve_count(&self, owner: u8, key: &str) -> u32 {
        if owner == 0 {
            return self.crafted_items.get(key).copied().unwrap_or(0);
        }
        self.players
            .iter()
            .find(|p| p.player_id == owner)
            .and_then(|p| p.reserve_items.get(key))
            .copied()
            .unwrap_or(0)
    }

    //返回权威账目中的同一个条目，供制作、消耗与转职结算；玩家已被移除时安全回退避免 panic。
    pub(crate) fn reserve_entry(&mut self, owner: u8, key: &str) -> &mut u32 {
        if owner != 0
            && let Some(idx) = self.players.iter().position(|p| p.player_id == owner)
        {
            return self.players[idx].reserve_items.entry(key.to_owned()).or_default();
        }
        self.crafted_items.entry(key.to_owned()).or_default()
    }

    //本城在堆场、散货及箱柜中尚可领取的单位数。
    pub(crate) fn owned_count(&self, owner: u8, kind: ResourceId) -> u32 {
        self.owned_units(owner, |r| r == kind)
    }

    //配方的材质条件与精确品种共用城镇归属和可领取规则。
    pub(crate) fn owned_units(&self, owner: u8, accepts: impl Fn(ResourceId) -> bool) -> u32 {
        let ground = self.dropped_items.iter()
            .filter(|d| d.reserved_by.is_none() && accepts(d.kind)
                && self.drop_owner(d) == Some(owner) && self.intact_unit(d))
            .count() as u32;
        ground + self.free_box_items(owner).filter(|lot| accepts(lot.kind)).map(|lot| lot.units).sum::<u32>()
    }

    //种子和补剂只消耗选中的实物。箱柜按容器、品质和制作者定位，已预约的份额不可取用。
    pub(crate) fn consume_selected_item(&mut self, owner: u8, kind: ResourceId,
                                        source: crate::installation::StockSelection) -> bool {
        use crate::installation::{ItemSource, StockSelection};
        use crate::shop::StoredLot;
        let accepts = |item, quality| match source {
            StockSelection::Exact(selected) => selected == item,
            StockSelection::Quality(q) => q == quality,
        };
        let ground = self.dropped_items.iter().position(|d| d.kind == kind && d.reserved_by.is_none()
            && accepts(ItemSource::Ground(d.id), d.quality) && self.drop_owner(d) == Some(owner) && self.intact_unit(d));
        let lot = ground.map(StoredLot::Ground).or_else(|| {
            self.free_box_items(owner).filter(|lot| lot.kind == kind && lot.units > 0).find_map(|lot| {
                let f = &self.furniture[lot.furniture];
                let maker = f.storage.as_ref()?.items[lot.slot].maker;
                accepts(ItemSource::Container(f.id, lot.quality, maker), lot.quality)
                    .then_some(StoredLot::Box(lot.furniture, lot.slot))
            })
        });
        if let Some(lot) = lot {
            self.withdraw_lot(lot, 1);
            self.ledger.mark_dirty();
        }
        lot.is_some()
    }

    //领取单件成品时保留品质、署名和保质期，并释放原货位。
    pub(crate) fn take_owned_item(&mut self, owner: u8, kind: ResourceId) -> Option<CarriedItem> {
        let stock = self.free_box_items(owner).find(|lot| lot.kind == kind && lot.units > 0);
        if let Some(lot) = stock {
            let st = self.furniture[lot.furniture].storage.as_mut().unwrap();
            let item = st.take_unit_at(lot.slot, &self.resources);
            self.workshop_item_used(owner, kind);
            self.ledger.mark_dirty();
            return Some(item);
        }
        let at = self.dropped_items.iter().position(|d| d.kind == kind && d.reserved_by.is_none()
            && self.drop_owner(d) == Some(owner) && self.intact_unit(d))?;
        let d = self.remove_ground_item(at);
        self.workshop_item_used(owner, kind);
        self.ledger.mark_dirty();
        Some(d.as_carried())
    }

}
