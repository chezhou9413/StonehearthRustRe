use sh_assets::i18n as lang;
use std::collections::BTreeMap;
mod lifecycle;
mod market;
mod history;
pub use history::{TradeArtisan, TradeTown};
mod preferences;
pub use preferences::{MarketChoice, MarketNotice, MarketPreferences, MarketPriority};
mod merchant;
mod pricing;
pub(crate) use pricing::{affordable_quantity, decode_sale_key};
mod returning;
mod schedule;
mod stock;
mod assortment;
mod displays;
pub(crate) use displays::StallDisplay;
pub(crate) use schedule::Caravans;

use crate::ecology::TraderVisit;
use crate::jobs::JobId;
use crate::storage::ItemQuality;
use crate::world::GameWorld;
use crate::ResourceId;

//按品种与品质分别合并已入库的完整物品。
pub struct SaleOffer<'a> {
    pub wanted_left: u32,
    pub price_percent: u16,
    pub key: &'a str,
    pub name: &'a str,
    pub quality: ItemQuality,
    pub available: u32,
    pub unit_price: u32,
}

//将资源键与品质编码为交易指令字符串（普通品质保持原键，精良及以上追加 @品质号）
pub fn encode_sale_key(key: &str, quality: ItemQuality) -> String {
    if quality == ItemQuality::Normal {
        key.to_owned()
    } else {
        format!("{key}@{}", quality as u8)
    }
}

//同一批次按倒序扣除，移走末尾元素时不改变前面货物的下标。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum StoredLot {
    Ground(usize),
    Box(usize, usize),
}

//商店可以收购账面成品和实物。
enum Stock {
    Stored(StoredLot),
    Escrow(usize, usize),
    Reserve(String),
}

impl GameWorld {
    //多人游戏中房主的实时余额由世界维护，其他玩家使用各自账本。
    pub fn shop_gold(&self, owner: u8) -> u32 {
        self.player_gold(owner)
    }

    //商店和试炼共用箱柜的公开属性，交易时另查预约与物品完整性。
    pub(crate) fn public_stock_storage(&self, uri: &str) -> bool {
        self.resources.find(uri).and_then(|id| self.resources.get(id).meta.storage.as_ref())
            .is_none_or(|storage| storage.sale_storage)
    }

    //堆场与公共仓储里可直接交付的货物，商人暂存区单独处理。
    pub(crate) fn visit_stored_stock(
        &self,
        owner: u8,
        mut visit: impl FnMut(ResourceId, ItemQuality, u32, StoredLot),
    ) {
        for (idx, d) in self.dropped_items.iter().enumerate() {
            if d.stored_slot.is_some() && d.reserved_by.is_none() && self.drop_owner(d) == Some(owner) && self.intact_unit(d) {
                visit(d.kind, d.quality, 1, StoredLot::Ground(idx));
            }
        }
        for lot in self.ready_box_units(owner) {
            if !self.public_stock_storage(&self.furniture[lot.furniture].uri) { continue; }
            visit(lot.kind, lot.quality, lot.units, StoredLot::Box(lot.furniture, lot.slot));
        }
    }

    //整批交货从后向前扣除，保证尚未处理的货位下标仍然有效。
    pub(crate) fn withdraw_lot(&mut self, lot: StoredLot, n: u32) {
        match lot {
            StoredLot::Ground(idx) => {
                let item = self.remove_ground_item(idx);
                self.workshop_item_used(self.drop_owner(&item).unwrap(), item.kind);
            }
            StoredLot::Box(fi, idx) => {
                let st = self.furniture[fi].storage.as_mut().unwrap();
                let kind = st.items[idx].resource_id();
                st.items[idx].stacks_left -= n as u16;
                if st.items[idx].stacks_left == 0 {
                    st.items.swap_remove(idx);
                }
                self.workshop_item_used(self.furniture[fi].owner, kind);
            }
        }
    }

    //列表和实际成交共用同一套库存筛选，商店还会检查各品种的出售权限。
    fn visit_sale_stock<'a>(
        &'a self,
        owner: u8,
        mut visit: impl FnMut(&'a str, ItemQuality, u32, Stock),
    ) {
        //优先卖回刚买到的同档商品，减少来回搬运。
        for (ti, trader) in self.traders.iter().enumerate().filter(|(_, t)| t.owner == owner) {
            for (slot, item) in trader.escrow.iter().enumerate() {
                let def = self.resources.get(item.resource_id());
                if def.meta.shop_sellable && !item.food.expired(self.tick_count) {
                    visit(&def.key, item.quality, 1, Stock::Escrow(ti, slot));
                }
            }
        }
        self.visit_stored_stock(owner, |id, quality, n, lot| {
            let def = self.resources.get(id);
            if def.meta.shop_sellable {
                visit(&def.key, quality, n, Stock::Stored(lot));
            }
        });
        self.visit_free_accounts(owner, |account, kind, free| {
            if account.starts_with("unlocked:") { return; }
            let key = if let Some(id) = kind {
                let def = self.resources.get(id);
                if !def.meta.shop_sellable { return; }
                def.key.as_str()
            } else {
                account
            };
            visit(key, ItemQuality::Normal, free, Stock::Reserve(account.to_owned()));
        });
    }

    //商店和远征的普通物资按同一份可出售库存计数。
    pub(crate) fn sale_counts(&self, owner: u8) -> BTreeMap<(&str, ItemQuality), u32> {
        let mut counts = BTreeMap::new();
        self.visit_sale_stock(owner, |key, quality, n, _| {
            let total = counts.entry((key, quality)).or_insert(0u32);
            *total = total.saturating_add(n);
        });
        counts
    }

    //相同物品按品质稳定排序，避免成交后点击目标跳动。
    pub fn shop_sales<'a>(&'a self, owner: u8, trader: &TraderVisit) -> Vec<SaleOffer<'a>> {
        if trader.owner != owner || trader.remaining_hours <= 0.0 || !self.valid_merchant(trader) { return Vec::new(); }
        let counts = self.sale_counts(owner);
        counts
            .into_iter()
            .filter_map(|((key, quality), available)| {
                let (unit_price, wanted_left, price_percent) = self.sale_price(trader, key, quality)?;
                let name = self
                    .resources
                    .find(key)
                    .map_or(key, |id| self.resources.get(id).display_name.as_str());
                Some(SaleOffer {
                    wanted_left,
                    price_percent,
                    key,
                    name,
                    quality,
                    available,
                    unit_price,
                })
            })
            .collect()
    }

    //商队可部分收购，欢送结束时则按同档整行扣货，库存不足时该行原封保留。
    pub(crate) fn withdraw_sale_stock(
        &mut self, owner: u8, key: &str, quality: ItemQuality, limit: u32, require_full: bool,
    ) -> u32 {
        let mut lots = Vec::new();
        let mut left = limit;
        self.visit_sale_stock(owner, |k, q, n, lot| {
            if k == key && q == quality && left > 0 && n > 0 {
                let take = n.min(left);
                lots.push((lot, take));
                left -= take;
            }
        });
        if require_full && left > 0 { return 0; }
        for (lot, n) in lots.into_iter().rev() {
            match lot {
                Stock::Stored(source) => self.withdraw_lot(source, n),
                Stock::Escrow(ti, slot) => {
                    let item = self.traders[ti].escrow.swap_remove(slot);
                    self.workshop_item_used(owner, item.resource_id());
                }
                Stock::Reserve(account) => self.consume_reserve(owner, &account, n),
            }
        }
        limit - left
    }

    //交易双方的库存和余额按同一笔实际成交数量结算。
    pub(crate) fn execute_shop_transaction(
        &mut self,
        owner: u8,
        trader_id: u32,
        buy: bool,
        raw_key: &str,
        count: u32,
    ) -> Option<(u32, u32)> {
        if count == 0 {
            return None;
        }
        let (key, quality) = decode_sale_key(raw_key)?;
        if !self.players.iter().any(|p| p.player_id == owner && p.is_camp_placed) {
            return None;
        }
        let Some(ti) = self
            .traders
            .iter()
            .position(|t| t.id == trader_id && t.owner == owner && t.opened && t.remaining_hours > 0.0)
        else {
            return None;
        };
        let gold = self.shop_gold(owner);
        let trader = &self.traders[ti];
        if !self.valid_merchant(trader) { return None; }
        let cash = trader.shopkeeper_gold;
        let (balance, units) = if buy {
            let idx = trader.items.iter().position(|it| it.key == key && it.quality == quality)?;
            let offer = &trader.items[idx];
            let price = offer.buy_price(&self.resources);
            let offer_quality = offer.quality;
            let limit = affordable_quantity(count.min(offer.stock), price, gold, cash);
            if limit == 0 { return None; }
            let kind = if let Some(ji) = offer.is_talisman_job {
                let job = JobId::from_index(&self.resources, ji as usize)?;
                self.physical_talisman_res(owner, job)
            } else {
                self.resources.find(key)
            };
            let Some(kind) = kind else {
                log::warn!("{}", lang::trf("sim.shop.shop_delivery_failed_unregistered_goods", &[format_args!("{key}")]));
                return None;
            };
            self.store_purchase(ti, kind, offer_quality, limit);
            let trader = &mut self.traders[ti];
            trader.items[idx].stock -= limit;
            trader.shopkeeper_gold += limit * price;
            (gold - limit * price, limit)
        } else {
            let (limit, _, _) = self.shop_sale_quote(trader, key, quality, count);
            if limit == 0 { return None; }
            let sold = self.withdraw_sale_stock(owner, key, quality, limit, false);
            if sold == 0 { return None; }
            let paid = self.settle_sale(ti, key, quality, sold);
            (gold + paid, sold)
        };
        self.set_player_gold(owner, balance);
        self.record_town_trade(owner, buy, gold.abs_diff(balance));
        self.ledger.mark_dirty();
        self.equipment_dirty = true;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        self.refresh_player_summaries();
        Some((units, gold.abs_diff(balance)))
    }
}
