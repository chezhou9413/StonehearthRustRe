use super::{MapId, WorldManager};
use crate::ecs::Schedule;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroU64};

//事件编号包含执行时刻，撤销时无需扫描其他地图的事件。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EventId {
    tick: u64,
    sequence: u64,
}

//跨图日程使用整数世界时钟，休眠地图也能收到到期事件，无需加载地形。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Calendar<E> {
    now: u64,
    sequence: u64,
    pending: BTreeMap<u64, BTreeMap<u64, (MapId, E)>>,
}

impl<E> Default for Calendar<E> {
    //未安排事件时不分配时间桶。
    fn default() -> Self {
        Self { now: 0, sequence: 0, pending: BTreeMap::new() }
    }
}

impl<E> Calendar<E> {
    //返回已结算到的世界步号。
    pub fn now(&self) -> u64 { self.now }

    //所有地图都空闲时可直接跳到下一个事件。
    pub fn next_tick(&self) -> Option<u64> { self.pending.first_key_value().map(|(&tick, _)| tick) }

    //同一步内按登记顺序交付，处理事件时派生的后续事件最早下一步生效。
    pub fn after(&mut self, delay: NonZeroU64, map: MapId, event: E) -> EventId {
        let tick = self.now.checked_add(delay.get()).expect("事件时间超出范围");
        self.sequence = self.sequence.checked_add(1).expect("事件编号已用尽");
        self.pending.entry(tick).or_default().insert(self.sequence, (map, event));
        EventId { tick, sequence: self.sequence }
    }

    //返回取消的载荷，方便宿主归还押金或释放预约。
    pub fn cancel(&mut self, id: EventId) -> Option<(MapId, E)> {
        let bucket = self.pending.get_mut(&id.tick)?;
        let event = bucket.remove(&id.sequence)?;
        if bucket.is_empty() { self.pending.remove(&id.tick); }
        Some(event)
    }

    //在本步地图系统完成后调用。目标未挂载时保留该事件和其后的日程，由宿主补齐地图。
    pub fn dispatch_until<W>(
        &mut self,
        until: u64,
        maps: &mut WorldManager<W>,
        systems: &Schedule<W>,
        mut deliver: impl FnMut(&mut Self, MapId, &mut W, E),
    ) -> Result<(), String> {
        if until < self.now { return Err("世界日程不能倒退".into()); }
        while let Some(tick) = self.next_tick().filter(|&tick| tick <= until) {
            let bucket = self.pending.get_mut(&tick).unwrap();
            let (&sequence, &(map, _)) = bucket.first_key_value().unwrap();
            if maps.get(map).is_none() {
                return Err(format!("第 {tick} 步事件 {sequence} 的地图 {} 未挂载", map.0));
            }
            systems.flush(maps, map);
            self.now = tick;
            let (_, event) = bucket.remove(&sequence).unwrap();
            if bucket.is_empty() { self.pending.remove(&tick); }
            deliver(self, map, maps.get_mut(map).unwrap(), event);
        }
        self.now = until;
        Ok(())
    }
}
