use std::collections::{BTreeMap, HashSet, VecDeque};
use glam::{IVec2, IVec3, Vec3};
use crate::{ConstructionSite, SimEvent, VoxelWorld, entity::Citizen};
use crate::nav::topology::can_step_between;
use crate::voxel_world::NAV_SCAFFOLD;

//只缓存当前通行条件下不用本工地支架也能返回室外的落脚点。
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct Exits {
    revision: Option<u64>,
    cells: HashSet<IVec3>,
}

impl Exits {
    //工人接梯、拆架或改变地形后，旧的连通结果不再有效。
    pub(super) fn reachable(&self, terrain: &VoxelWorld, cell: IVec3) -> bool {
        self.revision == Some(terrain.nav_revision) && self.cells.contains(&cell)
    }
}

impl ConstructionSite {
    //已铺的临时梯段和脚手架顶面都可能在下一批撤掉。
    pub(super) fn temporary_stands(&self) -> HashSet<IVec3> {
        self.ladders.iter().filter(|l| l.built && !l.removed).map(|l| l.cell)
            .chain(self.scaffolds.iter().filter(|s| s.built && !s.removed).map(|s| s.cell + IVec3::Y)).collect()
    }

    //楼上有人时从外墙周围的地面反向查找永久通道，保留手动木梯，排除各工地的临时梯架。
    pub(super) fn check_exits(&mut self, terrain: &VoxelWorld, citizens: &[Citizen], ladders: &[crate::StandaloneLadder]) {
        if self.plan.exits.revision == Some(terrain.nav_revision) { return; }
        let (lo, hi) = self.bounds_xz();
        if !citizens.iter().map(Citizen::cell_pos).any(|p| p.y >= self.origin.y + 2
            && p.x >= lo.x && p.x <= hi.x && p.z >= lo.y && p.z <= hi.y) { return; }
        let perm_ladder = |p: IVec3| terrain.is_ladder(p.x, p.y, p.z) && ladders.iter().any(|l| {
            l.base.x == p.x && l.base.z == p.z && p.y >= l.base.y
                && l.built.get((p.y - l.base.y) as usize) == Some(&true)
        });
        let perm_walkable = |p: IVec3| terrain.walkable_after_teardown(p, perm_ladder(p));
        let mut cells = HashSet::new();
        let mut queue = VecDeque::new();
        for p in super::collect_exterior_ground_cells(terrain, self, self.origin) {
            if perm_walkable(p) && cells.insert(p) { queue.push_back(p); }
        }
        while let Some(p) = queue.pop_front() {
            for dir in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::ZERO] {
                let side = p + dir;
                if side.x < lo.x - 3 || side.x > hi.x + 3 || side.z < lo.y - 3 || side.z > hi.y + 3 { continue; }
                for dy in [0, 1, -1] {
                    let q = side + IVec3::Y * dy;
                    if cells.contains(&q) || !perm_walkable(q) { continue; }
                    let connected = if dir == IVec3::ZERO {
                        perm_ladder(p) || perm_ladder(q)
                    } else {
                        can_step_between(terrain, p, q)
                    };
                    if connected { cells.insert(q); queue.push_back(q); }
                }
            }
        }
        self.plan.exits = Exits { revision: Some(terrain.nav_revision), cells };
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
    world.settle_ground_items(stands, first_new);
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
