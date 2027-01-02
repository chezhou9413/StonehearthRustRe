use std::sync::OnceLock;

use glam::{IVec2, IVec3};

use super::{ConstructionPhase, ConstructionSite, VoxelWorld, collect_exterior_ground_cells};
use crate::entity::Citizen;
use crate::nav::TopologyRegions;
use crate::pathfinder::{FastSet, find_build_path, work_path};
use crate::voxel_world::{CHUNK_SIZE, NAV_BUILT_SOLID, NAV_SCAFFOLD};

mod routes;
pub(super) use routes::ExitRoutes;

//撤离信息只服务当前工地，不写入存档。
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct Retreat {
    routes: OnceLock<ExitRoutes>,
    leaving: FastSet<u32>,
    pub(super) stranded: Option<u32>,
    pub(super) check: (u64, u64),
    pub(super) waiting: Vec<u32>,
    unsafe_stands: FastSet<(IVec3, IVec3)>,
}

//墙和家具会挡住身体或台阶净空，拆站板只会移除其上的落脚点。
#[derive(Clone, Copy)]
pub(super) enum Change<'a> {
    Close(&'a [IVec3]),
    Remove(IVec3),
    Permanent(&'a FastSet<IVec3>),
}

impl Change<'_> {
    //只检查会封住当前通行格的施工批次。
    fn affects_path(self, t: &VoxelWorld) -> bool {
        match self {
            Self::Remove(_) | Self::Permanent(_) => true,
            Self::Close(cells) => cells.iter().any(|p| (0..=2).any(|dy| t.is_walkable(p.x, p.y - dy, p.z))),
        }
    }

    //撤板只影响板上站位，封墙还需扣除居民身体占用的净空。
    fn allows(self, t: &VoxelWorld, b: IVec3) -> bool {
        match self {
            Self::Permanent(ladders) => t.walkable_after_teardown(b, ladders.contains(&b)),
            Self::Remove(p) => b != p + IVec3::Y,
            Self::Close(cells) => !cells.iter().any(|p| p.x == b.x && p.z == b.z
                && (0..t.stand_clearance(b)).contains(&(p.y - b.y))),
        }
    }

    //竣工后只有玩家搭设的固定木梯可以垂直通行。
    fn ladder(self, t: &VoxelWorld, p: IVec3) -> bool {
        match self {
            Self::Permanent(ladders) => ladders.contains(&p),
            _ => t.is_ladder(p.x, p.y, p.z),
        }
    }

    //一次查询同时核对站位和施工后的净空。
    fn walkable(self, t: &VoxelWorld, p: IVec3) -> bool {
        match self {
            Self::Permanent(_) => self.allows(t, p),
            _ => t.is_walkable(p.x, p.y, p.z) && self.allows(t, p),
        }
    }
}

//出口必须在真实地面或铺路上，收走临时梯段后依然站得住。
pub(super) fn ground(t: &VoxelWorld, x: i32, z: i32) -> Option<IVec3> {
    let y = t.surface_y(x, z)? + 1;
    if !t.is_dry_ground(x, z) { return None; }
    let paved = t.nav_flags(x, y, z) & NAV_BUILT_SOLID != 0;
    let p = IVec3::new(x, y + i32::from(paved), z);
    t.walkable_after_teardown(p, false).then_some(p)
}

impl crate::GameWorld {
    //跨层取料、送料和撤离先沿工地通道接到低层，再为短途部分寻找实际交接位置。
    pub(crate) fn site_path(&self, owner: u8, start: IVec3, goals: &[IVec3]) -> Option<Vec<IVec3>> {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::site_path"));
        let t = &self.terrain;
        let dy = goals.iter().map(|p| p.y - start.y).min_by_key(|d| d.abs())?;
        if dy.abs() >= CHUNK_SIZE as i32 {
            //只检查高处的一端，包含外墙三格内的施工梯和站板。
            let high = if dy < 0 { std::slice::from_ref(&start) } else { goals };
            let mut lo = IVec2::MAX;
            let mut hi = IVec2::MIN;
            for p in high {
                let xz = IVec2::new(p.x, p.z);
                lo = lo.min(xz);
                hi = hi.max(xz);
            }
            for i in self.building_candidates(lo - IVec2::splat(3), hi + IVec2::splat(3)) {
                let site = &self.buildings[i];
                if site.size.y < CHUNK_SIZE as i32 { continue; }
                let inside = |p: IVec3| p.y >= site.origin.y + CHUNK_SIZE as i32 && site.in_work_area(t, p);
                if dy < 0 && !inside(start) || dy > 0 && !goals.iter().copied().any(inside) { continue; }
                //首次派工、竣工及读档后按需建表，并行寻路的工人共用同一份结果。
                let routes = site.plan.retreat.routes.get_or_init(|| site.exit_routes(t));
                if dy < 0 {
                    if let Some(mut leg) = routes.descent(t, start, start.y + dy)
                        && let Some(path) = work_path(self, Some(owner), *leg.last()?, goals) {
                        leg.remove(0);
                        leg.extend(path);
                        return Some(leg);
                    }
                } else if let Some(mut leg) = goals.iter().filter(|p| p.y > start.y)
                    .find_map(|&p| routes.descent(t, p, start.y))
                    && let Some(mut path) = work_path(self, Some(owner), start, &[leg.pop()?]) {
                    path.extend(leg.into_iter().rev());
                    return Some(path);
                }
            }
        }
        find_build_path(self, owner, start, goals)
    }
}

impl ConstructionSite {
    //未开始跨层寻路时无需预建回程表。
    pub(super) fn attach_stand(&mut self, t: &VoxelWorld, stand: IVec3) {
        let bounds = self.bounds_xz();
        if let Some(routes) = self.plan.retreat.routes.get_mut() {
            routes.attach(t, bounds, stand);
        }
    }

    //按当前已经完成的地面、楼梯和临时通道计算回程。
    fn exit_routes(&self, t: &VoxelWorld) -> ExitRoutes {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::exit_routes"));
        let exits = collect_exterior_ground_cells(t, self, self.origin);
        ExitRoutes::build(t, self.bounds_xz(), &exits, Change::Close(&[]))
    }

    //包含墙外梯架，排除已走回外围永久地面的居民。
    fn in_work_area(&self, t: &VoxelWorld, p: IVec3) -> bool {
        let (lo, hi) = self.bounds_xz();
        let margin = (lo.x - p.x).max(p.x - hi.x).max(lo.y - p.z).max(p.z - hi.y);
        margin <= 0 || (margin <= 3 && ground(t, p.x, p.z) != Some(p)
            && (t.is_ladder(p.x, p.y, p.z) || t.nav_flags(p.x, p.y - 1, p.z) & NAV_SCAFFOLD != 0))
    }

    //调试面板定位首名实际断路的居民。
    pub fn stranded_worker(&self) -> Option<u32> {
        self.plan.retreat.stranded
    }

    //只在施工或撤场阶段向地面工人请求接梯。
    pub(crate) fn needs_rescue(&self) -> bool {
        if self.phase.evacuating() { return !self.unreachable_cells.is_empty(); }
        matches!(self.phase, ConstructionPhase::Building | ConstructionPhase::PlacingFixtures)
            && self.stranded_worker().is_some()
    }

    //每半个模拟秒用连通区筛查一次，接通后继续引导受困者离开工地。
    pub(super) fn watch_exits(&mut self, t: &VoxelWorld, topology: &TopologyRegions, citizens: &[Citizen]) {
        self.plan.retreat.stranded = None;
        let mut outside = None;
        let mut refresh = false;
        for c in citizens {
            let feet = c.cell_pos();
            if !self.in_work_area(t, feet) {
                self.plan.retreat.leaving.remove(&c.id);
                continue;
            }
            let region = topology.region_of(feet);
            if region == 0 { continue; }
            let exits = outside.get_or_insert_with(|| super::exterior_ground(t, self).into_iter()
                .map(|p| topology.region_of(p)).collect::<FastSet<_>>());
            if !exits.contains(&region) {
                self.plan.retreat.stranded.get_or_insert(c.id);
                self.plan.retreat.leaving.insert(c.id);
            } else if !refresh && feet.y - self.origin.y >= CHUNK_SIZE as i32 {
                //新铺楼板和新接梯段上的工人可能还没有参加过封墙检查。
                refresh = !self.plan.retreat.routes.get().is_some_and(|r| r.follows(t, feet, Change::Close(&[])));
            }
        }
        if refresh {
            self.plan.retreat.routes = self.exit_routes(t).into();
        }
    }

    //同一批落锤只对受影响的路线做一次反向连通检查，所有楼层共享结果。
    pub(super) fn safe_change(&mut self, t: &VoxelWorld, citizens: &[Citizen], change: Change<'_>,
        closing: Option<IVec3>) -> bool {
        if !change.affects_path(t) { return true; }
        let mut affected = Vec::new();
        for c in citizens {
            let start = c.cell_pos();
            if !self.in_work_area(t, start) || !t.is_walkable(start.x, start.y, start.z) { continue; }
            if !self.plan.retreat.routes.get().is_some_and(|r| r.follows(t, start, change)) {
                affected.push((c.id, start));
            }
        }
        if affected.is_empty() { return true; }
        let exits = collect_exterior_ground_cells(t, self, self.origin);
        let bounds = self.bounds_xz();
        let retreat = &mut self.plan.retreat;
        let after = ExitRoutes::build(t, bounds, &exits, change);
        let mut before = None;
        let mut safe = true;
        for (id, start) in affected {
            if after.contains(start) { continue; }
            //只有原来能出去、这次会被封住的居民才需要先撤离。
            let unchanged = Change::Close(&[]);
            if !retreat.routes.get().is_some_and(|r| r.follows(t, start, unchanged))
                && !before.get_or_insert_with(|| ExitRoutes::build(t, bounds, &exits, unchanged)).contains(start) {
                continue;
            }
            let Some(target) = closing else { return false; };
            retreat.leaving.insert(id);
            retreat.unsafe_stands.insert((target, start));
            safe = false;
        }
        if safe { retreat.routes = after.into(); }
        safe
    }

    //先让留在封口里侧的工人撤出，再从外侧继续施工。
    pub(super) fn leaving_site(&self, t: &VoxelWorld, c: &Citizen) -> bool {
        self.plan.retreat.leaving.contains(&c.id) && self.in_work_area(t, c.cell_pos())
    }
}

impl Retreat {
    //续砌与重新派工都要避开会把人封在墙内的工位。
    pub(super) fn avoids_closure(&self, target: IVec3, stand: IVec3) -> bool {
        !self.unsafe_stands.contains(&(target, stand))
    }

    //同一封口避免重复从刚刚判定危险的一侧落锤。
    pub(super) fn avoid_inside(&self, target: IVec3, goals: &mut Vec<IVec3>) {
        if !self.unsafe_stands.is_empty() {
            goals.retain(|&p| self.avoids_closure(target, p));
        }
    }

    //新梯段和站板可能给原先的死角接通另一条路。
    pub(super) fn support_added(&mut self) {
        self.unsafe_stands.clear();
    }
}
