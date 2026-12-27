use sh_assets::i18n::{self as lang, ExpectText as _};
mod stock;

use crate::storage::{CarriedItem, ItemQuality};
use crate::{BulletinKind, GameWorld, PlayerTradeOffer, ResourceId};
use stock::{Needs, Plan};

//先核对两边的余额和货位，再由房主一次交割。
struct Exchange {
    from_gold: u32,
    to_gold: u32,
    from: Plan,
    to: Plan,
}

impl GameWorld {
    //与商店共用品质标识，禁止将未知的品质当作普通商品。
    pub fn trade_item(&self, raw: &str) -> Option<(ResourceId, ItemQuality)> {
        let (id, quality) = if let Some(id) = self.resources.find(raw) {
            (id, ItemQuality::Normal)
        } else {
            let (key, quality) = crate::shop::decode_sale_key(raw)?;
            (self.resources.find(key)?, quality)
        };
        self.resources.get(id).meta.shop_sellable.then_some((id, quality))
    }

    //选货和核对清单只显示未预约且允许流通的货物。
    pub fn trade_stock(&self, owner: u8) -> Vec<[u32; 4]> {
        let mut stock = self.available_fixture_counts(owner);
        for def in &self.resources.items {
            if !def.meta.shop_sellable { stock[def.id.0 as usize] = [0; 4]; }
        }
        stock
    }

    //同一件货物通过不同别名提交时先合并数量，防止重复使用同一库存。
    fn trade_needs(&self, lines: &[(String, u32)]) -> Result<Needs, &'static str> {
        let mut needs = Needs::new();
        for (key, amount) in lines {
            if *amount == 0 { return Err(lang::tr("sim.player_trade.number_transactions_must_greater_than")); }
            let kind = self.trade_item(key).ok_or(lang::tr("sim.player_trade.non_tradable_items_qualities_list"))?;
            let n = needs.entry(kind).or_default();
            *n = n.checked_add(*amount).ok_or(lang::tr("sim.player_trade.quantity_items_exceeded_ceiling"))?;
        }
        Ok(needs)
    }

    //写入提案时统一使用清单里的实体标识，按资源和品质各列一次。
    fn trade_lines(&self, needs: Needs) -> Vec<(String, u32)> {
        needs.into_iter().map(|((id, quality), n)| {
            (crate::shop::encode_sale_key(&self.resources.get(id).uri, quality), n)
        }).collect()
    }

    //双方各自先有足够的付款余额，不能依赖对方即将转来的金币。
    pub fn trade_balances(&self, offer: &PlayerTradeOffer) -> Result<(u32, u32), &'static str> {
        let (from, to) = (offer.from_player, offer.to_player);
        if from == to { return Err(lang::tr("sim.player_trade.please_choose_another_town")); }
        if ![from, to].iter().all(|id| self.players.iter().any(|p| p.player_id == *id && p.is_camp_placed)) {
            return Err(lang::tr("sim.player_trade.both_sides_need_set_up"));
        }
        if offer.offered_items.is_empty() && offer.requested_items.is_empty()
            && offer.offered_gold == 0 && offer.requested_gold == 0 {
            return Err(lang::tr("sim.player_trade.please_select_least_one_object"));
        }
        let a = self.player_gold(from).checked_sub(offer.offered_gold).ok_or(lang::tr("sim.player_trade.s_enough_initiating_gold"))?;
        let b = self.player_gold(to).checked_sub(offer.requested_gold).ok_or(lang::tr("sim.player_trade.s_enough_recipient_gold"))?;
        Ok((a.checked_add(offer.requested_gold).ok_or(lang::tr("sim.player_trade.initiating_gold_exceeded_ceiling"))?,
            b.checked_add(offer.offered_gold).ok_or(lang::tr("sim.player_trade.recipient_s_gold_above_limit"))?))
    }

    //提交和接受提案都按此刻的可用货位复查，等待答复期间不冻结库存。
    fn plan_trade(&self, offer: &PlayerTradeOffer) -> Result<Exchange, &'static str> {
        let (from_gold, to_gold) = self.trade_balances(offer)?;
        let from = Plan::prepare(self, offer.from_player, self.trade_needs(&offer.offered_items)?)
            .ok_or(lang::tr("sim.player_trade.sponsor_s_inventory_insufficient_booked"))?;
        let to = Plan::prepare(self, offer.to_player, self.trade_needs(&offer.requested_items)?)
            .ok_or(lang::tr("sim.player_trade.receiving_party_understocked_booked"))?;
        Ok(Exchange { from_gold, to_gold, from, to })
    }

    //来信与成交回执都列出准确的品质、数量和金币。
    fn trade_description(&self, goods: &[(String, u32)], gold: u32) -> String {
        let mut parts = Vec::new();
        if gold > 0 { parts.push(lang::trf("sim.player_trade.gold", &[format_args!("{gold}")])); }
        for (key, n) in goods {
            let (id, quality) = self.trade_item(key).expect_text("sim.player_trade.transactions_reconciled");
            parts.push(format!("{}（{}）×{n}", self.resources.get(id).display_name, quality.label()));
        }
        if parts.is_empty() { lang::tr("sim.player_trade.none").to_owned() } else { parts.join(lang::tr("ui.common.list_separator")) }
    }

    //只向相关城镇报告处理结果。
    fn trade_notice(&mut self, owner: u8, title: &str, message: String) {
        self.push_bulletin(BulletinKind::Info, title.to_owned(), message, None, Vec::new());
        self.bulletins[0].recipient = Some(owner);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //提案只在通过双方库存校验后进入收件箱。
    pub fn create_player_trade(&mut self, from_player: u8, to_player: u8, offered_items: Vec<(String, u32)>,
        offered_gold: u32, requested_items: Vec<(String, u32)>, requested_gold: u32) {
        let mut offer = PlayerTradeOffer {
            id: 0, from_player, to_player, offered_items, offered_gold, requested_items, requested_gold, accepted: None,
        };
        if let Err(reason) = self.plan_trade(&offer) {
            self.trade_notice(from_player, lang::tr("sim.player_trade.proposal_sent"), reason.to_owned());
            return;
        }
        offer.offered_items = self.trade_lines(self.trade_needs(&offer.offered_items).unwrap());
        offer.requested_items = self.trade_lines(self.trade_needs(&offer.requested_items).unwrap());
        if self.pending_trades.iter().any(|t| t.from_player == from_player && t.to_player == to_player
            && t.accepted.is_none() && t.offered_gold == offered_gold && t.requested_gold == requested_gold
            && t.offered_items == offer.offered_items && t.requested_items == offer.requested_items) {
            self.trade_notice(from_player, lang::tr("sim.player_trade.proposal_sent"), lang::tr("sim.player_trade.same_proposal_pending").to_owned());
            return;
        }
        offer.id = self.alloc_entity_id();
        let from = self.players.iter().find(|p| p.player_id == from_player).unwrap();
        let give = self.trade_description(&offer.offered_items, offered_gold);
        let ask = self.trade_description(&offer.requested_items, requested_gold);
        self.push_bulletin(BulletinKind::TradeOffer, lang::message("sim.player_trade.trade_proposals", &[format_args!("{}", from.town_name)]),
            lang::message("sim.player_trade.we_deliver_we_got", &[format_args!("{ask}"), format_args!("{give}")]), Some(offer.id), vec!["i18n(sim.player_trade.accept_trade)".to_owned(), "i18n(sim.player_trade.decline)".to_owned()]);
        self.bulletins[0].recipient = Some(to_player);
        self.pending_trades.push(offer);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //货架销售和城镇互换都将原件交到收货方旗帜附近。
    pub(crate) fn receive_trade(&mut self, owner: u8, items: Vec<CarriedItem>, radius: [i32; 2]) {
        if items.is_empty() { return; }
        let cells = self.landing_cells(owner, radius);
        for (item, cell) in items.into_iter().zip(cells.into_iter().cycle()) {
            crate::scheduler::place_owned_item(self, item, cell, None, Some(owner));
        }
    }

    //收件人可以答复，发件人只能撤回。核对失败时提案保留，等补货后再处理。
    pub fn respond_player_trade(&mut self, sender: u8, trade_id: u32, accept: bool) {
        let Some(i) = self.pending_trades.iter().position(|t| t.id == trade_id && t.accepted.is_none()) else { return };
        let offer = &self.pending_trades[i];
        let (from, to) = (offer.from_player, offer.to_player);
        if sender != to && (sender != from || accept) { return; }
        if accept {
            let plan = match self.plan_trade(offer) {
                Ok(plan) => plan,
                Err(reason) => {
                    self.trade_notice(to, lang::tr("sim.player_trade.transaction_still_pending"), lang::trf("sim.player_trade.goods_coins_both_sides_were", &[format_args!("{reason}")]));
                    return;
                }
            };
            let give = self.trade_description(&offer.offered_items, offer.offered_gold);
            let ask = self.trade_description(&offer.requested_items, offer.requested_gold);
            let (a, b) = Plan::exchange(self, plan.from, plan.to);
            self.set_player_gold(from, plan.from_gold);
            self.set_player_gold(to, plan.to_gold);
            let radius = self.resources.vanilla.as_ref()
                .expect_text("sim.player_trade.camps_loaded_material_delivered_range").embark.pack_radius;
            self.receive_trade(to, a, radius);
            self.receive_trade(from, b, radius);
            self.ledger.mark_dirty();
            self.equipment_dirty = true;
            self.refresh_player_summaries();
            self.trade_notice(from, lang::tr("sim.player_trade.transaction_complete"), lang::trf("sim.player_trade.delivery_copy", &[format_args!("{give}"), format_args!("{ask}")]));
            self.trade_notice(to, lang::tr("sim.player_trade.transaction_complete"), lang::trf("sim.player_trade.delivery_copy", &[format_args!("{ask}"), format_args!("{give}")]));
        } else {
            let town = self.players.iter().find(|p| p.player_id == sender).unwrap();
            if sender == from {
                self.trade_notice(to, lang::tr("sim.player_trade.trade_proposal_withdrawn"), lang::trf("sim.player_trade.we_ve_withdrawn_proposal", &[format_args!("{}", town.town_name)]));
            } else {
                self.trade_notice(from, lang::tr("sim.player_trade.trade_proposal_accepted"), lang::trf("sim.player_trade.i_turned_down_proposal", &[format_args!("{}", town.town_name)]));
            }
        }
        self.pending_trades.remove(i);
        self.bulletins.retain(|b| b.kind != BulletinKind::TradeOffer || b.ref_id != Some(trade_id));
    }

    //删除城镇时只清理关联的玩家来信，商人的回访邀请保留。
    pub(crate) fn clear_player_trades(&mut self, owner: u8) {
        self.pending_trades.retain(|t| t.from_player != owner && t.to_player != owner);
        self.bulletins.retain(|b| b.kind != BulletinKind::TradeOffer
            || b.ref_id.is_none_or(|id| self.pending_trades.iter().any(|t| t.id == id)));
    }
}
