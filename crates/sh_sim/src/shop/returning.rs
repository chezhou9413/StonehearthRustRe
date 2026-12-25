use sh_assets::i18n::ExpectText as _;
mod notice;
mod quote;
mod campaign;

use crate::storage::{CarriedItem, ItemQuality};
use crate::{GameWorld, ResourceId};
use serde::{Deserialize, Serialize};

//承诺时不扣货。商人回来后先收齐整批，等玩家作最后决定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    Offer,
    Waiting,
    Ready,
    Short,
}

//同城可以同时等候多位商人，按公告编号分别答复。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct ReturnTrade {
    key: String,
    campaign: Option<(String, u16)>,
    want: ResourceId,
    count: u32,
    days: u32,
    reward: ResourceId,
    amount: u32,
    timeout: f32,
    phase: Phase,
    hours: f32,
    bulletin: u32,
    held: Vec<CarriedItem>,
}

impl ReturnTrade {
    //回访只取未被其他工作占用的整件，货量不足则全部留在原处。
    fn arrive(&mut self, world: &mut GameWorld, owner: u8) {
        self.phase = Phase::Short;
        self.hours = self.timeout;
        if world.owned_count(owner, self.want) >= self.count {
            for _ in 0..self.count {
                let item = world.take_owned_item(owner, self.want).expect_text("sim.shop.revisit_match_quantity_goods_received");
                self.held.push(item);
            }
            self.phase = Phase::Ready;
            world.equipment_dirty = true;
            world.refresh_player_summaries();
        }
        self.post(world, owner);
    }

    //未成交的原物连同品质、署名、食物到期时间一起放回城镇。
    fn refund(self, world: &mut GameWorld, owner: u8) {
        if let Some((key, _)) = &self.campaign { world.close_trade_campaign_offer(owner, key, 0); }
        if !self.held.is_empty() { world.deliver_trader_goods(owner, self.held, 0..=20); }
    }

    //交付时才创建报酬，已预交的货物随本次成交一起消耗。
    fn complete(self, world: &mut GameWorld, owner: u8) {
        if let Some((key, points)) = &self.campaign { world.close_trade_campaign_offer(owner, key, *points); }
        let id = self.reward;
        let mut items = Vec::new();
        for _ in 0..self.amount {
            let food = crate::scheduler::fresh_food(world, id);
            items.push(CarriedItem { food, ..CarriedItem::new(id, ItemQuality::Normal, 1) });
        }
        world.deliver_trader_goods(owner, items, 1..=3);
    }
}

impl GameWorld {
    //保留回访商人暂存的实物身份，拒绝交易时仍可原样退回。
    pub(crate) fn return_trade_items(&self) -> impl Iterator<Item = &CarriedItem> {
        self.towns.iter().flat_map(|town| &town.caravans.offers).flat_map(|offer| &offer.held)
    }

    //回访当天检查库存，首访和回访的答复窗口分别倒计时。
    pub(super) fn step_return_trades(&mut self, owner: u8, hours: f32) {
        let mut trades = std::mem::take(&mut self.town_mut(owner).caravans.offers);
        for i in (0..trades.len()).rev() {
            let trade = &mut trades[i];
            trade.hours -= hours;
            if trade.hours > 0.0 { continue; }
            self.bulletins.retain(|b| b.id != trade.bulletin);
            if trade.phase == Phase::Waiting {
                trade.arrive(self, owner);
            } else {
                self.depart_visitors(owner, trade.bulletin, false);
                trades.remove(i).refund(self, owner);
            }
        }
        self.town_mut(owner).caravans.offers = trades;
    }

    //报价和回访使用不同的公告编号，重复点击不会重复扣货或发奖。
    pub(crate) fn reply_return_trade(&mut self, owner: u8, id: u32, choice: u8) {
        let offers = &mut self.town_mut(owner).caravans.offers;
        let Some(i) = offers.iter().position(|t| t.bulletin == id && t.phase != Phase::Waiting) else { return };
        let mut trade = offers.remove(i);
        self.bulletins.retain(|b| b.id != id);
        self.depart_visitors(owner, id, false);
        match (trade.phase, choice) {
            (Phase::Offer, 0) => {
                trade.hours = trade.days as f32 * 24.0;
                trade.phase = Phase::Waiting;
                trade.post(self, owner);
                self.town_mut(owner).caravans.offers.push(trade);
            }
            (Phase::Ready, 0) => trade.complete(self, owner),
            _ => trade.refund(self, owner),
        }
    }

    //城镇注销或并入其他城镇时，先退回商人保管的实物。
    pub(crate) fn cancel_return_trades(&mut self, owner: u8) {
        for trade in std::mem::take(&mut self.town_mut(owner).caravans.offers) {
            self.bulletins.retain(|b| b.id != trade.bulletin);
            self.depart_visitors(owner, trade.bulletin, false);
            trade.refund(self, owner);
        }
    }
}

//用真实商队报价验证断线前后的三个计时阶段，房主不代收访客的货物。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn campaign_trader() {
    use crate::gameplay_tests::campaigns::{towns, check_letter};
    let mut w = towns();
    let data = w.resources.vanilla.clone().unwrap();
    let key = "returning_trader_encounter";
    let scene = data.monsters_gm.campaigns[data.caravans.schedule(false).campaign_index].encounter_by_edge(key).unwrap();
    let id = w.offer_return_trade(1, key, scene, None, None).unwrap();
    let pause = |w: &mut GameWorld, id| {
        let before = w.town(1).caravans.offers[0].hours;
        w.players[1].online = false;
        w.step_caravans(240.0);
        w.players[1].online = true;
        check_letter(w, id);
        assert_eq!(w.town(1).caravans.offers[0].hours, before);
    };
    pause(&mut w, id);
    w.resolve_bulletin(1, id, 0);
    let order = &w.town(1).caravans.offers[0];
    let (want, count, waiting, hours) = (order.want, order.count, order.bulletin, order.hours);
    assert_eq!(w.bulletins[0].continued_from, Some(id));
    pause(&mut w, waiting);
    w.land_supplies(1, [2, 6], &[(want, count as usize, ItemQuality::Normal)]);
    w.step_caravans(hours);
    let order = &w.town(1).caravans.offers[0];
    assert_eq!(order.phase, Phase::Ready);
    let ready = order.bulletin;
    pause(&mut w, ready);
    w.resolve_bulletin(0, ready, 0);
    assert_eq!(w.town(1).caravans.offers[0].held.len(), count as usize);
    w.resolve_bulletin(1, ready, 1);
    assert_eq!(w.owned_count(1, want), count);
    assert!(w.town(1).caravans.offers.is_empty());
}
