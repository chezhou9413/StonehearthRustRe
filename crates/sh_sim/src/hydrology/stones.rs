use std::collections::{BTreeSet, HashMap, VecDeque};
use glam::IVec3;
use sh_assets::{profile, vanilla::geomancy::Geomancy};
use super::connected::{Survey, Visited};
use super::{DIRS, GameWorld, MAX_WATER_MASS, blocked, enqueue_neighbors, enqueue_water, get_mass, set_mass};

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

//每个水石只保存当前一次尚未完成的水量，封闭水池不累积欠账。
#[derive(Default)]
struct Stone {
    id: u32,
    base: IVec3,
    volume: u32,
    remaining: u32,
    drain: bool,
    survey: Survey,
    wetting: super::wetting::Patches,
    fill: Fill,
}

//队首保留还没填满的出口。饱和水池保留连通范围，直到其中出现空位。
#[derive(Default)]
struct Fill {
    rise: Option<IVec3>,
    seen: Visited,
    queue: VecDeque<IVec3>,
    holes: BTreeSet<[i32; 3]>,
    started: bool,
}

impl WaterWork {
    //抽水或落水腾出的空间优先补充。水路被切断时必须重新确认连通性。
    pub(super) fn lost_water(&mut self, p: IVec3, disconnected: bool) {
        if disconnected { self.pressure.disconnect(p); }
        for stone in &mut self.sources {
            if stone.drain {
                if disconnected {
                    stone.survey.disconnect(p);
                    stone.wetting.disconnect(p);
                }
                continue;
            }
            let fill = &mut stone.fill;
            if disconnected && fill.rise.is_some_and(|q| q.x == p.x && q.z == p.z && p.y <= q.y) {
                fill.rise = None;
            }
            if !fill.started || !fill.seen.contains(p) || fill.queue.front() == Some(&p) { continue; }
            if disconnected { fill.reset(); } else { fill.holes.insert(p.to_array()); }
        }
    }

    //只唤醒接触开挖面或拆墙位置的水池。
    pub(super) fn opened(&mut self, p: IVec3) {
        for stone in &mut self.sources {
            let fill = &mut stone.fill;
            if fill.started && DIRS.iter().any(|&d| fill.seen.contains(p + d)) { fill.reset(); }
        }
    }
}

impl Fill {
    //通路变化后复用原有的内存。
    fn reset(&mut self) {
        self.rise = None;
        self.started = false;
        self.queue.clear();
        self.holes.clear();
        self.seen.clear();
    }

    //先沿水石上方的连续水柱升层。有顶时才需要查找相通的出口。
    fn pump(&mut self, world: &mut GameWorld, base: IVec3, amount: &mut u32, budget: &mut usize) {
        if !self.started {
            let mut p = self.rise.unwrap_or(base);
            while !blocked(world, p) {
                self.rise = Some(p);
                if *budget == 0 { return; }
                *budget -= 1;
                if get_mass(world, p + IVec3::Y) == 0 {
                    fill_cell(world, p, amount);
                    if *amount == 0 { return; }
                }
                p += IVec3::Y;
            }
            self.rise = None;
            self.started = true;
            self.seen.insert(base);
            self.queue.push_back(base);
        }
        while *budget > 0 {
            if let Some(&key) = self.holes.first() {
                *budget -= 1;
                let p = IVec3::from_array(key);
                if blocked(world, p) || fill_cell(world, p, amount) { self.holes.pop_first(); }
                if *amount == 0 { return; }
                continue;
            }
            let Some(&p) = self.queue.front() else {
                *amount = 0;
                return;
            };
            *budget -= 1;
            if blocked(world, p) {
                self.queue.pop_front();
                continue;
            }
            fill_cell(world, p, amount);
            if *amount == 0 { return; }
            self.queue.pop_front();
            for d in DIRS {
                let q = p + d;
                if !blocked(world, q) && self.seen.insert(q) { self.queue.push_back(q); }
            }
        }
        if self.queue.is_empty() && self.holes.is_empty() { *amount = 0; }
    }
}

//按实际写入的体积扣减，返回该格是否已满。
fn fill_cell(world: &mut GameWorld, p: IVec3, amount: &mut u32) -> bool {
    let old = get_mass(world, p);
    let add = (*amount).min(u32::from(MAX_WATER_MASS - old)) as u8;
    if add == 0 { return true; }
    set_mass(world, p, old, old + add);
    enqueue_water(world, p);
    enqueue_neighbors(world, p);
    *amount -= u32::from(add);
    old + add == MAX_WATER_MASS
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
        let idle = blocked(world, base) || if source.drain { get_mass(world, base) == 0 }
            else { source.fill.started && source.fill.queue.is_empty() && source.fill.holes.is_empty() };
        let granted = available.min(SOURCE_LIMIT);
        let mut budget = granted;
        if !idle {
            let mut s = std::mem::take(&mut world.water_work.sources[i]);
            if s.drain {
                if (s.survey.root.is_some() || !s.wetting.drain(world, base, &mut budget))
                    && s.survey.scan(world, base, &mut budget) {
                    s.survey.drain(world, s.volume);
                    s.survey.clear();
                }
            } else {
                if s.remaining == 0 { s.remaining = s.volume; }
                s.fill.pump(world, base, &mut s.remaining, &mut budget);
            }
            world.water_work.sources[i] = s;
        }
        let visited = granted - budget;
        available -= visited;
        if let Some(start) = start {
            let s = &world.water_work.sources[i];
            profile::water_source(s.id, base.to_array(), s.drain, start.elapsed(), visited, idle);
        }
    }
    profile::count("水石搜索格数", SEARCH_LIMIT - available);
}
