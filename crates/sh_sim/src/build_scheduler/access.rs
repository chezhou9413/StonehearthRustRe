use std::collections::HashSet;

use glam::{IVec2, IVec3, Vec3};
use crate::{BuildWorkKind, ConstructionSite, GameWorld, LadderCell, ScaffoldCell};
use crate::voxel_world::{NAV_LADDER, NAV_PORTAL, NAV_SCAFFOLD};
use super::{hammer_path, site_reach_cells};

const SIDES: [IVec3; 4] = [IVec3::Z, IVec3::NEG_Z, IVec3::X, IVec3::NEG_X];

//只预约从已有支点往上的下一节，工人实际到达后才把通道写入寻路网格。
#[derive(Clone, Copy)]
struct Column {
    next: IVec3,
    normal: IVec3,
    height: i32,
    ladder: bool,
}

//一次派工共享各工地和手动木梯的占地记录。
struct Access<'a> {
    world: &'a GameWorld,
    site: &'a ConstructionSite,
    feet: IVec3,
    unavailable: HashSet<IVec3>,
}

impl<'a> Access<'a> {
    //其他工地、正在搭设的通道和玩家手动摆放的木梯不能重复占位。
    fn new(world: &'a GameWorld, site: &'a ConstructionSite, feet: IVec3) -> Self {
        let mut unavailable = HashSet::new();
        for s in &world.buildings {
            if s.id != site.id && !matches!(s.phase, crate::ConstructionPhase::Completed | crate::ConstructionPhase::Demolishing) {
                unavailable.extend(s.voxels.iter().filter(|v| !v.placed).map(|v| v.world_cell));
                for f in s.fixtures.iter().filter(|f| !f.placed) {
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
            unavailable.extend(s.scaffolds.iter().filter(|v| !v.removed && (v.reserved_by.is_some()
                || (!v.built && v.skip_until > world.sim_time) || (s.id != site.id && v.built))).map(|v| v.cell));
            unavailable.extend(s.ladders.iter().filter(|v| !v.removed && (v.reserved_by.is_some()
                || (!v.built && v.skip_until > world.sim_time) || (s.id != site.id && v.built))).map(|v| v.cell));
        }
        for l in &world.standalone_ladders {
            unavailable.extend((0..l.height).map(|y| l.base + IVec3::Y * y));
        }
        Self { world, site, feet, unavailable }
    }

    //从工作面向下投影，遇到真实楼板、地面或本站已有支架就停止。梯子能接续已搭好的梯段。
    fn project(&self, top: IVec3, normal: IVec3, ladder: bool) -> Option<Column> {
        let terrain = &self.world.terrain;
        //木梯的顶格就是脚下位置，站板则需要在顶格上方再留出脚和头两格。
        if !terrain.in_bounds(top.x, top.y + if ladder { 2 } else { 3 }, top.z)
            || terrain.is_blocked(top.x, top.y + 1, top.z)
            || !ladder && terrain.is_blocked(top.x, top.y + 2, top.z) { return None; }
        for y in (1..=top.y).rev() {
            let p = top.with_y(y);
            if self.unavailable.contains(&p) || self.site.plan.protected(p)
                || terrain.is_blocked(p.x, y, p.z)
                || terrain.nav_flags(p.x, y, p.z) & (NAV_SCAFFOLD | NAV_LADDER | NAV_PORTAL) != 0 { return None; }
            let below = p - IVec3::Y;
            let on_ladder = terrain.is_ladder(p.x, below.y, p.z);
            if !on_ladder && !terrain.is_solid_support(p.x, below.y, p.z) { continue; }
            if on_ladder && !ladder || self.unavailable.contains(&below) { return None; }
            let foot = if on_ladder { below } else { p };
            if ladder && !self.world.topology.are_connected(self.feet, foot) { return None; }
            return Some(Column { next: p, normal, height: top.y - y + 1, ladder });
        }
        None
    }

    //门洞或本工地预留格不能放梯，允许从低一格的梯顶迈上相邻楼面。
    fn ladder_to(&self, top: IVec3, normal: IVec3) -> Option<Column> {
        let terrain = &self.world.terrain;
        if self.unavailable.contains(&top) { return None; }
        let end = if self.site.plan.protected(top) || terrain.is_portal(top.x, top.y, top.z) {
            let step = top - IVec3::Y;
            if !crate::nav::topology::can_step_between(terrain, step, top - normal) { return None; }
            step
        } else {
            top
        };
        self.project(end, normal, true)
    }

    //成片的墙沿长边搭设，给墙顶留出两格挥锤空间。比较两侧需要搭建的实际格数。
    fn platforms(&self, target: IVec3, lo: IVec3, hi: IVec3) -> Vec<Column> {
        if hi.y == lo.y { return Vec::new(); }
        let span = hi - lo;
        let wall = (span.x == 0) != (span.z == 0);
        let y = if wall { (hi.y - 2).max(lo.y) } else { hi.y };
        let mut sides = Vec::new();
        for n in SIDES {
            if wall && span.dot(n) != 0 { continue; }
            let along = IVec3::new(n.z.abs(), 0, n.x.abs());
            let front = if n.element_sum() > 0 { hi } else { lo };
            if (front - target).dot(n) != 0 { continue; }
            let edge = target.with_y(y) + n;
            let Some(center) = self.project(edge, n, false) else { continue; };
            let mut row = vec![center];
            for d in [along, -along] {
                let end = (hi - target).dot(d).max((lo - target).dot(d));
                for i in 1..=end {
                    let Some(col) = self.project(edge + d * i, n, false) else { break; };
                    row.push(col);
                }
            }
            let area: i32 = row.iter().map(|c| c.height).sum();
            let mut ladders: Vec<_> = row.iter().filter_map(|col| {
                self.ladder_to(col.next.with_y(y + 1) + n, n)
            }).collect();
            ladders.sort_by_key(|c| (c.height, (c.next - self.feet).length_squared()));
            if let Some(ladder) = ladders.into_iter().find(|c| super::work_stations(&self.world.terrain, c.next)
                .any(|p| self.world.topology.are_connected(self.feet, p))) {
                row.push(ladder);
            }
            row.sort_by_key(|c| (c.next.y, !c.ladder, (c.next - target).length_squared()));
            sides.push((area, row));
        }
        sides.sort_by_key(|(area, _)| *area);
        sides.into_iter().flat_map(|(_, row)| row).collect()
    }

    //配件从四个侧面找最短的梯子。狭窄处降低梯顶，仍要够得着目标且锤路畅通。
    fn ladders(&self, target: IVec3) -> Vec<Column> {
        let mut candidates = Vec::new();
        for radius in [1, 2] {
            let start = candidates.len();
            for n in SIDES {
                for down in 0..=3 {
                    let stand = target + n * radius - IVec3::Y * down;
                    if !hammer_path(&self.world.terrain, stand, target) { continue; }
                    if let Some(col) = self.project(stand, n, true) {
                        candidates.push(col);
                        break;
                    }
                }
            }
            candidates[start..].sort_by_key(|c| (c.height, (c.next - self.feet).length_squared()));
        }
        candidates
    }

    //站得住但与城镇断开的楼面，沿同一连通区的边缘向下找梯脚。
    fn bridge(&self, target: IVec3, checked: &mut HashSet<u32>) -> Vec<Column> {
        let t = &self.world.terrain;
        let home = self.world.topology.region_of(self.feet);
        let regions: HashSet<_> = super::work_stations(t, target)
            .map(|p| self.world.topology.region_of(p)).filter(|&r| r != 0 && r != home && checked.insert(r)).collect();
        self.connect(target, &regions)
    }

    //从楼层、屋面和站板的外沿取梯顶，梯脚必须能接回工人当前所在的区域。
    fn connect(&self, target: IVec3, regions: &HashSet<u32>) -> Vec<Column> {
        if regions.is_empty() { return Vec::new(); }
        let tops = self.site.voxels.iter().filter(|v| v.placed).map(|v| v.world_cell)
            .chain(self.site.scaffolds.iter().filter(|s| s.built && !s.removed).map(|s| s.cell));
        let mut columns: Vec<_> = tops.filter(|&p| regions.contains(&self.world.topology.region_of(p + IVec3::Y)))
            .flat_map(|p| SIDES.into_iter().filter_map(move |n| self.ladder_to(p + n + IVec3::Y, n)))
            .collect();
        columns.sort_by_key(|c| (c.height, (c.next - target).length_squared()));
        columns
    }

    //只在存在能从本工人位置到达的作业点时派工。
    fn job(&self, columns: Vec<Column>) -> Option<(Column, Vec<IVec3>)> {
        let mut seen = HashSet::new();
        for col in columns {
            if !seen.insert((col.next, col.ladder)) { continue; }
            let goals = site_reach_cells(self.world, self.feet, col.next);
            if !goals.is_empty() { return Some((col, goals)); }
        }
        None
    }
}

//一个局部受阻不会挡住其他施工块或家具，按可执行顺序安排第一项临时通道。
pub(super) fn pick(world: &mut GameWorld, index: usize, who: u32, feet: IVec3,
                   targets: &[usize], fixtures: bool) -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    if targets.is_empty() { return None; }
    let site = &world.buildings[index];
    let access = Access::new(world, site, feet);
    let mut bridges = Vec::new();
    let mut job = None;
    for &idx in targets {
        if fixtures {
            let edges = &site.plan.fixture_edges[idx];
            let mut columns: Vec<_> = edges.iter().flat_map(|&cell| access.ladders(cell)).collect();
            columns.sort_by_key(|c| (c.height, (c.next - feet).length_squared()));
            job = access.job(columns);
            if job.is_some() { break; }
            bridges.extend(edges.iter().copied());
        } else {
            let cell = site.voxels[idx].world_cell;
            let (lo, hi) = site.plan.bounds(idx);
            //只为本轮可砌的高度搭台，避免越过当前工位直接搭到屋顶。
            let tier = world.city_tier(site.owner).clamp(1, 3) as usize - 1;
            let height = world.resources.construction_rules().height[tier];
            let (top, _) = site.plan.work_band(idx, height);
            job = access.job(access.platforms(cell, lo, hi.with_y(top.max(cell.y))));
            if job.is_some() { break; }
            job = access.job(access.ladders(cell));
            if job.is_some() { break; }
            bridges.push(cell);
        }
    }
    if job.is_none() {
        let mut checked = HashSet::new();
        for cell in bridges {
            job = access.job(access.bridge(cell, &mut checked));
            if job.is_some() { break; }
        }
    }
    let (col, goals) = job?;
    super::monitor::set_issue(world, index, Vec::new(), None);
    Some(reserve(&mut world.buildings[index], who, col, goals))
}

//安装工报告工作面不可达后，建造工可接手铺设通道，配件仍留给安装组领取。
pub(super) fn for_installers(world: &mut GameWorld, index: usize, who: u32, feet: IVec3)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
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
    pick(world, index, who, feet, &targets, true)
}

//最后一排墙合拢后，原来的来路可能已经断开。由地面工人接梯，先撤人再收架。
pub(super) fn egress(world: &mut GameWorld, index: usize, who: u32, feet: IVec3)
    -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
    let site = &world.buildings[index];
    if site.ladders.iter().any(|l| l.reserved_by.is_some()) { return None; }
    let outside: HashSet<_> = super::collect_exterior_ground_cells(&world.terrain, site, feet).into_iter()
        .map(|p| world.topology.region_of(p)).filter(|&r| r != 0).collect();
    if !outside.contains(&world.topology.region_of(feet)) { return None; }
    let mut regions = HashSet::new();
    let mut first = None;
    for p in world.citizens.iter().map(|c| c.cell_pos()).filter(|&p| super::needs_exit(&world.terrain, site, p)) {
        let region = world.topology.region_of(p);
        if region != 0 && !outside.contains(&region) {
            first.get_or_insert(p);
            regions.insert(region);
        }
    }
    let first = first?;
    let access = Access::new(world, site, feet);
    let (col, goals) = access.job(access.connect(first, &regions))?;
    Some(reserve(&mut world.buildings[index], who, col, goals))
}

//中断后沿用原来的工单下标，其他工人的任务索引不随搭架进度改变。
fn reserve(site: &mut ConstructionSite, who: u32, col: Column, goals: Vec<IVec3>) -> (BuildWorkKind, Vec3, Vec<IVec3>) {
    let cell = col.next;
    let normal_xz = IVec2::new(col.normal.x, col.normal.z);
    let site_id = site.id;
    let kind = if col.ladder {
        let entry = LadderCell { cell, normal_xz, built: false, removed: false, reserved_by: Some(who), skip_until: 0.0 };
        let idx = site.ladders.iter().position(|l| l.cell == cell && !l.built && !l.removed && l.reserved_by.is_none())
            .unwrap_or(site.ladders.len());
        if idx == site.ladders.len() { site.ladders.push(entry); } else { site.ladders[idx] = entry; }
        BuildWorkKind::BuildLadder { site_id, idx }
    } else {
        let entry = ScaffoldCell { cell, normal_xz, is_top_of_col: true, built: false, removed: false, reserved_by: Some(who), skip_until: 0.0 };
        let idx = site.scaffolds.iter().position(|s| s.cell == cell && !s.built && !s.removed && s.reserved_by.is_none())
            .unwrap_or(site.scaffolds.len());
        if idx == site.scaffolds.len() { site.scaffolds.push(entry); } else { site.scaffolds[idx] = entry; }
        BuildWorkKind::BuildScaffold { site_id, idx }
    };
    (kind, cell.as_vec3() + Vec3::splat(0.5), goals)
}
