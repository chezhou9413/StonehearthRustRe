use std::collections::HashMap;
use glam::IVec3;
use sh_assets::{profile, vanilla::geomancy::Geomancy};
use super::connected::Survey;
use super::{GameWorld, MAX_WATER_MASS, blocked, enqueue_neighbors, enqueue_water, get_mass, set_mass};

//水石共享搜索额度，轮流先处理，避免多个大水池在同一步各自扫完整张图。
const SEARCH_LIMIT: usize = 512;
const SOURCE_LIMIT: usize = 256;

//按家具布局缓存干湿石，水压和蒸发共用本次世界的临时索引。
#[derive(Default)]
pub(crate) struct WaterWork {
    pub(super) devices: super::devices::Network,
    pub(crate) irrigation: crate::farming::IrrigationIndex,
    layout: Option<(u64, usize)>,
    sources: Vec<Stone>,
    cursor: usize,
    pub(super) pressure: Survey,
    pub(super) wetting: super::wetting::Evaporation,
}

//出水石只在自身格补水，吸水石保留尚未完成的连通水面搜索。
#[derive(Default)]
struct Stone {
    id: u32,
    base: IVec3,
    volume: u32,
    drain: bool,
    survey: Survey,
    wetting: super::wetting::Patches,
}

impl WaterWork {
    //水路切断时取消受影响的传压和吸水搜索。
    pub(super) fn disconnect(&mut self, p: IVec3) {
        self.pressure.disconnect(p);
        for stone in &mut self.sources {
            if stone.drain {
                stone.survey.disconnect(p);
                stone.wetting.disconnect(p);
            }
        }
    }
}

//只在家具布局变化时解析定义。无关家具变化不打断水石的工作。
fn refresh(world: &mut GameWorld) {
    let work = &mut world.water_work;
    let layout = (world.spatial.layout.furniture, world.furniture.len());
    if work.layout == Some(layout) { return; }
    work.layout = Some(layout);
    let mut old: HashMap<_, _> = work.sources.drain(..).map(|s| (s.id, s)).collect();
    for f in &world.furniture {
        if !f.built { continue; }
        let Some(Geomancy::Water { rate }) = world.resources.find(&f.uri)
            .and_then(|id| world.resources.get(id).meta.geomancy.as_ref()) else { continue; };
        let volume = (rate.abs() * f32::from(MAX_WATER_MASS)).round() as u32;
        if volume == 0 { continue; }
        let drain = *rate < 0.0;
        let stone = old.remove(&f.id).filter(|s| s.base == f.cell && s.drain == drain && s.volume == volume)
            .unwrap_or_else(|| Stone { id: f.id, base: f.cell, drain, volume, ..Default::default() });
        work.sources.push(stone);
    }
    if work.cursor >= work.sources.len() { work.cursor = 0; }
}

//预算按格而非机器耗时分配，单机与服务器使用同样的水量和遍历次序。
pub(super) fn step(world: &mut GameWorld) {
    refresh(world);
    let mut available = SEARCH_LIMIT;
    let count = world.water_work.sources.len();
    //空闲水石也要访问地形，给巡检次数设同样的上限，游标跨步轮转。
    for _ in 0..count.min(SEARCH_LIMIT) {
        if available == 0 { break; }
        let i = world.water_work.cursor;
        world.water_work.cursor = (i + 1) % count;
        let start = profile::enabled().then(std::time::Instant::now);
        let source = &world.water_work.sources[i];
        let base = source.base;
        let mass = get_mass(world, base);
        let idle = if source.drain { mass == 0 } else { mass == MAX_WATER_MASS || blocked(world, base) };
        let granted = available.min(SOURCE_LIMIT);
        let mut budget = granted;
        if !idle && source.drain {
            let mut s = std::mem::take(&mut world.water_work.sources[i]);
            if (s.survey.root.is_some() || !s.wetting.drain(world, base, &mut budget))
                && s.survey.scan(world, base, &mut budget) {
                s.survey.drain(world, s.volume);
                s.survey.clear();
            }
            world.water_work.sources[i] = s;
        } else if !idle {
            //出水口满时停止供水，落水和横向扩散由水流模拟处理。
            budget -= 1;
            let add = source.volume.min(u32::from(MAX_WATER_MASS - mass)) as u8;
            set_mass(world, base, mass, mass + add);
            enqueue_water(world, base);
            enqueue_neighbors(world, base);
        }
        let visited = granted - budget;
        available -= visited;
        if let Some(start) = start {
            let s = &world.water_work.sources[i];
            profile::water_source(s.id, base.to_array(), s.drain, start.elapsed(), visited, idle);
        }
    }
    profile::count("sim.hydrology.waterstone_search_grids", SEARCH_LIMIT - available);
}
