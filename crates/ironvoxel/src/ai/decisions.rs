use crate::ecs::EntityId;
use rayon::prelude::*;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};

//每个实体只保留一个决策时刻。只保存按身份排列的主表，恢复时重建时间索引。
#[derive(Clone, Debug, Default, Serialize)]
#[serde(transparent)]
pub struct Decisions {
    next: BTreeMap<EntityId, u64>,
    #[serde(skip)]
    due: BTreeSet<(u64, EntityId)>,
}

impl<'de> Deserialize<'de> for Decisions {
    //不信任外部提供的第二份索引。
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let next = BTreeMap::deserialize(input)?;
        let due = next.iter().map(|(&id, &tick)| (tick, id)).collect();
        Ok(Self { next, due })
    }
}

impl Decisions {
    //设置下一次思考时间，重复安排不会产生失效任务。
    pub fn schedule(&mut self, id: EntityId, tick: u64) {
        if let Some(old) = self.next.insert(id, tick) {
            self.due.remove(&(old, id));
        }
        self.due.insert((tick, id));
    }

    //遇敌、受伤或价格变动可以提前唤醒，已有更早任务时保留原顺序。
    pub fn wake(&mut self, id: EntityId, tick: u64) {
        if self.next.get(&id).is_none_or(|&old| tick < old) { self.schedule(id, tick); }
    }

    //销毁或迁出时移除日程，迁入者可沿用原定时刻。
    pub fn cancel(&mut self, id: EntityId) -> Option<u64> {
        let tick = self.next.remove(&id)?;
        self.due.remove(&(tick, id));
        Some(tick)
    }

    //地图可根据最早的决策时间安排下次更新。
    pub fn next_tick(&self) -> Option<u64> { self.due.first().map(|&(tick, _)| tick) }

    //按到期时间和持久编号分批取出，预算外的实体保留原来的排队位置。
    pub fn take_due(&mut self, now: u64, limit: usize) -> Vec<EntityId> {
        let mut batch = Vec::new();
        while batch.len() < limit && self.next_tick().is_some_and(|tick| tick <= now) {
            let (_, id) = self.due.pop_first().unwrap();
            self.next.remove(&id);
            batch.push(id);
        }
        batch
    }

    //每个槽独占搜索缓存。并行读取同一份世界，意图按取出顺序交给主线程解决冲突。
    pub fn plan<S: Send, A: Send>(
        &mut self, now: u64, slots: &mut [S], decide: impl Fn(EntityId, &mut S) -> A + Sync,
    ) -> Vec<(EntityId, A)> {
        let batch = self.take_due(now, slots.len());
        if batch.is_empty() { return Vec::new(); }
        if let [id] = batch.as_slice() { return vec![(*id, decide(*id, &mut slots[0]))]; }
        batch.into_par_iter().zip(slots.par_iter_mut())
            .map(|(id, slot)| (id, decide(id, slot))).collect()
    }
}
