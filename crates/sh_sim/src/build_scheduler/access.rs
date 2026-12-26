
use glam::{IVec2, IVec3, Vec3};
use crate::pathfinder::{FastMap, FastSet};
use crate::{BuildWorkKind, ConstructionSite, GameWorld, LadderCell, ScaffoldCell};
use crate::voxel_world::{NAV_BUILT_SOLID, NAV_ENTITY_BLOCKED, NAV_LADDER, NAV_PORTAL, NAV_SCAFFOLD, NAV_TERRAIN_SOLID};
use super::{hammer_path, site_reach_cells};

mod approach;
mod escape;
mod span;

const SIDES: [IVec3; 4] = [IVec3::Z, IVec3::NEG_Z, IVec3::X, IVec3::NEG_X];

//挖地基、砌墙和装配件各有自己的接触面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target { Foundation, Voxel, Fixture }

//连通区、地形或目标变化时重新规划。短期内没有变化时复用无解结果。
#[derive(Debug, Clone, PartialEq)]
pub(super) struct NoAccess {
    tick: u64,
    revision: u64,
    region: u32,
    kind: Target,
    targets: Vec<usize>,
}

//只预约从已有支点往上的下一节，工人实际到达后才把通道写入寻路网格。
#[derive(Clone, Copy)]
struct Column {
    next: IVec3,
    normal: IVec3,
    height: i32,
    ladder: bool,
    landing: Option<IVec3>,
}

//一次派工共享各工地和手动木梯的占地记录。
struct Access<'a> {
    world: &'a GameWorld,
    site: &'a ConstructionSite,
    feet: IVec3,
    unavailable: FastSet<IVec3>,
    neighbors: Vec<&'a super::plan::Plan>,
}

impl ConstructionSite {
    //砌筑站位最远在墙外三格，搭架还需保留一格接入位置。已有梯架也计入工区。
    fn access_area(&self) -> (IVec3, IVec3) {
        let mut lo = self.origin;
        let mut hi = self.origin + self.size - IVec3::ONE;
        if self.plan.has_footprint() {
            lo = lo.min(self.plan.footprint.0);
            hi = hi.max(self.plan.footprint.1);
        } else {
            for v in &self.voxels { lo = lo.min(v.world_cell); hi = hi.max(v.world_cell); }
        }
        for p in self.scaffolds.iter().filter(|s| !s.removed).map(|s| s.cell)
            .chain(self.ladders.iter().filter(|l| !l.removed).map(|l| l.cell)) {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        (IVec3::new(lo.x - 4, 0, lo.z - 4), IVec3::new(hi.x + 4, hi.y + 4, hi.z + 4))
    }

    //与工区没有任何相交站位的工人不必逐项检查材料、锤路和梯脚。
    pub(super) fn has_access_region(&self, world: &GameWorld, region: u32) -> bool {
        let (lo, hi) = self.access_area();
        world.topology.touches_box(region, lo, hi)
    }
}

impl<'a> Access<'a> {
    //其他工地、正在搭设的通道和玩家手动摆放的木梯不能重复占位。
    fn new(world: &'a GameWorld, site: &'a ConstructionSite, feet: IVec3) -> Self {
        let (lo, hi) = site.access_area();
        let inside = |p: IVec3| p.cmpge(lo).all() && p.cmple(hi).all();
        let mut unavailable = FastSet::default();
        let mut neighbors = Vec::new();
        for s in world.unfinished_buildings() {
            if s.id != site.id && s.phase != crate::ConstructionPhase::Demolishing {
                //施工中的邻楼已有按格索引。设计中和刚读档的工地才需逐格登记。
                if s.plan.has_footprint() {
                    let (min, max) = s.plan.footprint;
                    if min.cmple(hi).all() && max.cmpge(lo).all() { neighbors.push(&s.plan); }
                } else {
                    unavailable.extend(s.voxels.iter().filter(|v| !v.placed).map(|v| v.world_cell));
                }
                for f in s.fixtures.iter().filter(|f| !f.placed && s.plan.fixture_edges.is_empty()) {
                    let angle = (f.yaw.to_degrees() / 90.0).round() as i32 * 90;
                    if let Some(spec) = world.resources.find(&f.uri).and_then(|id| world.resources.get(id).meta.furniture.as_ref()) {
                        let normal = sh_assets::vanilla::fixtures::wall_normal(angle);
                        for d in spec.fixture_cells(angle) {
                            let p = d + f.cell;
                            unavailable.insert(p);
                            if spec.door.is_some() {
                                unavailable.insert(p + normal);
                                unavailable.insert(p - normal);
                            }
                        }
                    } else { unavailable.insert(f.cell); }
                }
            }
            unavailable.extend(s.scaffolds.iter().filter(|v| !v.removed && inside(v.cell) && (v.reserved_by.is_some()
                || (!v.built && v.skip_until > world.sim_time) || (s.id != site.id && v.built))).map(|v| v.cell));
            for l in s.ladders.iter().filter(|l| !l.removed && inside(l.cell)) {
                if !l.built && l.reserved_by.is_some() {
                    //横向铺板时给正在续接的梯段留出通道。
                    unavailable.extend((l.cell.y.min(l.target_y)..=l.target_y.max(l.cell.y)).map(|y| l.cell.with_y(y)));
                } else if l.reserved_by.is_some() || !l.built && l.skip_until > world.sim_time || s.id != site.id && l.built {
                    unavailable.insert(l.cell);
                }
            }
        }
        for l in world.standalone_ladders.iter().filter(|l| inside(l.base)) {
            unavailable.extend((0..l.height).map(|y| l.base + IVec3::Y * y));
        }
        Self { world, site, feet, unavailable, neighbors }
    }

    //临时通道不能占用待砌结构、门洞、家具或其他工地预留的空间。
    fn open(&self, p: IVec3) -> bool {
        const OCCUPIED: u8 = NAV_TERRAIN_SOLID | NAV_BUILT_SOLID | NAV_ENTITY_BLOCKED | NAV_SCAFFOLD | NAV_LADDER | NAV_PORTAL;
        self.world.terrain.nav_flags(p.x, p.y, p.z) & OCCUPIED == 0
            && !self.unavailable.contains(&p) && !self.site.plan.protected(p)
            && !self.neighbors.iter().any(|s| s.protected(p))
    }

    //从工作面向下投影，遇到真实楼板、地面或本站已有支架就停止。梯子能接续已搭好的梯段。
    fn project(&self, top: IVec3, normal: IVec3, ladder: bool) -> Option<Column> {
        self.project_to(top, normal, ladder, |foot| self.world.topology.are_connected(self.feet, foot))
    }

    //从上沿反查梯脚，普通施工从工人所在区域起步，自救时则需要接回室外。
    fn project_to(&self, top: IVec3, normal: IVec3, ladder: bool, accepts: impl Fn(IVec3) -> bool) -> Option<Column> {
        let terrain = &self.world.terrain;
        //木梯的顶格就是脚下位置，站板则需要在顶格上方再留出脚和头两格。
        if !terrain.in_bounds(top.x, top.y + if ladder { 2 } else { 3 }, top.z)
            || terrain.is_blocked(top.x, top.y + 1, top.z)
            || !ladder && terrain.is_blocked(top.x, top.y + 2, top.z) { return None; }
        for y in (1..=top.y).rev() {
            let p = top.with_y(y);
            if !self.open(p) { return None; }
            let below = p - IVec3::Y;
            let on_ladder = terrain.is_ladder(p.x, below.y, p.z);
            if !on_ladder && !terrain.is_solid_support(p.x, below.y, p.z) { continue; }
            if on_ladder && !ladder || self.unavailable.contains(&below) { return None; }
            let foot = if on_ladder { below } else { p };
            if ladder && !accepts(foot) { return None; }
            let normal = if on_ladder {
                let base = self.site.ladders.iter().find(|l| l.cell == below && l.built && !l.removed)?;
                IVec3::new(base.normal_xz.x, 0, base.normal_xz.y)
            } else { normal };
            return Some(Column { next: p, normal, height: top.y - y + 1, ladder, landing: None });
        }
        None
    }

    //门洞或本工地预留格不能放梯，允许从低一格的梯顶迈上相邻楼面。
    fn ladder_to(&self, top: IVec3, normal: IVec3) -> Option<Column> {
        let terrain = &self.world.terrain;
        if self.unavailable.contains(&top) { return None; }
        let step = top - IVec3::Y;
        if crate::nav::topology::can_step_between(terrain, step, top - normal)
            && let Some(col) = self.project(step, normal, true) { return Some(col); }
        self.project(top, normal, true)
    }

    //施工梯既能依托已完成的楼面和平台，也能接续中途停工的梯段。
    fn landings(&self) -> impl Iterator<Item = (IVec3, Option<IVec2>)> + '_ {
        self.site.voxels.iter().filter(|v| v.placed).map(|v| (v.world_cell + IVec3::Y, None))
            .chain(self.site.scaffolds.iter().filter(|s| s.built && !s.removed).map(|s| (s.cell + IVec3::Y, None)))
            .chain(self.site.ladders.iter().filter(|l| l.built && !l.removed).map(|l| (l.cell, Some(l.normal_xz))))
    }

    //从楼层、屋面和站板的外沿取梯顶，梯脚必须能接回工人当前所在的区域。
    fn connect(&self, regions: &FastMap<u32, usize>) -> Vec<(Column, usize)> {
        if regions.is_empty() { return Vec::new(); }
        let mut columns = Vec::new();
        for (p, ladder) in self.landings() {
            let region = self.world.topology.region_of(p);
            if region == 0 { continue; }
            let Some(&count) = regions.get(&region) else { continue; };
            //梯脚失去支撑时，可以自下而上补齐缺段，不要求梯顶旁边已有楼板。
            if let Some(n) = ladder
                && let Some(col) = self.project(p - IVec3::Y, IVec3::new(n.x, 0, n.y), true) {
                columns.push((Column { landing: Some(p), ..col }, count));
            }
            for n in SIDES {
                let top = p + n;
                if self.world.topology.region_of(top) == region { continue; }
                if let Some(col) = self.ladder_to(top, n) {
                    columns.push((Column { landing: Some(p), ..col }, count));
                }
            }
        }
        columns
    }

    //只在存在能从本工人位置到达的作业点时派工。
    fn job(&self, columns: impl IntoIterator<Item = Column>) -> Option<(Column, Vec<IVec3>)> {
        let mut seen = FastSet::default();
        for col in columns {
            if !seen.insert((col.next, col.ladder)) { continue; }
            //长梯从梯脚开工，之后沿已搭好的梯段向上续接。
            if col.ladder && col.height > 1 {
                let p = col.next;
                let t = &self.world.terrain;
                let foot = if t.is_ladder(p.x, p.y - 1, p.z) { p - IVec3::Y } else { p };
                if t.is_walkable(foot.x, foot.y, foot.z) && hammer_path(t, foot, p) {
                    return Some((col, vec![foot]));
                }
                continue;
            }
            let goals = site_reach_cells(self.world, self.feet, col.next);
            if !goals.is_empty() { return Some((col, goals)); }
        }
        None
    }
}

//一个局部受阻不会挡住其他施工块或家具，按可执行顺序安排第一项临时通道。
pub(super) fn pick(world: &mut GameWorld, index: usize, who: u32, feet: IVec3,
                   targets: &mut [usize], kind: Target) -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::pick"));
    if targets.is_empty() { return None; }
    //工人按各自距离检查工位，合并工作面时恢复蓝图顺序。
    targets.sort_unstable();
    let site = &world.buildings[index];
    let region = world.topology.region_of(feet);
    let revision = world.terrain.nav_revision;
    if region == 0 { return None; }
    //纯预约变化不会更新地形版本，最多等到下次半秒撤离检查就重新尝试。
    if site.plan.no_access.as_ref().is_some_and(|prev|
        world.tick_count.saturating_sub(prev.tick) < 10 && prev.revision == revision && prev.region == region
            && prev.kind == kind && prev.targets == targets) {
        sh_assets::profile::count("sim.build_scheduler.reuse_channel_unsolved", 1);
        return None;
    }
    let access = Access::new(world, site, feet);
    sh_assets::profile::count("sim.build_scheduler.construction_corridor_planning", 1);
    let Some((col, goals)) = access.approach(targets, kind) else {
        sh_assets::profile::count("sim.build_scheduler.s_way_out", 1);
        sh_assets::profile::count(match kind {
            Target::Foundation => "sim.build_scheduler.ground_based_tunnel_unsolved",
            Target::Voxel => "sim.build_scheduler.s_impossible_build_tunnel",
            Target::Fixture => "sim.build_scheduler.s_nothing_left_do_fittings",
        }, 1);
        world.buildings[index].plan.no_access = Some(NoAccess {
            tick: world.tick_count, revision, region, kind, targets: targets.to_vec(),
        });
        return None;
    };
    super::monitor::set_issue(world, index, Vec::new(), None);
    Some((reserve(&mut world.buildings[index], who, col), col.next.as_vec3() + Vec3::splat(0.5), goals))
}

//安装工报告工作面不可达后，建造工可接手铺设通道，配件仍留给安装组领取。
pub(super) fn for_installers(world: &mut GameWorld, index: usize, who: u32, feet: IVec3)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::for_installers"));
    let site = &world.buildings[index];
    if site.unreachable_cells.is_empty() { return None; }
    let installers: Vec<_> = world.site_worker_starts(site.owner, true).collect();
    if installers.is_empty() { return None; }
    world.buildings[index].prepare_plan(&world.terrain, &world.resources);
    let site = &world.buildings[index];
    let mut targets = Vec::new();
    for (idx, f) in site.fixtures.iter().enumerate() {
        if f.placed || f.reserved_by.is_some() || f.skip_until > world.sim_time
            || !site.unreachable_cells.contains(&f.cell) || !world.fixture_supported(f) { continue; }
        //工地标记可能来自上一次派工。道路已恢复或其他安装工可达时不再搭梯。
        let stands = super::stations::fixture_stands(world, site, idx, installers[0]);
        if !installers.iter().any(|&start| world.topology.any_connected(start, &stands)) {
            targets.push(idx);
        }
    }
    pick(world, index, who, feet, &mut targets, Target::Fixture)
}

//最后一排墙合拢后，原来的来路可能已经断开。由地面工人接梯，先撤人再收架。
pub(super) fn egress(world: &mut GameWorld, index: usize, who: u32, feet: IVec3)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let site = &world.buildings[index];
    let exits = super::exterior_ground(&world.terrain, site);
    let outside: FastSet<_> = exits.iter().map(|&p| world.topology.region_of(p)).filter(|&r| r != 0).collect();
    let home = world.topology.region_of(feet);
    if outside.is_empty() { return None; }
    let mut regions = FastMap::default();
    let mut first = None;
    for (i, c) in world.citizens.iter().enumerate() {
        let p = world.departure_cell(i).unwrap_or_else(|| c.cell_pos());
        let region = world.topology.region_of(p);
        if region == 0 || outside.contains(&region) { continue; }
        if !site.leaving_site(&world.terrain, c) && !super::needs_exit(&world.terrain, site, p) { continue; }
        first.get_or_insert(p);
        *regions.entry(region).or_default() += 1;
    }
    let first = first?;
    //不同断层可以同时接人，已在接通的楼面无需再派一人。
    for l in site.ladders.iter().filter(|l| !l.built && l.reserved_by.is_some()) {
        let Some(p) = l.landing else { continue; };
        regions.remove(&world.topology.region_of(p));
        if outside.contains(&world.topology.region_of(p)) {
            let below = l.cell - IVec3::Y;
            let foot = if world.terrain.is_ladder(below.x, below.y, below.z) { below } else { l.cell };
            regions.remove(&world.topology.region_of(foot));
        }
    }
    if regions.is_empty() { return None; }
    if !outside.contains(&home) {
        if !regions.contains_key(&home) { return None; }
        let access = Access::new(world, site, feet);
        let Some((col, start)) = access.escape(home, &outside, &exits) else {
            let (board, goals) = access.escape_board(home, &outside)?;
            let kind = reserve(&mut world.buildings[index], who, board);
            return Some((kind, board.next.as_vec3() + Vec3::splat(0.5), goals));
        };
        let target_y = if col.landing == Some(start) { col.next.y - col.height + 1 } else { col.next.y + col.height - 1 };
        let normal = IVec2::new(col.normal.x, col.normal.z);
        let kind = reserve_ladder(&mut world.buildings[index], who, col.next, normal, col.landing, target_y);
        return Some((kind, col.next.as_vec3() + Vec3::splat(0.5), vec![start]));
    }
    let access = Access::new(world, site, feet);
    let mut columns = access.connect(&regions);
    columns.sort_unstable_by_key(|(c, _)| (c.height, (c.next - first).length_squared(), c.next.z, c.next.x, c.next.y));
    let (col, goals) = access.job(columns.into_iter().map(|(c, _)| c))?;
    Some((reserve(&mut world.buildings[index], who, col), col.next.as_vec3() + Vec3::splat(0.5), goals))
}

//同一次挥锤只查一次通道，按连续净空搭完本轮梯段，工人沿实梯爬到下一处工位。
pub(super) fn extend_ladder(world: &mut GameWorld, index: usize, idx: usize, worker: usize) -> bool {
    let site = &world.buildings[index];
    let ladder = &site.ladders[idx];
    let stand = ladder.cell;
    let target_y = ladder.target_y;
    let height = (target_y - stand.y).abs();
    if height == 0 { return false; }
    let step = IVec3::Y * (target_y - stand.y).signum();
    let who = world.citizens[worker].id;
    let feet = world.citizens[worker].cell_pos();
    if feet != stand && feet + step != stand && !(step.y < 0 && ladder.landing == Some(feet)) { return false; }
    if step.y > 0 && ladder.landing.is_some_and(|p| world.topology.are_connected(feet, p)) { return false; }
    let t = &world.terrain;
    if !t.is_walkable(stand.x, stand.y, stand.z) { return false; }
    //第一节已经落成，多看一格用于预约下一轮，不能越过封顶、门洞或另一处工地。
    let batch = world.ladder_batch(worker, height as usize + 1) as i32;
    let access = Access::new(world, site, stand);
    let clear = (1..=height.min(batch)).take_while(|&dy| {
        let p = stand + step * dy;
        t.in_bounds(p.x, p.y + 2, p.z) && !t.is_blocked(p.x, p.y + 1, p.z) && access.open(p)
    }).count() as i32;
    let normal = ladder.normal_xz;
    let landing = ladder.landing;
    for dy in 1..=clear {
        let next = stand + step * dy;
        let kind = reserve_ladder(&mut world.buildings[index], who, next, normal, landing, target_y);
        if dy == batch {
            let c = &mut world.citizens[worker];
            if feet != stand { c.path.push_back(stand); }
            c.path.extend((1..dy).map(|distance| stand + step * distance));
            c.task = crate::CitizenTask::BuildWork {
                stand: next - step, kind, target_pos: next.as_vec3() + Vec3::splat(0.5),
                remaining: world.resources.construction_rules().duration, swing_timer: 0.0,
            };
            return true;
        }
        let BuildWorkKind::BuildLadder { idx, .. } = kind else { unreachable!() };
        let rung = &mut world.buildings[index].ladders[idx];
        rung.reserved_by = None;
        rung.built = true;
        super::support_work::commit(world, index, next, true);
    }
    false
}

//两端施工共用同一份梯段预约，中断后沿用原工单下标。
fn reserve_ladder(site: &mut ConstructionSite, who: u32, cell: IVec3, normal_xz: IVec2,
    landing: Option<IVec3>, target_y: i32) -> BuildWorkKind {
    let entry = LadderCell { cell, normal_xz, landing, target_y,
        built: false, removed: false, reserved_by: Some(who), skip_until: 0.0 };
    let idx = site.ladders.iter().position(|l| l.cell == cell && !l.built && !l.removed && l.reserved_by.is_none())
        .unwrap_or(site.ladders.len());
    if idx == site.ladders.len() { site.ladders.push(entry); } else { site.ladders[idx] = entry; }
    BuildWorkKind::BuildLadder { site_id: site.id, idx }
}

//通常从梯脚向上搭设，脚手架按独立的支撑格预约。
fn reserve(site: &mut ConstructionSite, who: u32, col: Column) -> BuildWorkKind {
    let cell = col.next;
    let normal_xz = IVec2::new(col.normal.x, col.normal.z);
    let site_id = site.id;
    if col.ladder {
        reserve_ladder(site, who, cell, normal_xz, col.landing, cell.y + col.height - 1)
    } else {
        let entry = ScaffoldCell { cell, normal_xz, is_top_of_col: true, built: false, removed: false, reserved_by: Some(who), skip_until: 0.0 };
        let idx = site.scaffolds.iter().position(|s| s.cell == cell && !s.built && !s.removed && s.reserved_by.is_none())
            .unwrap_or(site.scaffolds.len());
        if idx == site.scaffolds.len() { site.scaffolds.push(entry); } else { site.scaffolds[idx] = entry; }
        BuildWorkKind::BuildScaffold { site_id, idx }
    }
}
