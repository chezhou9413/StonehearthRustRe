use sh_assets::i18n::ExpectText as _;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::ResourceId;

//单项资源尚未被认领的预计产量与来源队列。
#[derive(Default)]
struct PendingItem {
    total: u32,
    sources: VecDeque<(u32, u32)>,
}

//跟踪工坊待产出资源的来源依赖与待展开工单集合。
#[derive(Default)]
pub(super) struct Promises {
    items: BTreeMap<ResourceId, PendingItem>,
    deps: BTreeMap<u32, BTreeSet<u32>>,
    pending: BTreeSet<u32>,
    visited: BTreeSet<u32>,
}

impl Promises {
    //将工单预计产量以饱和加法并入库存和待认领队列。
    pub(super) fn add(&mut self, stock: &mut [u32], item: ResourceId, maker: u32, amount: u32) {
        let slot = &mut stock[item.0 as usize];
        let added = slot.saturating_add(amount) - *slot;
        if added == 0 {
            return;
        }
        *slot += added;
        let entry = self.items.entry(item).or_default();
        entry.total += added;
        match entry.sources.back_mut() {
            Some(last) if last.0 == maker => last.1 += added,
            _ => entry.sources.push_back((maker, added)),
        }
    }

    //在外部扣减库存后按先进先出认领超出实际现货的预计产量。
    pub(super) fn claim(&mut self, item: ResourceId, remaining: u32, consumer: Option<u32>) {
        let Some(entry) = self.items.get_mut(&item) else {
            return;
        };
        if entry.total <= remaining {
            return;
        }
        let mut need = entry.total - remaining;
        while need > 0 {
            let front = entry.sources.front_mut().expect_text("sim.crafting.expected_number_must_waiting_list");
            let maker = front.0;
            let take = front.1.min(need);
            front.1 -= take;
            entry.total -= take;
            need -= take;
            if front.1 == 0 {
                entry.sources.pop_front();
            }
            match consumer {
                Some(order_id) if order_id != maker => {
                    self.deps.entry(order_id).or_default().insert(maker);
                }
                Some(_) => {}
                None => {
                    if !self.visited.contains(&maker) {
                        self.pending.insert(maker);
                    }
                }
            }
        }
        if entry.sources.is_empty() {
            self.items.remove(&item);
        }
    }

    //按工单号从小到大弹出下一个待展开工单并展开其依赖。
    pub(super) fn next(&mut self) -> Option<u32> {
        let order_id = self.pending.pop_first()?;
        self.visited.insert(order_id);
        if let Some(makers) = self.deps.remove(&order_id) {
            for maker in makers {
                if !self.visited.contains(&maker) {
                    self.pending.insert(maker);
                }
            }
        }
        Some(order_id)
    }
}
