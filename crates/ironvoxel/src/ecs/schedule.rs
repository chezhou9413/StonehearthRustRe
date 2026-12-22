use crate::{MapId, SimulationRate, WorldManager};

//系统在同一阶段内按注册顺序执行，下一阶段能观察到前一阶段的全部结果。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Prepare,
    Simulate,
    Finish,
}

//低频地图得到本次累计的完整模拟时间。
#[derive(Clone, Copy)]
pub struct Step {
    pub map: MapId,
    pub seconds: f32,
}

//系统只借用当前地图，跨图操作由宿主在调度边界执行。
pub struct Schedule<W> {
    systems: Vec<(Phase, fn(&mut W, Step))>,
}

impl<W> Default for Schedule<W> {
    //没有注册系统时不分配内存。
    fn default() -> Self {
        Self { systems: Vec::new() }
    }
}

impl<W> Schedule<W> {
    //只在注册时排序，运行时不克隆系统列表。
    pub fn add(&mut self, phase: Phase, system: fn(&mut W, Step)) {
        let slot = self.systems.partition_point(|(p, _)| *p <= phase);
        self.systems.insert(slot, (phase, system));
    }

    //宿主已持有权威世界时直接运行，单步、固定步和多地图共用同一套顺序。
    pub fn run_one(&self, world: &mut W, step: Step) {
        for (_, system) in &self.systems {
            system(world, step);
        }
    }

    //所有已挂载地图按持久编号推进，各自决定满频、降频或休眠。
    pub fn run(&self, maps: &mut WorldManager<W>, dt: f32, rate: impl FnMut(MapId, &W) -> SimulationRate) {
        maps.advance_all(dt, rate, |map, world, seconds| self.run_one(world, Step { map, seconds }));
    }

    //独立地图之间并行，各图内部仍然逐步按准备、模拟和收尾的顺序结算。
    pub fn run_fixed(&self, maps: &mut WorldManager<W>, dt: f32, rate: impl FnMut(MapId, &W) -> SimulationRate)
    where W: Send {
        maps.advance_fixed(dt, rate, |map, world, seconds| self.run_one(world, Step { map, seconds }));
    }

    //跨图交接之前排空目标地图的低频积压。
    pub fn flush(&self, maps: &mut WorldManager<W>, map: MapId) {
        maps.flush_steps(map, |world, seconds| self.run_one(world, Step { map, seconds }));
    }
}
