use std::ops::Bound::{Excluded, Unbounded};
use glam::IVec3;
use super::connected::Visited;
use super::{GameWorld, HORIZ, blocked, enqueue_neighbors, get_mass, set_mass};

//遍历候选、扩展水洼和选边缘共用同一个水文步的额度。
const EVAPORATION_BUDGET: usize = 512;

//只在薄水层形成和补水时开始计时，水量超过润湿量后退出蒸发队列。
pub(super) fn changed(world: &mut GameWorld, cell: IVec3, old: u8, mass: u8) {
    let rules = world.resources.hydrology();
    if mass == 0 || mass > rules.wetting {
        if old > 0 && old <= rules.wetting { world.wetting.remove(&cell.to_array()); }
    } else if mass > old || old > rules.wetting {
        world.wetting.insert(cell.to_array(), world.water_ticks + rules.evaporation_delay);
    }
    world.water_work.wetting.disturb(cell);
}

//干石和自然蒸发共用同层连通搜索，两轮遍历都能暂停。
#[derive(Default)]
pub(super) struct Patches {
    seen: Visited,
    pool: Vec<IVec3>,
    next: usize,
    sum: [i64; 2],
    protected: bool,
    checked: usize,
    farthest: (i64, i32, i32),
}

//按坐标接续扫描，水洼中途增删格子也不会让游标漂移。
#[derive(Default)]
pub(super) struct Evaporation {
    cycle: Option<u64>,
    after: Option<[i32; 3]>,
    patch: Patches,
    active: Visited,
}

impl Evaporation {
    //已经扫描过的水面或相邻水位发生变化，本次只标记连通范围，不扣水。
    pub(super) fn disturb(&mut self, cell: IVec3) {
        let patch = &mut self.patch;
        if patch.pool.is_empty() || patch.protected || patch.pool[0].y.abs_diff(cell.y) > 1 { return; }
        if self.active.contains(cell) || super::DIRS.iter().any(|&d| self.active.contains(cell + d)) {
            patch.protected = true;
        }
    }
}

//薄水层旁边仍有深水时，干石需要改从水面抽水。
enum Edge {
    Pending,
    Protected,
    Cell(IVec3),
}

impl Patches {
    //干石所在的水层断开时，不能继续沿旧路径蒸发另一侧的水。
    pub fn disconnect(&mut self, p: IVec3) {
        if !self.pool.is_empty() && self.seen.contains(p) {
            self.pool.clear();
            self.seen.clear();
        }
    }

    //沿同层水面计算质心。自然蒸发还要等待整片水洼都停止补水。
    fn edge(&mut self, world: &GameWorld, start: IVec3, cycle: Option<u64>, budget: &mut usize) -> Edge {
        if self.pool.is_empty() {
            self.pool.push(start);
            self.next = 0;
            self.sum = [0; 2];
            self.protected = false;
            self.checked = 0;
            self.farthest = (-1, 0, 0);
        }
        while self.next < self.pool.len() {
            if *budget == 0 { return Edge::Pending; }
            *budget -= 1;
            let p = self.pool[self.next];
            self.next += 1;
            self.sum[0] += i64::from(p.x);
            self.sum[1] += i64::from(p.z);
            if !self.protected && (world.wetting.get(&p.to_array()).is_none_or(|&due| cycle.is_some_and(|tick| due > tick))
                || get_mass(world, p + IVec3::Y) != 0 || !blocked(world, p - IVec3::Y)) {
                self.protected = true;
            }
            for d in HORIZ {
                let q = p + d;
                if self.seen.contains(q) { continue; }
                if world.wetting.contains_key(&q.to_array()) {
                    self.seen.insert(q);
                    self.pool.push(q);
                } else if !self.protected && get_mass(world, q) > 0 {
                    self.protected = true;
                }
            }
            if cycle.is_none() && self.protected { return Edge::Protected; }
        }
        if self.protected { return Edge::Protected; }
        //整格质心无需浮点除法。同距按坐标选择，结果独立于散列表顺序。
        let n = self.pool.len() as i64;
        while self.checked < self.pool.len() {
            if *budget == 0 { return Edge::Pending; }
            *budget -= 1;
            let p = self.pool[self.checked];
            self.checked += 1;
            let dx = i64::from(p.x) * n - self.sum[0];
            let dz = i64::from(p.z) * n - self.sum[1];
            self.farthest = self.farthest.max((dx * dx + dz * dz, p.z, p.x));
        }
        let (_, z, x) = self.farthest;
        Edge::Cell(IVec3::new(x, start.y, z))
    }

    //干石遇到只剩润湿层的水洼时每步蒸发一格，不把周围的水一次抽空。
    pub fn drain(&mut self, world: &mut GameWorld, base: IVec3, budget: &mut usize) -> bool {
        if !world.wetting.contains_key(&base.to_array()) {
            self.disconnect(base);
            return false;
        }
        if self.pool.is_empty() { self.seen.insert(base); }
        let edge = self.edge(world, base, None, budget);
        if matches!(edge, Edge::Pending) { return true; }
        self.pool.clear();
        self.seen.clear();
        if let Edge::Cell(p) = edge {
            if world.wetting.contains_key(&p.to_array()) { evaporate_cell(world, p); }
            return true;
        }
        false
    }
}

//扣水后让相邻的水体重新计算流动。
fn evaporate_cell(world: &mut GameWorld, p: IVec3) {
    let mass = get_mass(world, p);
    if mass == 0 { world.wetting.remove(&p.to_array()); return; }
    set_mass(world, p, mass, 0);
    enqueue_neighbors(world, p);
}

//固定本轮到期时刻，每个独立水洼只移走离质心最远的一格。
pub(super) fn evaporate(world: &mut GameWorld) {
    let period = world.resources.hydrology().evaporation_period;
    if world.water_work.wetting.cycle.is_none() && (world.wetting.is_empty() || world.water_ticks % period != 0) { return; }
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::evaporate"));
    let mut work = std::mem::take(&mut world.water_work.wetting);
    let tick = *work.cycle.get_or_insert(world.water_ticks);
    let mut budget = EVAPORATION_BUDGET;
    while budget > 0 {
        let start = if let Some(&root) = work.patch.pool.first() {
            root
        } else {
            let range = (work.after.map_or(Unbounded, Excluded), Unbounded);
            let Some((&key, &due)) = world.wetting.range(range).next() else {
                work.patch.seen.clear();
                work.cycle = None;
                work.after = None;
                break;
            };
            work.after = Some(key);
            budget -= 1;
            let p = IVec3::from_array(key);
            if due > tick || !work.patch.seen.insert(p) { continue; }
            p
        };
        let before = work.patch.pool.len();
        let edge = work.patch.edge(world, start, Some(tick), &mut budget);
        if matches!(edge, Edge::Pending) {
            //只跟踪跨步的这一片水洼，其他水洼补水不会取消它的蒸发。
            if !work.patch.protected {
                for &p in &work.patch.pool[before..] { work.active.insert(p); }
            }
            break;
        }
        if before > 0 { work.active.clear(); }
        work.patch.pool.clear();
        if let Edge::Cell(p) = edge { evaporate_cell(world, p); }
    }
    sh_assets::profile::count("sim.hydrology.number_evaporated_scanning_cells", EVAPORATION_BUDGET - budget);
    world.water_work.wetting = work;
}
