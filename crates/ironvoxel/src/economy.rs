use crate::ecs::EntityId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

//物品编号由宿主加载定义时分配，所有金额都使用最小货币单位。
pub type Good = u32;
type Goods = BTreeMap<Good, u64>;

//只记录可用资金和库存，上架商品由市场单独保管。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Account {
    cash: u64,
    goods: Goods,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TradeError {
    ZeroQuantity,
    InvalidPrice,
    UnknownAccount(EntityId),
    SameAccount,
    InsufficientCash,
    InsufficientStock(Good),
    MissingOffer,
    Overflow,
    EmptyRecipe,
}

//余额为零的条目不再参与库存遍历和存档。
fn store(goods: &mut Goods, item: Good, count: u64) {
    if count == 0 { goods.remove(&item); } else { goods.insert(item, count); }
}

impl Account {
    //起始资金由宿主明确给出。
    pub fn new(cash: u64) -> Self { Self { cash, goods: Goods::new() } }

    //当前可支配金额。
    pub fn cash(&self) -> u64 { self.cash }

    //查询尚未出售或消耗的物资。
    pub fn stock(&self, item: Good) -> u64 { self.goods.get(&item).copied().unwrap_or(0) }

    //采集、战利品入库和撤单使用同一溢出检查。
    pub fn receive(&mut self, item: Good, count: u64) -> Result<(), TradeError> {
        if count == 0 { return Err(TradeError::ZeroQuantity); }
        let total = self.stock(item).checked_add(count).ok_or(TradeError::Overflow)?;
        self.goods.insert(item, total);
        Ok(())
    }

    //消费、装备出库和寄售均不可透支。
    pub fn consume(&mut self, item: Good, count: u64) -> Result<(), TradeError> {
        if count == 0 { return Err(TradeError::ZeroQuantity); }
        let left = self.stock(item).checked_sub(count).ok_or(TradeError::InsufficientStock(item))?;
        store(&mut self.goods, item, left);
        Ok(())
    }
}

//同种材料可以同时是投入和产出，先检查全部投入再结算副产品。
pub struct Recipe {
    lines: Vec<(Good, u64, u64)>,
}

impl Recipe {
    //在定义加载期合并重复材料，生产时只遍历紧凑的配方行。
    pub fn new(inputs: &[(Good, u64)], outputs: &[(Good, u64)]) -> Result<Self, TradeError> {
        if inputs.is_empty() || outputs.is_empty() { return Err(TradeError::EmptyRecipe); }
        let mut lines = BTreeMap::new();
        for (side, entries) in [inputs, outputs].into_iter().enumerate() {
            for &(item, count) in entries {
                if count == 0 { return Err(TradeError::ZeroQuantity); }
                let line = lines.entry(item).or_insert([0u64; 2]);
                line[side] = line[side].checked_add(count).ok_or(TradeError::Overflow)?;
            }
        }
        Ok(Self { lines: lines.into_iter().map(|(item, [take, give])| (item, take, give)).collect() })
    }

    //同一生产批次全成或全退，不允许用本批产物抵扣所需原料。
    pub fn produce(&self, account: &mut Account, batches: u64) -> Result<(), TradeError> {
        if batches == 0 { return Err(TradeError::ZeroQuantity); }
        for &(item, take, give) in &self.lines {
            let used = take.checked_mul(batches).ok_or(TradeError::Overflow)?;
            let left = account.stock(item).checked_sub(used).ok_or(TradeError::InsufficientStock(item))?;
            give.checked_mul(batches).and_then(|out| left.checked_add(out)).ok_or(TradeError::Overflow)?;
        }
        for &(item, take, give) in &self.lines {
            let total = account.stock(item) - take * batches + give * batches;
            store(&mut account.goods, item, total);
        }
        Ok(())
    }
}

//一个物品、单价和卖家组合对应一笔寄售，同价时按卖家持久编号选择。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub item: Good,
    pub price: u64,
    pub seller: EntityId,
}

//商店和顾客共用账户表，按物品和单价索引可售数量，存档保留尚未成交的寄售。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Market {
    accounts: BTreeMap<EntityId, Account>,
    offers: BTreeMap<Good, BTreeMap<u64, BTreeMap<EntityId, u64>>>,
}

impl Market {
    //同一实体只能开户一次，重复开户保留原有余额和库存。
    pub fn register(&mut self, id: EntityId, account: Account) -> Result<(), Account> {
        let std::collections::btree_map::Entry::Vacant(entry) = self.accounts.entry(id) else { return Err(account) };
        entry.insert(account);
        Ok(())
    }

    //决策阶段只读已有账户。
    pub fn account(&self, id: EntityId) -> Result<&Account, TradeError> {
        self.accounts.get(&id).ok_or(TradeError::UnknownAccount(id))
    }

    //生产和入库只接触可用库存。
    pub fn account_mut(&mut self, id: EntityId) -> Result<&mut Account, TradeError> {
        self.accounts.get_mut(&id).ok_or(TradeError::UnknownAccount(id))
    }

    //上架时锁定实物，后续生产和消费不能重复使用。
    pub fn list(&mut self, offer: Offer, count: u64) -> Result<(), TradeError> {
        if offer.price == 0 { return Err(TradeError::InvalidPrice); }
        let total = self.available(offer).checked_add(count).ok_or(TradeError::Overflow)?;
        self.account_mut(offer.seller)?.consume(offer.item, count)?;
        self.offers.entry(offer.item).or_default().entry(offer.price).or_default().insert(offer.seller, total);
        Ok(())
    }

    //并行比价时跳过自己的货，价格超出预算后无需继续检查。
    pub fn cheapest(&self, buyer: EntityId, item: Good, limit: u64) -> Option<(Offer, u64)> {
        self.offers.get(&item)?.range(..=limit).find_map(|(&price, sellers)| {
            let (&seller, &count) = sellers.iter().find(|&(&id, _)| id != buyer)?;
            Some((Offer { item, price, seller }, count))
        })
    }

    //成交时重新检查库存，已有意图不保证占到货品。
    pub fn available(&self, offer: Offer) -> u64 {
        self.offers.get(&offer.item).and_then(|prices| prices.get(&offer.price))
            .and_then(|sellers| sellers.get(&offer.seller)).copied().unwrap_or(0)
    }

    //只在成交或撤单检查全部通过后更改挂单。
    fn reduce(&mut self, offer: Offer, left: u64) {
        let prices = self.offers.get_mut(&offer.item).unwrap();
        let sellers = prices.get_mut(&offer.price).unwrap();
        if left > 0 {
            sellers.insert(offer.seller, left);
        } else {
            sellers.remove(&offer.seller);
            if sellers.is_empty() { prices.remove(&offer.price); }
            if prices.is_empty() { self.offers.remove(&offer.item); }
        }
    }

    //撤销剩余寄售，库存无法接收时保留挂单。
    pub fn cancel(&mut self, offer: Offer) -> Result<u64, TradeError> {
        let count = self.available(offer);
        if count == 0 { return Err(TradeError::MissingOffer); }
        self.account_mut(offer.seller)?.receive(offer.item, count)?;
        self.reduce(offer, 0);
        Ok(count)
    }

    //按报价部分成交，钱、货和挂单在同一次独占借用中结算。
    pub fn buy(&mut self, buyer: EntityId, offer: Offer, count: u64) -> Result<u64, TradeError> {
        if count == 0 { return Err(TradeError::ZeroQuantity); }
        if buyer == offer.seller { return Err(TradeError::SameAccount); }
        let left = self.available(offer).checked_sub(count).ok_or(TradeError::MissingOffer)?;
        let cost = offer.price.checked_mul(count).ok_or(TradeError::Overflow)?;
        let income = self.account(offer.seller)?.cash.checked_add(cost).ok_or(TradeError::Overflow)?;
        let customer = self.account_mut(buyer)?;
        let balance = customer.cash.checked_sub(cost).ok_or(TradeError::InsufficientCash)?;
        customer.receive(offer.item, count)?;
        customer.cash = balance;
        self.accounts.get_mut(&offer.seller).unwrap().cash = income;
        self.reduce(offer, left);
        Ok(cost)
    }
}
