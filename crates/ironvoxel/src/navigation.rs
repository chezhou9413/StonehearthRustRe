mod hierarchy;
pub use hierarchy::Hierarchy;

use crate::{
    CHUNK_SIZE,
    coords::{FastMap, FastSet},
};
use glam::IVec3;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

//以地图最低正交和对角成本估计距离，台阶额外计费，梯子单独计费。
#[derive(Clone, Copy, Default)]
pub struct StepCosts {
    pub straight: i32,
    pub diagonal: i32,
    pub step: i32,
    pub ladder: i32,
}

//由地图决定实际通行条件和地表代价。可行格的两项代价都应大于零。
pub trait Navigation {
    fn rates(&self) -> StepCosts;
    fn walk_costs(&self, cell: IVec3) -> Option<(u8, u8)>;
    //从出发格进入另一种地表时，地图可以计入额外代价。
    fn step_cost(&self, _from: IVec3, cost: u8) -> i32 { i32::from(cost) }
    fn is_ladder(&self, x: i32, y: i32, z: i32) -> bool;
    fn is_blocked(&self, x: i32, y: i32, z: i32) -> bool;
    //游泳站位在水面下方一格，出入水时允许额外跨过这一格。
    fn can_climb_bank(&self, _water: IVec3, _bank: IVec3) -> bool { false }
}

//以预计总代价优先，平分时优先取离起点较远的节点。
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct OpenNode {
    pub f_score: i32,
    pub g_score: i32,
    pub pos: IVec3,
}

impl Ord for OpenNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other.f_score.cmp(&self.f_score).then_with(|| self.g_score.cmp(&other.g_score))
    }
}

impl PartialOrd for OpenNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

//同层相邻的 8×8 格共用一次定位，完整坐标和搜索序号防止槽位冲突造成误命中。
struct CostTile {
    origin: IVec3,
    epoch: u32,
    cells: [(u8, u8); 64],
}

//每个寻路线程复用自己的队列和查找表，通行结果仅在一次只读搜索中有效。
#[derive(Default)]
pub struct AStar {
    pub goals: FastSet<IVec3>,
    open: BinaryHeap<OpenNode>,
    reached: FastMap<IVec3, (i32, IVec3)>,
    walkable: Vec<CostTile>,
    rates: StepCosts,
    pub expanded: usize,
    epoch: u32,
}

impl AStar {
    //不同任务复用同一条线程上的搜索空间，旧目标和通行缓存只在一次寻路内有效。
    pub fn reset(&mut self, world: &impl Navigation) {
        self.rates = world.rates();
        self.expanded = 0;
        self.goals.clear();
        self.open.clear();
        self.reached.clear();
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.walkable.clear();
        }
        if self.walkable.is_empty() {
            self.walkable.resize_with(256, || CostTile {
                origin: IVec3::ZERO,
                epoch: self.epoch.wrapping_sub(1),
                cells: [(0, 0); 64],
            });
        }
    }

    //同一体素的正交与对角代价只计算一次。道路、水面和梯段仍按实际前进方向收费。
    #[inline]
    pub fn costs(&mut self, world: &impl Navigation, cell: IVec3) -> Option<(u8, u8)> {
        let origin = IVec3::new(cell.x >> 3, cell.y, cell.z >> 3);
        let slot = (i64::from(origin.x) + i64::from(origin.z) * 17 + i64::from(origin.y) * 67) as usize & 255;
        let tile = &mut self.walkable[slot];
        if tile.epoch != self.epoch || tile.origin != origin {
            tile.origin = origin;
            tile.epoch = self.epoch;
            tile.cells.fill((0, 0));
        }
        //两项步价都大于零，(0,0) 表示未查，(0,1) 表示不可走。
        let costs = &mut tile.cells[((cell.z & 7) * 8 + (cell.x & 7)) as usize];
        if costs.1 == 0 {
            *costs = world.walk_costs(cell).unwrap_or((0, 1));
        }
        (costs.0 != 0).then_some(*costs)
    }

    //用一次查表记录较短路径的代价和前驱，等代价时保留先到的前驱。
    pub fn visit(&mut self, next: IVec3, parent: IVec3, cost: i32, min: IVec3, max: IVec3) {
        let record = self.reached.entry(next).or_insert((i32::MAX, parent));
        if cost < record.0 {
            *record = (cost, parent);
            self.open.push(OpenNode {
                pos: next,
                g_score: cost,
                f_score: cost.saturating_add(aabb_heuristic(next, min, max, self.rates)),
            });
        }
    }

    //已到达位置的前驱，适用于多起点反向搜索。
    pub fn parent(&self, cell: IVec3) -> IVec3 {
        self.reached[&cell].1
    }

    //从终点回溯到起点，按行走顺序返回途经格。
    pub fn path(&self, start: IVec3, mut current: IVec3) -> Vec<IVec3> {
        let mut path = Vec::with_capacity(32);
        while current != start {
            path.push(current);
            current = self.parent(current);
        }
        path.reverse();
        path
    }
}

//正向与反向搜索共享队列，常规预算耗尽后可提供分块通道继续搜索。
pub fn search_open(
    search: &mut AStar,
    world: &impl Navigation,
    bounds: (IVec3, IVec3),
    reverse: bool,
    limit: usize,
    guide: impl Fn(&AStar) -> Option<FastSet<IVec3>>,
    allowed_step: impl Fn(IVec3, IVec3) -> bool,
    arrived: impl Fn(&AStar, IVec3) -> bool,
) -> Option<IVec3> {
    let (goal_min, goal_max) = bounds;
    const ORTHO_DIRS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    const DIAG_DIRS: [(i32, i32); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

    let mut corridor = None;

    while let Some(current) = search.open.pop() {
        if current.g_score > search.reached[&current.pos].0 {
            continue;
        }
        if arrived(search, current.pos) {
            return Some(current.pos);
        }
        //保留已经搜过的前驱和队列，到达常规上限后只在连通路线经过的分块内继续展开。
        if search.expanded == limit && corridor.is_none() {
            corridor = guide(search);
            if corridor.is_none() {
                break;
            }
        }
        if let Some(chunks) = &corridor
            && !chunks.contains(&current.pos.div_euclid(IVec3::splat(CHUNK_SIZE as i32)))
        {
            continue;
        }
        search.expanded += 1;

        let from = if reverse { search.costs(world, current.pos) } else { None };
        let step_cost = |next, cost| world.step_cost(if reverse { next } else { current.pos }, cost);
        //上下攀爬木梯。
        let cur_on_ladder = world.is_ladder(current.pos.x, current.pos.y, current.pos.z);
        for dy in [1, -1] {
            let ny = current.pos.y + dy;
            if !(cur_on_ladder || world.is_ladder(current.pos.x, ny, current.pos.z)) {
                continue;
            }
            let next = IVec3::new(current.pos.x, ny, current.pos.z);
            if !allowed_step(current.pos, next) || search.costs(world, next).is_none() {
                continue;
            }
            search.visit(next, current.pos, current.g_score + search.rates.ladder, goal_min, goal_max);
        }

        //正交方向同时检查平地、台阶和多层梯架。
        let up_headroom = !world.is_blocked(current.pos.x, current.pos.y + 2, current.pos.z);
        let cy = current.pos.y;
        let mut level_open = [false; 4];
        for (side, (dx, dz)) in ORTHO_DIRS.into_iter().enumerate() {
            let nx = current.pos.x + dx;
            let nz = current.pos.z + dz;

            let candidates = [(cy, true), (cy + 1, up_headroom), (cy - 1, !world.is_blocked(nx, cy + 1, nz))];

            for (ny, headroom_ok) in candidates {
                let next = IVec3::new(nx, ny, nz);
                if !headroom_ok || !allowed_step(current.pos, next) {
                    continue;
                }
                let Some(costs) = search.costs(world, next) else { continue };
                if ny == cy {
                    level_open[side] = true;
                }
                let step_cost = step_cost(next, from.unwrap_or(costs).0) + if ny != cy { search.rates.step } else { 0 };
                search.visit(next, current.pos, current.g_score + step_cost, goal_min, goal_max);
            }
            if level_open[side] { continue; }
            for dy in [2, -2] {
                let next = IVec3::new(nx, cy + dy, nz);
                let (water, bank) = if dy > 0 { (current.pos, next) } else { (next, current.pos) };
                if !world.can_climb_bank(water, bank) || !allowed_step(current.pos, next) { continue; }
                let Some(costs) = search.costs(world, next) else { continue };
                let step_cost = step_cost(next, from.unwrap_or(costs).0) + 2 * search.rates.step;
                search.visit(next, current.pos, current.g_score + step_cost, goal_min, goal_max);
            }
        }

        //对角移动要求两侧正交邻格都能平走。
        for (dx, dz) in DIAG_DIRS {
            let side_x = if dx > 0 { 0 } else { 1 };
            let side_z = if dz > 0 { 2 } else { 3 };
            if !level_open[side_x] || !level_open[side_z] {
                continue;
            }
            let nx = current.pos.x + dx;
            let nz = current.pos.z + dz;
            let next = IVec3::new(nx, cy, nz);
            if !allowed_step(current.pos, next) {
                continue;
            }
            let Some(costs) = search.costs(world, next) else { continue };
            let step_cost = step_cost(next, from.unwrap_or(costs).1);
            search.visit(next, current.pos, current.g_score + step_cost, goal_min, goal_max);
        }
    }

    None
}

//按地图实际最低步价估算目标距离。台阶能同时缩短水平和垂直距离。
#[inline]
fn aabb_heuristic(p: IVec3, mn: IVec3, mx: IVec3, rates: StepCosts) -> i32 {
    let distance =
        |v: i32, min: i32, max: i32| (i64::from(min) - i64::from(v)).max(0).max(i64::from(v) - i64::from(max));
    let dx = distance(p.x, mn.x, mx.x);
    let dy = distance(p.y, mn.y, mx.y);
    let dz = distance(p.z, mn.z, mx.z);
    let step = i64::from(rates.straight);
    let diagonal_extra = i64::from(rates.diagonal) - step;
    let horizontal = step * dx.max(dz) + diagonal_extra * dx.min(dz);
    //每格高差可由台阶或攀爬完成，按两者中较低的费用估计。
    let ledge = i64::from(rates.step);
    let climb = i64::from(rates.ladder).min(step + ledge);
    (horizontal + ledge.min(climb) * dy)
        .max(climb * dy + (step + ledge - climb).min(step) * (dx + dz))
        .min(i64::from(i32::MAX)) as i32
}
