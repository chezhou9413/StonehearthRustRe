use std::collections::{BTreeMap, HashSet};
use glam::{IVec2, IVec3, Vec3};
use crate::{ConstructionSite, SimEvent, VoxelWorld, entity::Citizen};
use crate::pathfinder::FastSet;
use crate::voxel_world::NAV_SCAFFOLD;
use super::retreat::{Change, ExitRoutes};

//同一工地的永久出口在本楼附近的通行条件改变后才失效。
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct Exits {
    revision: Option<u64>,
    routes: ExitRoutes,
}

impl ConstructionSite {
    //出口检索和回程扩展都包含墙外三格。
    fn exit_revision(&self, terrain: &VoxelWorld) -> u64 {
        let (lo, hi) = self.bounds_xz();
        terrain.nav_area_revision(lo - IVec2::splat(3), hi + IVec2::splat(3))
    }

    //验收范围包括下沉地板、地面房间、楼层和屋顶。
    pub(super) fn inside_structure(&self, p: IVec3) -> bool {
        let (lo, hi) = self.bounds_xz();
        p.y >= self.origin.y - i32::from(self.sunk_floor) && p.y <= self.origin.y + self.size.y
            && p.x >= lo.x && p.x <= hi.x && p.z >= lo.y && p.z <= hi.y
    }

    //撤架后仍能沿永久通道离开的居民无需参加撤离。
    pub(super) fn permanent_exit(&self, terrain: &VoxelWorld, cell: IVec3) -> bool {
        let exits = &self.plan.exits;
        exits.routes.contains(cell) && exits.revision == Some(self.exit_revision(terrain))
    }
    //已铺的临时梯段和脚手架顶面都可能在下一批撤掉。
    pub(super) fn temporary_stands(&self) -> HashSet<IVec3> {
        self.ladders.iter().filter(|l| l.built && !l.removed).map(|l| l.cell)
            .chain(self.scaffolds.iter().filter(|s| s.built && !s.removed).map(|s| s.cell + IVec3::Y)).collect()
    }

    //竣工和封墙共用回程算法，验收时排除临时梯架，只登记本楼附近的手动木梯。
    pub(super) fn check_exits(&mut self, terrain: &VoxelWorld, citizens: &[Citizen], ladders: &[crate::StandaloneLadder]) {
        let revision = self.exit_revision(terrain);
        if self.plan.exits.revision == Some(revision)
            || !citizens.iter().any(|c| self.inside_structure(c.cell_pos())) { return; }
        let (lo, hi) = self.bounds_xz();
        let mut fixed = FastSet::default();
        for ladder in ladders {
            let p = ladder.base;
            if p.x < lo.x - 3 || p.x > hi.x + 3 || p.z < lo.y - 3 || p.z > hi.y + 3 { continue; }
            for (dy, &built) in ladder.built.iter().enumerate() {
                let cell = p + IVec3::Y * dy as i32;
                if built && terrain.is_ladder(cell.x, cell.y, cell.z) { fixed.insert(cell); }
            }
        }
        let outside = super::exterior_ground(terrain, self);
        let routes = ExitRoutes::build(terrain, (lo, hi), &outside, Change::Permanent(&fixed));
        self.plan.exits = Exits { revision: Some(revision), routes };
    }
}

//拆走本工地支架后，补回仍被手动木梯或其他工地占用的导航标记。
fn restore_shared_supports(world: &mut super::GameWorld, stands: &HashSet<IVec3>) {
    if stands.is_empty() { return; }
    for ladder in &world.standalone_ladders {
        for (dy, &built) in ladder.built.iter().enumerate() {
            if !built { continue; }
            let cell = ladder.base + IVec3::Y * dy as i32;
            if stands.contains(&cell) && !world.terrain.is_ladder(cell.x, cell.y, cell.z) {
                world.terrain.add_built_ladder(cell);
            }
        }
    }
    for &index in &world.spatial.buildings.open {
        let site = &world.buildings[index];
        for l in &site.ladders {
            if l.built && !l.removed && stands.contains(&l.cell)
                && !world.terrain.is_ladder(l.cell.x, l.cell.y, l.cell.z)
            {
                world.terrain.add_built_ladder(l.cell);
            }
        }
        for s in &site.scaffolds {
            if s.built && !s.removed && stands.contains(&(s.cell + IVec3::Y))
                && (world.terrain.nav_flags(s.cell.x, s.cell.y, s.cell.z) & NAV_SCAFFOLD) == 0
            {
                world.terrain.add_built_scaffold(s.cell);
            }
        }
    }
}

//楼板、梯架拆掉后，散货沿原列落到下一层承重面。保留实物编号、品质、预约和城镇归属。
pub(super) fn settle_drops(world: &mut super::GameWorld, stands: &HashSet<IVec3>, first_new: u32) {
    restore_shared_supports(world, stands);
    world.settle_opened_floors(stands, first_new);
}

//一个支架实体占多格。材质消散和声音只在实体撤走时触发一次。
struct Support {
    min: IVec3,
    max: IVec3,
    cells: Vec<usize>,
}

//把连续梯段并成整架。同向、同面且底部标高一致的脚手架共用同一个实体。
fn supports(cells: impl Iterator<Item = (usize, IVec3, IVec2)>) -> Vec<Support> {
    let mut entries: Vec<_> = cells.collect();
    entries.sort_unstable_by_key(|&(_, p, n)| (p.x, p.z, n.x, n.y, p.y));
    let mut groups = BTreeMap::new();
    let mut previous = None;
    let mut base = 0;
    for (index, p, normal) in entries {
        if previous != Some((p - IVec3::Y, normal)) { base = p.y; }
        previous = Some((p, normal));
        let plane = if normal == IVec2::ZERO { (p.x, p.z) }
            else if normal.x != 0 { (p.x, 0) } else { (0, p.z) };
        let group = groups.entry((normal.x, normal.y, plane, base))
            .or_insert_with(|| Support { min: p, max: p, cells: Vec::new() });
        group.min = group.min.min(p);
        group.max = group.max.max(p);
        group.cells.push(index);
    }
    let mut result: Vec<_> = groups.into_values().collect();
    result.sort_by_key(|g| std::cmp::Reverse(g.max.y));
    result
}

//竣工和拆房分别按梯架、脚手架限量撤场，只有本工地实际搭好的格子会释放通行标记。
pub(super) fn remove(terrain: &mut VoxelWorld, events: &mut Vec<SimEvent>, site: &mut ConstructionSite, limit: usize) {
    let ladders = supports(site.ladders.iter().enumerate().filter(|(_, l)| l.built && !l.removed)
        .map(|(i, l)| (i, l.cell, IVec2::ZERO)));
    for group in ladders.into_iter().take(limit) {
        for idx in group.cells {
            let l = &mut site.ladders[idx];
            l.removed = true;
            terrain.remove_built_ladder(l.cell);
        }
        events.push(SimEvent::SupportRemoved { pos: group.min.as_vec3() + Vec3::new(0.5, 0.0, 0.5) });
    }
    let scaffolds = supports(site.scaffolds.iter().enumerate().filter(|(_, s)| s.built && !s.removed)
        .map(|(i, s)| (i, s.cell, s.normal_xz)));
    for group in scaffolds.into_iter().take(limit) {
        for idx in group.cells {
            let s = &mut site.scaffolds[idx];
            s.removed = true;
            terrain.remove_built_scaffold(s.cell);
        }
        let center = (group.min.as_vec3() + group.max.as_vec3() + Vec3::ONE) * 0.5;
        events.push(SimEvent::SupportRemoved { pos: center });
    }
    //相邻立柱可能属于不同工作面，移除上层后露出的下层需要重新显示顶板。
    if site.scaffolds.iter().any(|s| s.built && !s.removed) {
        let live: std::collections::HashSet<_> = site.scaffolds.iter().filter(|s| s.built && !s.removed)
            .map(|s| s.cell).collect();
        for s in site.scaffolds.iter_mut().filter(|s| s.built && !s.removed) {
            s.is_top_of_col = !live.contains(&(s.cell + IVec3::Y));
        }
    }
}
