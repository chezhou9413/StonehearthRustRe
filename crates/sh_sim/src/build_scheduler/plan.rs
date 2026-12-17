use std::{cmp::Reverse, collections::{BinaryHeap, HashMap, HashSet, VecDeque}};

use glam::IVec3;
use sh_assets::{building_template::BuildVoxelKind, defs::ResourceCatalog};

use crate::building::{ConstructionSite, SiteFixture, SiteVoxel};
use crate::voxel_world::{NAV_BUILT_SOLID, NAV_TERRAIN_SOLID, VoxelWorld};

mod support;

const SIDES: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
const NONE: usize = usize::MAX;

//依赖只约束砌筑顺序，工人仍需找到能到达、能挥锤的位置。
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Plan {
    pub(super) group: Vec<usize>,
    remaining_by_material: [u32; 4],
    pieces: Vec<Piece>,
    fixtures: Vec<Vec<usize>>,
    pub(super) fixture_edges: Vec<Vec<IVec3>>,
    cells: HashMap<IVec3, usize>,
    pub(super) rounds: u32,
    pub(super) exits: super::teardown::Exits,
    pub(super) gather_root: Option<IVec3>,
}

#[derive(Debug, Default, Clone, PartialEq)]
struct Piece {
    lo: IVec3,
    hi: IVec3,
    depth: u32,
    remaining: usize,
    levels: Vec<usize>,
    suspended: bool,
    pending: usize,
    unlock: Vec<usize>,
}


#[derive(Default)]
struct Neighbors {
    base: i32,
    ground: bool,
    ground_below: bool,
    below: Vec<usize>,
    under: Vec<usize>,
    hanging: Vec<usize>,
    beside: Vec<usize>,
    above: Vec<usize>,
}

//原版先按结构和材质分离长方体。墙、端柱与楼板分开，门窗洞口不能跨越。
fn prisms(voxels: &[SiteVoxel], cells: &HashMap<IVec3, usize>) -> (Vec<usize>, Vec<Neighbors>) {
    let mut order: Vec<_> = (0..voxels.len()).collect();
    order.sort_unstable_by_key(|&i| {
        let p = voxels[i].world_cell;
        (p.y, p.z, p.x)
    });
    let mut group = vec![NONE; voxels.len()];
    let mut nodes = Vec::new();
    for i in order {
        if group[i] != NONE { continue; }
        let start = &voxels[i];
        let p = start.world_cell;
        let fits = |off| cells.get(&(p + off)).is_some_and(|&j| {
            let v = &voxels[j];
            group[j] == NONE && v.structure == start.structure && v.mat == start.mat
                && v.kind == start.kind && v.wall.normal == start.wall.normal
        });
        let (mut w, mut d, mut h) = (1, 1, 1);
        while fits(IVec3::X * w) { w += 1; }
        while (0..w).all(|x| fits(IVec3::new(x, 0, d))) { d += 1; }
        while (0..d).all(|z| (0..w).all(|x| fits(IVec3::new(x, h, z)))) { h += 1; }
        for y in 0..h {
            for z in 0..d {
                for x in 0..w { group[cells[&(p + IVec3::new(x, y, z))]] = nodes.len(); }
            }
        }
        nodes.push(Neighbors { base: p.y, ..Default::default() });
    }
    (group, nodes)
}

//优先沿下方承重件追溯至地面，其次侧接，最后才从上面悬挂。侧接取最低的可用构件。
fn dependencies(nodes: &[Neighbors]) -> Vec<Vec<usize>> {
    let mut work = BinaryHeap::new();
    let mut needs = vec![Vec::new(); nodes.len()];
    let mut seen = vec![false; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        if n.ground { work.push(Reverse((0usize, 0usize, i32::MIN, i, NONE))); }
    }
    while let Some(Reverse((down, side, _, i, parent))) = work.pop() {
        if seen[i] { continue; }
        seen[i] = true;
        if parent != NONE { needs[i].push(parent); }
        let n = &nodes[i];
        for (targets, d, s) in [(&n.above, down, side), (&n.beside, down, side + 1), (&n.hanging, down + 1, side)] {
            for &j in targets {
                if !seen[j] { work.push(Reverse((d, s, n.base, j, i))); }
            }
        }
    }
    //楼板应等待下方所有已接地的墙柱，低矮架空构件也需等下方净空内的结构先完工。
    let mut visited = vec![NONE; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        if !seen[i] { continue; }
        for &base in n.below.iter().chain(&n.under) {
            if !seen[base] || needs[i].contains(&base) { continue; }
            let mut stack = vec![base];
            let mut cycle = false;
            while let Some(p) = stack.pop() {
                if p == i { cycle = true; break; }
                if visited[p] == i { continue; }
                visited[p] = i;
                stack.extend(needs[p].iter().copied());
            }
            if !cycle { needs[i].push(base); }
            else { visited.fill(NONE); }
        }
    }
    needs
}

impl ConstructionSite {
    //开挖结束后从真实地形计算支点，读档时从已完成的砌块恢复剩余依赖。
    pub(crate) fn prepare_plan(&mut self, terrain: &VoxelWorld, resources: &ResourceCatalog) {
        if !self.plan.group.is_empty() || self.voxels.is_empty() && self.plan.fixture_edges.len() == self.fixtures.len() { return; }
        let cells: HashMap<_, _> = self.voxels.iter().enumerate().map(|(i,v)| (v.world_cell, i)).collect();
        let (group, mut nodes) = prisms(&self.voxels, &cells);
        let mut remaining_by_material = [0; 4];
        let mut pieces = vec![Piece { lo: IVec3::MAX, hi: IVec3::MIN, depth: 1, ..Piece::default() }; nodes.len()];
        for (idx, v) in self.voxels.iter().enumerate() {
            let i = group[idx];
            pieces[i].remaining += usize::from(!v.placed);
            remaining_by_material[v.mat as usize] += u32::from(!v.placed);
            let p = v.world_cell;
            pieces[i].lo = pieces[i].lo.min(p);
            pieces[i].hi = pieces[i].hi.max(p);
            let mut contact = |at: IVec3, vertical: bool, ground: bool| {
                if let Some(&j) = cells.get(&at) {
                    let other = group[j];
                    if i == other { return; }
                    if vertical {
                        nodes[i].below.push(other);
                        //斜坡可从下侧棱边向上砌，悬挂件只能接在正上方已完成的面上。
                        if at == p - IVec3::Y { nodes[i].hanging.push(other); }
                        nodes[other].above.push(i);
                    } else if at.y == p.y { nodes[i].beside.push(other); }
                } else {
                    let flags = terrain.nav_flags(at.x, at.y, at.z);
                    if flags & NAV_BUILT_SOLID != 0 || ground && flags & NAV_TERRAIN_SOLID != 0 {
                        nodes[i].ground = true;
                        if vertical { nodes[i].ground_below = true; }
                    }
                }
            };
            contact(p - IVec3::Y, true, true);
            contact(p + IVec3::Y, false, false);
            for d in SIDES {
                contact(p + d, false, false);
                if matches!(v.kind, BuildVoxelKind::Roof | BuildVoxelKind::Stairs)
                    && !cells.contains_key(&(p - IVec3::Y))
                {
                    contact(p + d - IVec3::Y, true, false);
                }
            }
            //低矮架空楼板或阶梯下方一至两格净空内仍有构件时，需先完成下层再封顶。
            if !cells.contains_key(&(p - IVec3::Y)) {
                for dy in [2, 3] {
                    if let Some(&j) = cells.get(&(p - IVec3::Y * dy)) {
                        let other = group[j];
                        if other != i { nodes[i].under.push(other); }
                        break;
                    }
                }
            }
        }
        for n in &mut nodes {
            for edges in [&mut n.above, &mut n.below, &mut n.under, &mut n.beside, &mut n.hanging] {
                edges.sort_unstable();
                edges.dedup();
            }
        }
        //逐层保留尚未砌筑的格数，用来划分当前可施工的高度和人数。
        for piece in &mut pieces {
            piece.levels.resize((piece.hi.y - piece.lo.y + 1) as usize, 0);
        }
        for (idx, v) in self.voxels.iter().enumerate().filter(|(_, v)| !v.placed) {
            let piece = &mut pieces[group[idx]];
            piece.levels[(v.world_cell.y - piece.lo.y) as usize] += 1;
        }
        let needs = dependencies(&nodes);
        let mut incoming = vec![0; pieces.len()];
        let mut queue = VecDeque::new();
        for (i, deps) in needs.iter().enumerate() {
            if deps.is_empty() { queue.push_back(i); }
            incoming[i] = deps.len();
            //悬挂在上部或侧墙上的构件要先从连接处落锤，不能强制从空中的最底层开工。
            pieces[i].suspended = !nodes[i].ground_below && !deps.iter().any(|j| nodes[i].below.contains(j));
            for &j in deps {
                pieces[j].unlock.push(i);
                if pieces[j].remaining > 0 { pieces[i].pending += 1; }
            }
        }
        //同轮独立的长方体只算一道砌筑工序，工人数量与每次挥锤的格数不影响庆典。
        while let Some(i) = queue.pop_front() {
            let next = pieces[i].depth + 1;
            for n in 0..pieces[i].unlock.len() {
                let j = pieces[i].unlock[n];
                pieces[j].depth = pieces[j].depth.max(next);
                incoming[j] -= 1;
                if incoming[j] == 0 { queue.push_back(j); }
            }
        }
        let mut rounds = pieces.iter().map(|p| p.depth).max().unwrap_or(0);
        let fixtures: Vec<_> = self.fixtures.iter().map(|f| fixture_support(f, resources, &cells, &group)).collect();
        rounds += fixtures.iter().map(|deps| deps.iter().map(|&j| pieces[j].depth).max().unwrap_or(0))
            .collect::<HashSet<_>>().len() as u32;
        //只排除真实占用格，楼板之上和屋檐之下仍可以搭设临时通道。
        let mut cells = cells;
        let mut fixture_edges = Vec::with_capacity(self.fixtures.len());
        for f in &self.fixtures {
            let Some(spec) = resources.find(&f.uri).and_then(|id| resources.get(id).meta.furniture.as_ref()) else {
                cells.entry(f.cell).or_insert(NONE);
                fixture_edges.push(vec![f.cell]);
                continue;
            };
            let angle = (f.yaw.to_degrees() / 90.0).round() as i32 * 90;
            let normal = sh_assets::vanilla::fixtures::wall_normal(angle);
            let mut bottom = HashMap::new();
            let mut opening = HashSet::new();
            let portal = f.wall_mounted && spec.portal_cut.is_some();
            for d in spec.fixture_cells(angle) {
                let p = f.cell + d;
                if portal { opening.insert(p); }
                let y = bottom.entry((p.x, p.z)).or_insert(p.y);
                *y = (*y).min(p.y);
                cells.entry(p).or_insert(NONE);
                if spec.door.is_some() {
                    cells.entry(p + normal).or_insert(NONE);
                    cells.entry(p - normal).or_insert(NONE);
                }
            }
            //高门窗只从实际框边找工位，保留不连续的开口。普通家具仍按底部轮廓安装。
            let mut edges: Vec<_> = if portal {
                opening.iter().copied().filter(|&p| SIDES.iter().any(|&d| !opening.contains(&(p + d)))).collect()
            } else {
                bottom.iter().filter_map(|(&(x,z), &y)| {
                    SIDES.iter().any(|d| !bottom.contains_key(&(x + d.x, z + d.z))).then_some(IVec3::new(x, y, z))
                }).collect()
            };
            edges.sort_unstable_by_key(|p| ((*p - f.cell).length_squared(), p.y, p.z, p.x));
            fixture_edges.push(edges);
        }
        self.plan = Plan { group, pieces, remaining_by_material, fixtures, fixture_edges, cells, rounds, ..Plan::default() };
    }
}

//门窗按旋转后的上下沿和两侧边框等待砌筑，跨层或跨房间的框体可能属于多个施工块。
fn fixture_support(f: &SiteFixture, resources: &ResourceCatalog, cells: &HashMap<IVec3, usize>,
                   group: &[usize]) -> Vec<usize> {
    let mut deps = Vec::new();
    let mut add = |p: IVec3| {
        if let Some(&idx) = cells.get(&p) && !deps.contains(&group[idx]) { deps.push(group[idx]); }
    };
    if let Some(spec) = resources.find(&f.uri).and_then(|id| resources.get(id).meta.furniture.as_ref()) {
        let angle = (f.yaw.to_degrees() / 90.0).round() as i32 * 90;
        if f.wall_mounted && spec.portal_cut.is_some() {
            let t = if angle.rem_euclid(180) == 0 { IVec3::X } else { IVec3::Z };
            for normal in [IVec3::Y, -IVec3::Y, t, -t] {
                for d in spec.fixture_support(angle, normal) { add(f.cell + d); }
            }
        } else {
            let n = if f.wall_mounted { sh_assets::vanilla::fixtures::wall_normal(angle) } else { IVec3::Y };
            for d in spec.fixture_support(angle, n) { add(f.cell + d); }
        }
    } else {
        add(f.cell - IVec3::Y);
    }
    deps
}

impl Plan {
    //施工块上下界均包含端点，墙体的长轴决定脚手架可以架在哪一侧。
    pub(super) fn bounds(&self, idx: usize) -> (IVec3, IVec3) {
        let piece = &self.pieces[self.group[idx]];
        (piece.lo, piece.hi)
    }

    //同一构件内可并行砌筑，其他构件须等所有前置工序落成。
    pub(super) fn ready(&self, idx: usize) -> bool {
        self.pieces[self.group[idx]].pending == 0
    }

    //无直接承托的独立配件留到主体完工后安装。
    pub(super) fn fixture_ready(&self, idx: usize) -> bool {
        let deps = &self.fixtures[idx];
        !deps.is_empty() && deps.iter().all(|&i| self.pieces[i].remaining == 0)
    }

    //门窗和预留通道只阻止搭架，不会被选作待砌的结构。
    pub(crate) fn protected(&self, cell: IVec3) -> bool { self.cells.contains_key(&cell) }

    //清障时只登记工地占地，地基挖好后再计算完整的结构依赖。
    pub(crate) fn reserve_footprint(&mut self, cells: impl Iterator<Item = IVec3>) {
        self.cells.clear();
        self.cells.extend(cells.map(|p| (p, NONE)));
    }

    //读档后施工索引由派工重建，不能将尚未重建的区域误判成空地。
    pub(crate) fn has_footprint(&self) -> bool { !self.cells.is_empty() }

    //只允许同一连续实体内部的砌筑，墙洞和独立柱不能被批量跨过。
    pub(super) fn neighbor(&self, idx: usize, cell: IVec3) -> Option<usize> {
        self.cells.get(&cell).copied().filter(|&at| at != NONE && self.group[at] == self.group[idx])
    }

    //每个构件只清点当前施工高度内的体积，已预约但仍在取料的工人也占名额。
    pub(super) fn permits(&self, voxels: &[SiteVoxel], height: i32, per_worker: usize) -> Vec<(i32, usize)> {
        let mut slots = self.pieces.iter().map(|p| {
            let (top, n) = Self::band(p, height);
            (top, n.div_ceil(per_worker))
        }).collect::<Vec<_>>();
        for (idx, v) in voxels.iter().enumerate() {
            if v.reserved_by.is_some() {
                let n = &mut slots[self.group[idx]].1;
                *n = n.saturating_sub(1);
            }
        }
        slots
    }

    //脚手架和工位独占都使用当前施工范围。
    pub(super) fn work_band(&self, idx: usize, height: i32) -> (i32, usize) {
        Self::band(&self.pieces[self.group[idx]], height)
    }

    //分段沿构件底部起算，进入下一段前先做完余下的格子。
    fn band(piece: &Piece, height: i32) -> (i32, usize) {
        if piece.suspended || piece.remaining == 0 || piece.levels.len() <= height as usize {
            return (piece.hi.y, piece.remaining);
        }
        let bottom = piece.levels.iter().position(|&n| n != 0).unwrap_or(0);
        let start = bottom / height as usize * height as usize;
        let end = (start + height as usize).min(piece.levels.len());
        (piece.lo.y + end as i32 - 1, piece.levels[start..end].iter().sum())
    }

    //工程图建好后直接取未砌格数，读档和未开工阶段仍从实际体素清点。
    pub(crate) fn remaining_materials(&self) -> Option<[u32; 4]> {
        (!self.group.is_empty()).then_some(self.remaining_by_material)
    }

    //最后一块落地才唤醒后续楼板、屋顶或悬挂件。
    pub(super) fn placed(&mut self, idx: usize, voxel: &SiteVoxel) {
        self.remaining_by_material[voxel.mat as usize] -= 1;
        let i = self.group[idx];
        let piece = &mut self.pieces[i];
        piece.levels[(voxel.world_cell.y - piece.lo.y) as usize] -= 1;
        self.pieces[i].remaining -= 1;
        if self.pieces[i].remaining == 0 {
            for n in 0..self.pieces[i].unlock.len() {
                let j = self.pieces[i].unlock[n];
                self.pieces[j].pending -= 1;
            }
        }
    }

}
