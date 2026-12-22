mod calendar;
pub use calendar::{Calendar, EventId};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroU32};

//跨存档和网络稳定的地图编号。WorldId 仅区分当前进程中驻留的地图副本。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MapId(pub u64);

impl MapId {
    pub const HOME: Self = Self(0);
}

//模拟频率由宿主按当前活动程度选择，休眠期间不补算时间。
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum SimulationRate {
    Full,
    Reduced(NonZeroU32),
    Sleeping,
}

//低频地图只在调度时消费累计的模拟时间，存读档保留尚未结算的尾数。
#[derive(Default, Debug, Clone, Serialize, Deserialize)]
struct Clock {
    elapsed: f64,
    steps: u32,
}

//地图可以包含地形、独立实体集合或暂时离线的精简状态。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Instance<T> {
    state: T,
    clock: Clock,
}

impl<T> Instance<T> {
    //休眠时冻结时钟，恢复满频时并入尚未消费的时间。
    fn tick(&mut self, dt: f32, rate: SimulationRate) -> Option<Clock> {
        if rate == SimulationRate::Sleeping {
            return None;
        }
        self.clock.elapsed += f64::from(dt);
        self.clock.steps += 1;
        if let SimulationRate::Reduced(period) = rate
            && self.clock.steps < period.get()
        {
            return None;
        }
        Some(std::mem::take(&mut self.clock))
    }
}

//按持久编号稳定遍历，各地图的时间和生命周期相互独立。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WorldManager<T> {
    maps: BTreeMap<MapId, Instance<T>>,
}

impl<T> Default for WorldManager<T> {
    //空管理器不会预先创建地图或启动工作线程。
    fn default() -> Self {
        Self { maps: BTreeMap::new() }
    }
}

impl<T> WorldManager<T> {
    //重复编号返回未挂载的原始数据，不能覆盖仍在运行的地图。
    pub fn mount(&mut self, id: MapId, state: T) -> Result<(), T> {
        let std::collections::btree_map::Entry::Vacant(slot) = self.maps.entry(id) else { return Err(state) };
        slot.insert(Instance { state, clock: Clock::default() });
        Ok(())
    }

    //卸载时交还唯一一份地图数据，由宿主保存或回收。
    pub fn unmount(&mut self, id: MapId) -> Option<T> {
        self.maps.remove(&id).map(|map| map.state)
    }

    //读取已加载的地图。
    pub fn get(&self, id: MapId) -> Option<&T> {
        self.maps.get(&id).map(|m| &m.state)
    }

    //只有持有管理器写权限的一端可以更改权威数据。
    pub fn get_mut(&mut self, id: MapId) -> Option<&mut T> {
        self.maps.get_mut(&id).map(|m| &mut m.state)
    }

    //按持久编号列出已加载地图。
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (MapId, &T)> {
        self.maps.iter().map(|(&id, map)| (id, &map.state))
    }

    //批量更新跨地图引用时仍保持固定顺序。
    pub fn iter_mut(&mut self) -> impl ExactSizeIterator<Item = (MapId, &mut T)> {
        self.maps.iter_mut().map(|(&id, map)| (id, &mut map.state))
    }

    //同时借用不同地图，返回顺序与请求顺序一致，查不到任一端时保持原状。
    pub fn pair_mut(&mut self, a: MapId, b: MapId) -> Option<(&mut T, &mut T)> {
        let mut range = self.maps.range_mut(a.min(b)..=a.max(b));
        let (&lo, first) = range.next()?;
        let (&hi, last) = range.next_back()?;
        if lo != a.min(b) || hi != a.max(b) {
            return None;
        }
        let pair = (&mut first.state, &mut last.state);
        Some(if a < b { pair } else { (pair.1, pair.0) })
    }

    //以可序列化的数据替换运行时资源，保留各图的时钟与编号。
    pub fn try_map<U>(
        &self,
        mut convert: impl FnMut(MapId, &T) -> Result<U, String>,
    ) -> Result<WorldManager<U>, String> {
        let mut result = WorldManager::default();
        for (&id, map) in &self.maps {
            result.maps.insert(id, Instance { state: convert(id, &map.state)?, clock: map.clock.clone() });
        }
        Ok(result)
    }

    //推进单张地图。
    pub fn advance(&mut self, id: MapId, dt: f32, rate: SimulationRate, step: impl FnOnce(&mut T, f32)) {
        let map = self.maps.get_mut(&id).expect("调度前必须挂载地图");
        if let Some(clock) = map.tick(dt, rate) {
            step(&mut map.state, clock.elapsed as f32);
        }
    }

    //整批调度不生成临时地图列表。
    pub fn advance_all(
        &mut self,
        dt: f32,
        mut rate: impl FnMut(MapId, &T) -> SimulationRate,
        mut step: impl FnMut(MapId, &mut T, f32),
    ) {
        for (&id, map) in &mut self.maps {
            if let Some(clock) = map.tick(dt, rate(id, &map.state)) {
                step(id, &mut map.state, clock.elapsed as f32);
            }
        }
    }

    //只并行处理互不借用的地图。低频图按原步数补算，避免把多次碰撞或交易合成一大步。
    pub fn advance_fixed(
        &mut self,
        dt: f32,
        mut rate: impl FnMut(MapId, &T) -> SimulationRate,
        step: impl Fn(MapId, &mut T, f32) + Sync,
    ) where T: Send {
        let due = self.maps.iter_mut().filter_map(|(&id, map)| {
            let clock = map.tick(dt, rate(id, &map.state))?;
            Some((id, &mut map.state, clock))
        });
        let run = |(id, state, clock): (MapId, &mut T, Clock)| {
            let seconds = (clock.elapsed / f64::from(clock.steps)) as f32;
            for _ in 0..clock.steps { step(id, state, seconds); }
        };
        //通常只有前台图活跃，不为单张地图分配任务或唤醒线程。
        let mut due = due.peekable();
        let Some(first) = due.next() else { return };
        if due.peek().is_none() {
            run(first);
        } else {
            let batch: Vec<_> = std::iter::once(first).chain(due).collect();
            batch.into_par_iter().for_each(run);
        }
    }

    //交接实体或接收跨图事件前，先清算该图尚未执行的步数，不推进额外时间。
    pub fn flush_steps(&mut self, id: MapId, mut step: impl FnMut(&mut T, f32)) {
        let map = self.maps.get_mut(&id).expect("清算前必须挂载地图");
        let clock = std::mem::take(&mut map.clock);
        for _ in 0..clock.steps {
            step(&mut map.state, (clock.elapsed / f64::from(clock.steps)) as f32);
        }
    }
}

//跨图迁移以持久身份为准，不能把向量下标当作实体编号。
pub trait Entity {
    fn entity_id(&self) -> u64;
}
