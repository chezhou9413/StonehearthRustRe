use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

use glam::IVec3;

use crate::nav::TopologyRegions;
use crate::voxel_world::{CHUNK_SIZE, VoxelWorld};

const MAX_EXPANDED_NODES: usize = 3200;
const COARSE_STEP: i32 = 8;
const MAX_COARSE_NODES: usize = 450;

// 面向 IVec3 的轻量整数哈希器（比默认 SipHash 快约 4~5 倍，大幅降低 3D A* 寻路 CPU 耗时）
#[derive(Default)]
pub(crate) struct FastCoordHasher {
    state: u64,
}

impl Hasher for FastCoordHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.state
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.state = self
                .state
                .rotate_left(5)
                .bitxor(b as u64)
                .wrapping_mul(0x517cc1b727220a95);
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.write_i32(i as i32);
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.state = self
            .state
            .rotate_left(7)
            .bitxor(i as u32 as u64)
            .wrapping_mul(0x517cc1b727220a95);
    }
}

trait BitXorExt {
    fn bitxor(self, rhs: Self) -> Self;
}

impl BitXorExt for u64 {
    #[inline]
    fn bitxor(self, rhs: Self) -> Self {
        self ^ rhs
    }
}

type FastHashBuilder = BuildHasherDefault<FastCoordHasher>;
pub(crate) type FastMap<K, V> = HashMap<K, V, FastHashBuilder>;
pub(crate) type FastSet<K> = HashSet<K, FastHashBuilder>;

#[derive(Clone, Copy, Eq, PartialEq)]
struct OpenNode {
    f_score: i32,
    g_score: i32,
    pos: IVec3,
}

impl Ord for OpenNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f_score
            .cmp(&self.f_score)
            .then_with(|| self.g_score.cmp(&other.g_score))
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
struct PathSearch {
    goals: FastSet<IVec3>,
    open: BinaryHeap<OpenNode>,
    reached: FastMap<IVec3, (i32, IVec3)>,
    walkable: Vec<CostTile>,
    roads: bool,
    epoch: u32,
    coarse_open: BinaryHeap<OpenNode>,
    coarse_came: FastMap<(i32, i32), (i32, (i32, i32), IVec3)>,
}

thread_local! {
    static SEARCH: RefCell<PathSearch> = RefCell::new(PathSearch::default());
}

impl PathSearch {
    //不同任务复用同一条线程上的搜索空间，旧目标和通行缓存只在一次寻路内有效。
    fn reset(&mut self, world: &VoxelWorld) {
        self.roads = world.has_roads();
        self.goals.clear();
        self.open.clear();
        self.reached.clear();
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 { self.walkable.clear(); }
        if self.walkable.is_empty() {
            self.walkable.resize_with(256, || CostTile {
                origin: IVec3::ZERO, epoch: self.epoch.wrapping_sub(1), cells: [(0, 0); 64],
            });
        }
    }

    //同一体素的正交与对角代价只计算一次。道路、水面和梯段仍按实际前进方向收费。
    #[inline]
    fn costs(&mut self, world: &VoxelWorld, cell: IVec3) -> Option<(u8, u8)> {
        let origin = IVec3::new(cell.x >> 3, cell.y, cell.z >> 3);
        let slot = (origin.x + origin.z * 17 + origin.y * 67) as usize & 255;
        let tile = &mut self.walkable[slot];
        if tile.epoch != self.epoch || tile.origin != origin {
            tile.origin = origin;
            tile.epoch = self.epoch;
            tile.cells.fill((0, 0));
        }
        //两项步价都大于零，(0,0) 表示未查，(0,1) 表示不可走。
        let costs = &mut tile.cells[((cell.z & 7) * 8 + (cell.x & 7)) as usize];
        if costs.1 == 0 { *costs = world.walk_costs(cell).unwrap_or((0, 1)); }
        (costs.0 != 0).then_some(*costs)
    }

    //用一次查表记录较短路径的代价和前驱，等代价时保留先到的前驱。
    fn visit(&mut self, next: IVec3, parent: IVec3, cost: i32, min: IVec3, max: IVec3) {
        let record = self.reached.entry(next).or_insert((i32::MAX, parent));
        if cost < record.0 {
            *record = (cost, parent);
            self.open.push(OpenNode {
                pos: next,
                g_score: cost,
                f_score: cost + aabb_heuristic(next, min, max, self.roads),
            });
        }
    }
}

//先用 A* 直接寻路，必要时沿粗网格分段搜索。
pub fn find_path(world: &VoxelWorld, start: IVec3, goal: IVec3) -> Option<Vec<IVec3>> {
    find_path_to_any(world, start, &[goal])
}

//敌方单位不能自行开门。破门者另行选择门外的站位，门被毁后才允许穿过。
pub fn find_path_hostile(world: &VoxelWorld, start: IVec3, goal: IVec3) -> Option<Vec<IVec3>> {
    find_path_hostile_to_any(world, start, &[goal])
}

//攻城时按实际步行代价选择可达的门边、炮台或陷阱。
pub(crate) fn find_path_hostile_to_any(world: &VoxelWorld, start: IVec3, goals: &[IVec3]) -> Option<Vec<IVec3>> {
    SEARCH.with_borrow_mut(|search| {
        search_path(search, world, start, goals, true)
            .or_else(|| hierarchical_fallback(search, world, start, goals, true))
    })
}

// 多目标 3D A* 寻路：对任意数量目标格采用 O(1) 目标包围盒启发值，长距离自动启用 8×8 粗网格分层引导
pub fn find_path_to_any(world: &VoxelWorld, start: IVec3, goals: &[IVec3]) -> Option<Vec<IVec3>> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::find_path_to_any"));
    SEARCH.with_borrow_mut(|search| {
        if let Some(p) = search_path(search, world, start, goals, false) {
            return Some(p);
        }
        hierarchical_fallback(search, world, start, goals, false)
    })
}

//派工与送货使用实际连通的分块引导远途搜索，地下站位不投影到地表。
pub(crate) fn work_path(game: &crate::GameWorld, start: IVec3, goals: &[IVec3]) -> Option<Vec<IVec3>> {
    SEARCH.with_borrow_mut(|search| search_inside(search, &game.terrain, start, goals, Some(&game.topology), |_| true))
}

//工位全部高于一步台阶时，从楼面同时沿梯子往回找工人，避免先搜遍楼下的空地。
pub(crate) fn find_build_path(game: &crate::GameWorld, start: IVec3, goals: &[IVec3]) -> Option<Vec<IVec3>> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::find_build_path"));
    let world = &game.terrain;
    if goals.is_empty() { return None; }
    if goals.iter().any(|p| p.y <= start.y + 1) || !world.is_walkable(start.x, start.y, start.z) {
        return work_path(game, start, goals);
    }
    SEARCH.with_borrow_mut(|search| {
        search.reset(world);
        for &p in goals {
            if search.costs(world, p).is_some() { search.visit(p, p, 0, start, start); }
        }
        search_open(search, world, (start, start), true, Some((&game.topology, start, goals)),
            |_, _| true, |_, p| p == start)?;
        //反向搜索的前驱就是工人下一步要走的格子，根节点为选中的真实工位。
        let mut path = Vec::new();
        let mut at = start;
        loop {
            let next = search.reached[&at].1;
            if next == at { break; }
            path.push(next);
            at = next;
        }
        Some(path)
    })
}

// 粗网格（8×8 宏格）分层引导回退：解决 1280×1280 大图长距离绕山/绕河触及细搜上限的假不可达问题
fn hierarchical_fallback(
    search: &mut PathSearch,
    world: &VoxelWorld,
    start: IVec3,
    goals: &[IVec3],
    hostile: bool,
) -> Option<Vec<IVec3>> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::hierarchical_fallback"));
    let target = goals
        .iter()
        .copied()
        .filter(|g| (!hostile || !world.hostile_blocked(*g)) && world.is_walkable(g.x, g.y, g.z))
        .min_by_key(|g| (g.x - start.x).abs() + (g.z - start.z).abs())?;
    let manhattan = (target.x - start.x).abs() + (target.z - start.z).abs();
    if manhattan <= 24 {
        return None;
    }
    let sx = start.x.div_euclid(COARSE_STEP);
    let sz = start.z.div_euclid(COARSE_STEP);
    let gx = target.x.div_euclid(COARSE_STEP);
    let gz = target.z.div_euclid(COARSE_STEP);
    if sx == gx && sz == gz {
        return None;
    }

    let sample_macro = |mx: i32, mz: i32| -> Option<IVec3> {
        let cx = mx * COARSE_STEP + COARSE_STEP / 2;
        let cz = mz * COARSE_STEP + COARSE_STEP / 2;
        for (ox, oz) in [(0, 0), (2, 0), (-2, 0), (0, 2), (0, -2)] {
            let x = cx + ox;
            let z = cz + oz;
            if let Some(sy) = world.surface_y(x, z) {
                let y = sy + 1;
                if world.is_walkable(x, y, z) {
                    return Some(IVec3::new(x, y, z));
                }
            }
        }
        None
    };

    search.coarse_open.clear();
    search.coarse_came.clear();
    let h0 = ((gx - sx).abs() + (gz - sz).abs()) * 10;
    search.coarse_came.insert((sx, sz), (0, (sx, sz), start));
    search.coarse_open.push(OpenNode {
        f_score: h0,
        g_score: 0,
        pos: IVec3::new(sx, 0, sz),
    });

    let mut reached_goal = None;
    let mut expanded = 0usize;
    while let Some(cur) = search.coarse_open.pop() {
        let key = (cur.pos.x, cur.pos.z);
        if key == (gx, gz) {
            reached_goal = Some(key);
            break;
        }
        expanded += 1;
        if expanded >= MAX_COARSE_NODES {
            break;
        }
        let cur_world = search.coarse_came[&key].2;
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let nk = (key.0 + dx, key.1 + dz);
            if nk.0 < 0 || nk.1 < 0 {
                continue;
            }
            let Some(nw) = (if nk == (gx, gz) { Some(target) } else { sample_macro(nk.0, nk.1) }) else {
                continue;
            };
            // 相邻宏格高度差超过 6 格时跳过不可直攀峭壁
            if (nw.y - cur_world.y).abs() > 6 {
                continue;
            }
            let water_pen = if world.is_deep_water_swim(nw.x, nw.y, nw.z) { 40 } else { 0 };
            let ng = cur.g_score + 10 + (nw.y - cur_world.y).abs() * 2 + water_pen;
            if search.coarse_came.get(&nk).is_none_or(|e| ng < e.0) {
                search.coarse_came.insert(nk, (ng, key, nw));
                let nh = ((gx - nk.0).abs() + (gz - nk.1).abs()) * 10;
                search.coarse_open.push(OpenNode {
                    f_score: ng + nh,
                    g_score: ng,
                    pos: IVec3::new(nk.0, 0, nk.1),
                });
            }
        }
    }

    let end_key = reached_goal?;
    if end_key == (sx, sz) {
        return None;
    }
    let mut macro_chain = Vec::new();
    let mut cur = end_key;
    while cur != (sx, sz) {
        let entry = search.coarse_came[&cur];
        macro_chain.push(entry.2);
        cur = entry.1;
    }
    macro_chain.reverse();

    //沿粗网格路标拼接路径，只有到达目标格才返回成功。
    let mut stitched = Vec::new();
    let mut seg_start = start;
    let step_stride = (macro_chain.len() / 5).max(3);
    let mut cursor = step_stride.min(macro_chain.len()) - 1;
    let mut segments = 0usize;
    while segments < 6 {
        segments += 1;
        let is_final = cursor + 1 >= macro_chain.len();
        let seg = if is_final {
            search_path(search, world, seg_start, goals, hostile)?
        } else {
            search_path(search, world, seg_start, &[macro_chain[cursor]], hostile)?
        };
        if let Some(&last) = seg.last() {
            seg_start = last;
            stitched.extend(seg);
        }
        if is_final {
            return Some(stitched);
        }
        cursor = (cursor + step_stride).min(macro_chain.len() - 1);
    }
    None
}

//普通寻路不限制可行区域。
fn search_path(search: &mut PathSearch, world: &VoxelWorld, start: IVec3, goals: &[IVec3], hostile: bool) -> Option<Vec<IVec3>> {
    search_inside(search, world, start, goals, None, |p| !hostile || !world.hostile_blocked(p))
}

//牧场最多五十格见方，直接在栏内搜索，避免跨界捷径掩盖栏内的绕行路线。
pub(crate) fn pasture_path(world: &VoxelWorld, start: IVec3, goals: &[IVec3], zone: &crate::PastureZone) -> Option<Vec<IVec3>> {
    if !zone.contains(start) { return None; }
    SEARCH.with_borrow_mut(|search| search_inside(search, world, start, goals, None, |p|
        zone.contains(p) && !world.pasture_barriers.contains(&p)))
}

//搜索时同时限制候选目标、中途落脚点和斜向行走需要的两侧空地。
fn search_inside(search: &mut PathSearch, world: &VoxelWorld, start: IVec3, goals: &[IVec3], topology: Option<&TopologyRegions>,
                 inside: impl Fn(IVec3) -> bool) -> Option<Vec<IVec3>> {
    search.reset(world);
    let mut goal_min = IVec3::splat(i32::MAX);
    let mut goal_max = IVec3::splat(i32::MIN);

    for &g in goals {
        if inside(g) && search.costs(world, g).is_some() && search.goals.insert(g) {
            goal_min = goal_min.min(g);
            goal_max = goal_max.max(g);
        }
    }
    if search.goals.is_empty() {
        return None;
    }
    search_stands(search, world, start, (goal_min, goal_max), topology.map(|t| (t, goals)), |_, p| inside(p),
        |s, cell| s.goals.contains(&cell))
}

//改送时复用仓库站位表，远途与原预约使用相同的通路。
pub(crate) fn receiving_path(game: &crate::GameWorld, start: IVec3, bounds: (IVec3, IVec3), goals: &[IVec3],
    accepts: impl Fn(IVec3) -> bool) -> Option<Vec<IVec3>> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::receiving_path"));
    SEARCH.with_borrow_mut(|search| {
        search.reset(&game.terrain);
        search_stands(search, &game.terrain, start, bounds, Some((&game.topology, goals)), |_, _| true, |_, p| accepts(p))
    })
}

//近处直接查找出手位置。敌人不能通行城门，不使用居民的连通图。
pub(crate) fn path_to_stand(game: &crate::GameWorld, start: IVec3, bounds: (IVec3, IVec3), hostile: bool,
                            accepts: impl Fn(IVec3) -> bool) -> Option<Vec<IVec3>> {
    let world = &game.terrain;
    let guide = (!hostile).then_some((&game.topology, &[][..]));
    let (lo, hi) = bounds;
    SEARCH.with_borrow_mut(|search| {
        search.reset(world);
        search_stands(search, world, start, bounds, guide, |_, p| !hostile || !world.hostile_blocked(p), |_, cell| {
            cell.cmpge(lo).all() && cell.cmple(hi).all()
                && (cell != start || world.is_walkable(cell.x, cell.y, cell.z)) && accepts(cell)
        })
    })
}

//在作业范围内按实际步行代价找最近的可用位置，梯子和台阶与普通寻路共用通行规则。
pub(crate) fn nearby_path(world: &VoxelWorld, start: IVec3, allowed_step: impl Fn(IVec3, IVec3) -> bool,
                          accepts: impl Fn(IVec3) -> bool) -> Option<Vec<IVec3>> {
    let extent = IVec3::new(world.size_x(), world.size_y(), world.size_z());
    SEARCH.with_borrow_mut(|search| {
        search.reset(world);
        search_stands(search, world, start, (IVec3::ZERO, extent), None, allowed_step, |_, cell| {
            (cell != start || world.is_walkable(cell.x, cell.y, cell.z)) && accepts(cell)
        })
    })
}

//目标包围盒只用于估算剩余路程，经过的格子仍受通行规则和任务区域约束。
fn search_stands(search: &mut PathSearch, world: &VoxelWorld, start: IVec3, bounds: (IVec3, IVec3),
                 guide: Option<(&TopologyRegions, &[IVec3])>,
                 allowed_step: impl Fn(IVec3, IVec3) -> bool,
                 arrived: impl Fn(&PathSearch, IVec3) -> bool) -> Option<Vec<IVec3>> {
    search.visit(start, start, 0, bounds.0, bounds.1);
    let end = search_open(search, world, bounds, false, guide.map(|(t, goals)| (t, start, goals)), allowed_step, arrived)?;
    if end == start { return Some(vec![start]); }
    Some(reconstruct_path(&search.reached, start, end))
}

//两个方向共用通行规则和搜索预算。道路与水域费用始终按工人实际走入的格子计算。
fn search_open(search: &mut PathSearch, world: &VoxelWorld, bounds: (IVec3, IVec3), reverse: bool,
               guide: Option<(&TopologyRegions, IVec3, &[IVec3])>,
               allowed_step: impl Fn(IVec3, IVec3) -> bool,
               arrived: impl Fn(&PathSearch, IVec3) -> bool) -> Option<IVec3> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::search_open"));
    let (goal_min, goal_max) = bounds;
    const ORTHO_DIRS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    const DIAG_DIRS: [(i32, i32); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

    let mut corridor = None;
    let mut expanded = 0usize;
    while let Some(current) = search.open.pop() {
        if current.g_score > search.reached[&current.pos].0 {
            continue;
        }
        if arrived(search, current.pos) {
            sh_assets::profile::count("sim.pathfinder.find_way_spread_nodes", expanded);
            return Some(current.pos);
        }
        //保留已经搜过的前驱和队列，到达常规上限后只在连通路线经过的分块内继续展开。
        if expanded == MAX_EXPANDED_NODES && corridor.is_none() {
            let Some((topology, start, goals)) = guide else { break };
            //远程攻击和治疗没有固定终点，耗尽近程预算时才在实际射程内找一格作为引导。
            let stand;
            let goals = if goals.is_empty() {
                stand = topology.find_in_box(topology.region_of(start), goal_min, goal_max, |p| arrived(search, p))?;
                std::slice::from_ref(&stand)
            } else { goals };
            corridor = topology.corridor(world, start, goals);
            if corridor.is_none() { break; }
        }
        if let Some(chunks) = &corridor && !chunks.contains(&(current.pos / CHUNK_SIZE as i32)) { continue; }
        expanded += 1;

        let from = if reverse { search.costs(world, current.pos) } else { None };
        //上下攀爬木梯。
        let cur_on_ladder = world.is_ladder(current.pos.x, current.pos.y, current.pos.z);
        for dy in [1, -1] {
            let ny = current.pos.y + dy;
            if !(cur_on_ladder || world.is_ladder(current.pos.x, ny, current.pos.z)) { continue; }
            let next = IVec3::new(current.pos.x, ny, current.pos.z);
            if !allowed_step(current.pos, next) || search.costs(world, next).is_none() { continue; }
            search.visit(next, current.pos, current.g_score + 12, goal_min, goal_max);
        }

        //正交方向同时检查平地、台阶和多层梯架。
        let up_headroom = !world.is_blocked(current.pos.x, current.pos.y + 2, current.pos.z);
        let cy = current.pos.y;
        let mut level_open = [false; 4];
        for (side, (dx, dz)) in ORTHO_DIRS.into_iter().enumerate() {
            let nx = current.pos.x + dx;
            let nz = current.pos.z + dz;

            let candidates = [
                (cy, true),
                (cy + 1, up_headroom),
                (cy - 1, !world.is_blocked(nx, cy + 1, nz)),
            ];

            for (ny, headroom_ok) in candidates {
                let next = IVec3::new(nx, ny, nz);
                if !headroom_ok || !allowed_step(current.pos, next) { continue; }
                let Some(costs) = search.costs(world, next) else { continue };
                if ny == cy { level_open[side] = true; }
                let step_cost = i32::from(from.unwrap_or(costs).0) + if ny != cy { 5 } else { 0 };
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
            if !allowed_step(current.pos, next) { continue; }
            let Some(costs) = search.costs(world, next) else { continue };
            let step_cost = i32::from(from.unwrap_or(costs).1);
            search.visit(next, current.pos, current.g_score + step_cost, goal_min, goal_max);
        }
    }

    sh_assets::profile::count("sim.pathfinder.find_way_spread_nodes", expanded);
    sh_assets::profile::count("sim.pathfinder.path_search", 1);
    None
}

//按地图实际最低步价估算目标距离。台阶能同时缩短水平和垂直距离。
#[inline]
fn aabb_heuristic(p: IVec3, mn: IVec3, mx: IVec3, roads: bool) -> i32 {
    let dx = (mn.x - p.x).max(0).max(p.x - mx.x);
    let dy = (mn.y - p.y).max(0).max(p.y - mx.y);
    let dz = (mn.z - p.z).max(0).max(p.z - mx.z);
    let (step, diagonal_extra) = if roads { (8, 3) } else { (10, 4) };
    let horizontal = step * dx.max(dz) + diagonal_extra * dx.min(dz);
    //爬梯每格需 12，改走台阶同时前进一格至少再付 step + 5 - 12。
    (horizontal + 5 * dy).max(12 * dy + (step - 7) * (dx + dz))
}

//从终点回溯到起点，按居民行走顺序返回途经格。
fn reconstruct_path(reached: &FastMap<IVec3, (i32, IVec3)>, start: IVec3, mut current: IVec3) -> Vec<IVec3> {
    let mut path = Vec::with_capacity(32);
    while current != start {
        path.push(current);
        current = reached[&current].1;
    }
    path.reverse();
    path
}
