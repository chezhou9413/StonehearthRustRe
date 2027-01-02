use std::cell::RefCell;
use glam::IVec3;
pub(crate) use ironvoxel::coords::{FastMap, FastSet};
use ironvoxel::navigation::{self, AStar, Hierarchy, Navigation, StepCosts};

use crate::nav::TopologyRegions;
use crate::voxel_world::VoxelWorld;
mod mounted;
pub use mounted::{mounted_path, mounted_stand};

const MAX_EXPANDED_NODES: usize = 3200;
//行军和返城不占普通派工的查询名额，复杂地形允许沿连通走廊搜索更远。
const MARCH_NODES: usize = MAX_EXPANDED_NODES * 8;
const COARSE_STEP: i32 = 8;
const MAX_COARSE_NODES: usize = 450;

//一次寻路只读取一次城镇的道路速度，避免并行派工时混用旗帜效果。
#[derive(Clone, Copy)]
struct WalkMap<'a> {
    terrain: &'a VoxelWorld,
    road: (u8, u8),
}

impl<'a> WalkMap<'a> {
    //动物、敌人和通用地形查询沿用普通道路代价。
    fn normal(terrain: &'a VoxelWorld) -> Self {
        Self { terrain, road: (8, 11) }
    }

    //按居民实际步速把道路距离换算成时间，与平地的十点和十四点对应。
    fn town(game: &'a crate::GameWorld, owner: u8) -> Self {
        let speed = game.town(owner).road_speed();
        Self { terrain: &game.terrain, road: ((10.0 / speed).round() as u8, (14.0 / speed).round() as u8) }
    }
}

impl Navigation for WalkMap<'_> {
    //有道路时用道路的最低代价进行估算。
    fn rates(&self) -> StepCosts {
        let (straight, diagonal) = if self.terrain.has_roads() { self.road } else { (10, 14) };
        StepCosts { straight: straight.into(), diagonal: diagonal.into(), step: 5, ladder: 12 }
    }

    //通行成本包含地表、道路和涉水影响。
    fn walk_costs(&self, cell: IVec3) -> Option<(u8, u8)> { self.terrain.walk_costs(cell, self.road) }

    //普通地面最贵的一步是斜走十四点。下水时一次计入绕行一个分块的代价，水中连续移动仍按水深计费。
    fn step_cost(&self, from: IVec3, cost: u8) -> i32 {
        let enter_water = cost > 14 && !self.terrain.get(from.x, from.y, from.z).is_water();
        i32::from(cost) + if enter_water { crate::CHUNK_SIZE as i32 * 10 } else { 0 }
    }

    //读取实际梯架占地。
    fn is_ladder(&self, x: i32, y: i32, z: i32) -> bool { self.terrain.is_ladder(x, y, z) }

    //检查台阶上方是否有足够净空。
    fn is_blocked(&self, x: i32, y: i32, z: i32) -> bool { self.terrain.is_blocked(x, y, z) }

    //与地形连通表共用上岸判定。
    fn can_climb_bank(&self, water: IVec3, bank: IVec3) -> bool {
        self.terrain.can_climb_bank(water, bank)
    }
}

impl VoxelWorld {
    //仅允许从水层顶格跨到有支撑的岸边，低桥下不能穿过桥面上岸。
    pub(crate) fn can_climb_bank(&self, water: IVec3, bank: IVec3) -> bool {
        self.get(water.x, water.y, water.z).is_water()
            && self.get(water.x, water.y + 1, water.z).is_air()
            && self.is_solid_support(bank.x, bank.y - 1, bank.z)
            && !self.is_blocked(water.x, water.y + 2, water.z)
            && !self.is_blocked(water.x, water.y + 3, water.z)
    }
}

//细搜使用引擎队列，世界的宏观路线还要考虑水域与山地。
#[derive(Default)]
struct PathSearch {
    route: AStar,
    coarse: Hierarchy,
}

thread_local! {
    static SEARCH: RefCell<PathSearch> = RefCell::new(PathSearch::default());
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
pub(crate) fn work_path(game: &crate::GameWorld, owner: Option<u8>, start: IVec3, goals: &[IVec3]) -> Option<Vec<IVec3>> {
    let map = owner.map_or_else(|| WalkMap::normal(&game.terrain), |id| WalkMap::town(game, id));
    SEARCH.with_borrow_mut(|search| search_inside(search, map, start, goals, Some(&game.topology), MAX_EXPANDED_NODES, |_| true))
}

//军事移动仍受真实站位、台阶、城门和连通性约束。
pub(crate) fn march_path(game: &crate::GameWorld, owner: u8, start: IVec3, goals: &[IVec3]) -> Option<Vec<IVec3>> {
    SEARCH.with_borrow_mut(|search| search_inside(search, WalkMap::town(game, owner), start, goals, Some(&game.topology), MARCH_NODES, |_| true))
}

//连通表已包含站位判定。隔墙、隔层的不可达目标不参与估算范围和反向搜索。
fn walkable_goals<'a>(world: &'a VoxelWorld, start: IVec3, goals: &'a [IVec3], topology: Option<&'a TopologyRegions>)
    -> impl Iterator<Item = IVec3> + 'a {
    let region = topology.and_then(|t| t.search_region(world, start).map(|id| (t, id)));
    goals.iter().copied().filter(move |&g| match region {
        Some((t, id)) => t.region_of(g) == id,
        None => world.is_walkable(g.x, g.y, g.z),
    })
}

//工位全部高于一步台阶时，从楼面同时沿梯子往回找工人，避免先搜遍楼下的空地。
pub(crate) fn find_build_path(game: &crate::GameWorld, owner: u8, start: IVec3, goals: &[IVec3]) -> Option<Vec<IVec3>> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::find_build_path"));
    let world = &game.terrain;
    if goals.is_empty() { return None; }
    if goals.iter().any(|p| p.y <= start.y + 1) || !world.is_walkable(start.x, start.y, start.z) {
        return work_path(game, Some(owner), start, goals);
    }
    SEARCH.with_borrow_mut(|search| {
        let map = WalkMap::town(game, owner);
        search.route.reset(&map);
        for p in walkable_goals(world, start, goals, Some(&game.topology)) {
            search.route.visit(p, p, 0, start, start);
        }
        search_open(search, map, (start, start), true, Some((&game.topology, start, goals)), MAX_EXPANDED_NODES,
            |_, _| true, |_, p| p == start)?;
        //反向搜索的前驱就是工人下一步要走的格子，根节点为选中的真实工位。
        let mut path = Vec::new();
        let mut at = start;
        loop {
            let next = search.route.parent(at);
            if next == at { break; }
            path.push(next);
            at = next;
        }
        Some(path)
    })
}

//长途绕山或过河时按地表代价选择分段路标。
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
    let sample_macro = |mx: i32, mz: i32| -> Option<IVec3> {
        if mx < 0 || mz < 0 { return None; }
        let cx = mx * COARSE_STEP + COARSE_STEP / 2;
        let cz = mz * COARSE_STEP + COARSE_STEP / 2;
        let mut wet = None;
        for (ox, oz) in [(0, 0), (2, 0), (-2, 0), (0, 2), (0, -2)] {
            let x = cx + ox;
            let z = cz + oz;
            if let Some(sy) = world.surface_y(x, z) {
                if let Some(deck) = world.bridge_stand(x, z) { return Some(deck); }
                let p = world.water_stand(IVec3::new(x, sy + 1, z));
                if world.is_walkable(x, p.y, z) {
                    if !world.get(x, p.y, z).is_water() { return Some(p); }
                    wet.get_or_insert(p);
                }
            }
        }
        //窄桥可能恰好位于常规采样点之间，不把分段终点强制放进河里。
        if wet.is_some() {
            for offset in -(COARSE_STEP / 2)..COARSE_STEP / 2 {
                if let Some(deck) = world.bridge_stand(cx + offset, cz).or_else(|| world.bridge_stand(cx, cz + offset)) {
                    return Some(deck);
                }
            }
        }
        wet
    };

    let macro_chain = search.coarse.waypoints(
        start, target, COARSE_STEP, MAX_COARSE_NODES, sample_macro,
        |from, to| {
            let rise = from.y.abs_diff(to.y);
            if rise > 6 { return None; }
            let water = if world.get(to.x, to.y, to.z).is_water() { 40 } else { 0 };
            Some(rise * 2 + water)
        },
    )?;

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
    search_inside(search, WalkMap::normal(world), start, goals, None, MAX_EXPANDED_NODES, |p| !hostile || !world.hostile_blocked(p))
}

//牧场最多五十格见方，直接在栏内搜索，避免跨界捷径掩盖栏内的绕行路线。
pub(crate) fn pasture_path(world: &VoxelWorld, start: IVec3, goals: &[IVec3], zone: &crate::PastureZone) -> Option<Vec<IVec3>> {
    if !zone.contains(start) { return None; }
    SEARCH.with_borrow_mut(|search| search_inside(search, WalkMap::normal(world), start, goals, None, MAX_EXPANDED_NODES, |p|
        zone.contains(p) && !world.pasture_barriers.contains(&p)))
}

//搜索时同时限制候选目标、中途落脚点和斜向行走需要的两侧空地。
fn search_inside(search: &mut PathSearch, map: WalkMap<'_>, start: IVec3, goals: &[IVec3], topology: Option<&TopologyRegions>,
                 budget: usize, inside: impl Fn(IVec3) -> bool) -> Option<Vec<IVec3>> {
    search.route.reset(&map);
    let mut goal_min = IVec3::splat(i32::MAX);
    let mut goal_max = IVec3::splat(i32::MIN);

    for g in walkable_goals(map.terrain, start, goals, topology) {
        if inside(g) && search.route.goals.insert(g) {
            goal_min = goal_min.min(g);
            goal_max = goal_max.max(g);
        }
    }
    if search.route.goals.is_empty() {
        return None;
    }
    search_stands(search, map, start, (goal_min, goal_max), topology.map(|t| (t, goals)), budget, |_, p| inside(p),
        |s, cell| s.goals.contains(&cell))
}

//改送时复用仓库站位表，远途与原预约使用相同的通路。
pub(crate) fn receiving_path(game: &crate::GameWorld, owner: u8, start: IVec3, bounds: (IVec3, IVec3), goals: &[IVec3],
    accepts: impl Fn(IVec3) -> bool) -> Option<Vec<IVec3>> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::receiving_path"));
    SEARCH.with_borrow_mut(|search| {
        let map = WalkMap::town(game, owner);
        search.route.reset(&map);
        search_stands(search, map, start, bounds, Some((&game.topology, goals)), MAX_EXPANDED_NODES, |_, _| true, |_, p| accepts(p))
    })
}

//近处直接查找出手位置。敌人不能通行城门，不使用居民的连通图。
pub(crate) fn path_to_stand(game: &crate::GameWorld, start: IVec3, bounds: (IVec3, IVec3), hostile: bool,
                            accepts: impl Fn(IVec3) -> bool) -> Option<Vec<IVec3>> {
    let world = &game.terrain;
    let guide = (!hostile).then_some((&game.topology, &[][..]));
    let (lo, hi) = bounds;
    SEARCH.with_borrow_mut(|search| {
        let map = WalkMap::normal(world);
        search.route.reset(&map);
        let budget = if hostile { MAX_EXPANDED_NODES } else { MARCH_NODES };
        search_stands(search, map, start, bounds, guide, budget, |_, p| !hostile || !world.hostile_blocked(p), |_, cell| {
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
        let map = WalkMap::normal(world);
        search.route.reset(&map);
        search_stands(search, map, start, (IVec3::ZERO, extent), None, MAX_EXPANDED_NODES, allowed_step, |_, cell| {
            (cell != start || world.is_walkable(cell.x, cell.y, cell.z)) && accepts(cell)
        })
    })
}

//目标包围盒只用于估算剩余路程，经过的格子仍受通行规则和任务区域约束。
fn search_stands(search: &mut PathSearch, map: WalkMap<'_>, start: IVec3, bounds: (IVec3, IVec3),
                 guide: Option<(&TopologyRegions, &[IVec3])>, budget: usize,
                 allowed_step: impl Fn(IVec3, IVec3) -> bool,
                 arrived: impl Fn(&AStar, IVec3) -> bool) -> Option<Vec<IVec3>> {
    search.route.visit(start, start, 0, bounds.0, bounds.1);
    let end = search_open(search, map, bounds, false, guide.map(|(t, goals)| (t, start, goals)), budget, allowed_step, arrived)?;
    if end == start { return Some(vec![start]); }
    Some(search.route.path(start, end))
}

//两个方向共用通行规则和搜索预算。道路与水域费用始终按工人实际走入的格子计算。
fn search_open(search: &mut PathSearch, map: WalkMap<'_>, bounds: (IVec3, IVec3), reverse: bool,
               guide: Option<(&TopologyRegions, IVec3, &[IVec3])>, budget: usize,
               allowed_step: impl Fn(IVec3, IVec3) -> bool,
               arrived: impl Fn(&AStar, IVec3) -> bool) -> Option<IVec3> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::search_open"));
    let corridor = |route: &AStar| {
        let (topology, start, goals) = guide?;
        let stand;
        let goals = if goals.is_empty() {
            stand = topology.find_in_box(topology.region_of(start), bounds.0, bounds.1, |p| arrived(route, p))?;
            std::slice::from_ref(&stand)
        } else { goals };
        topology.corridor(map.terrain, start, goals)
    };
    let end = navigation::search_open(&mut search.route, &map, bounds, reverse, budget,
        corridor, allowed_step, &arrived);
    sh_assets::profile::count("sim.pathfinder.find_way_spread_nodes", search.route.expanded);
    if end.is_none() { sh_assets::profile::count("sim.pathfinder.path_search", 1); }
    end
}
