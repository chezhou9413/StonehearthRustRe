use std::collections::{HashMap, HashSet};
use glam::{IVec2, IVec3};

use crate::building::{LadderCell, ScaffoldCell};
use super::{Plan, NONE};
use super::super::support_work;

//区分砌筑与配件的依赖轮次，避免同轮多次接梯重复计数。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum LadderStage {
    Masonry(u32),
    Fixture(u32),
}

impl Plan {
    //按依赖轮次统计施工期间的接梯和中途拆架工序，同轮多次施工只计一次。
    pub(in crate::build_scheduler) fn support_steps(&self, ladders: &[LadderCell], scaffolds: &[ScaffoldCell]) -> u32 {
        self.ladder_steps(ladders, scaffolds) + self.reduction_steps(scaffolds)
    }

    //查询指定格所属砌筑构件的依赖轮次，忽略门窗和预留通道占位。
    fn voxel_round_at(&self, cell: IVec3) -> Option<u32> {
        let idx = self.cells.get(&cell).copied().filter(|&i| i != NONE)?;
        Some(self.pieces[self.group[idx]].depth)
    }

    //查询配件的依赖轮次，无结构承托的独立配件归入第 0 轮。
    fn fixture_round(&self, idx: usize) -> u32 {
        self.fixtures[idx].iter().map(|&j| self.pieces[j].depth).max().unwrap_or(0)
    }

    //将已建成的连续梯段归属到对应依赖轮次，按阶段去重。
    fn ladder_steps(&self, ladders: &[LadderCell], scaffolds: &[ScaffoldCell]) -> u32 {
        let mut built: Vec<_> = ladders.iter()
            .filter(|l| l.built)
            .map(|l| (l.cell, l.normal_xz))
            .collect();
        if built.is_empty() { return 0; }
        built.sort_unstable_by_key(|&(p, n)| (p.x, p.z, n.x, n.y, p.y));
        built.dedup();
        let mut built_scaffolds: HashMap<IVec3, Vec<IVec2>> = HashMap::new();
        for s in scaffolds.iter().filter(|s| s.built) {
            let normals = built_scaffolds.entry(s.cell).or_default();
            if !normals.contains(&s.normal_xz) { normals.push(s.normal_xz); }
        }
        let mut fixture_cells: HashMap<IVec3, u32> = HashMap::new();
        for (idx, edges) in self.fixture_edges.iter().enumerate() {
            let round = self.fixture_round(idx);
            for &edge in edges {
                fixture_cells.entry(edge).and_modify(|r| *r = (*r).max(round)).or_insert(round);
            }
        }
        let mut stages = HashSet::new();
        for (i, &(top, normal_xz)) in built.iter().enumerate() {
            if built.get(i + 1) == Some(&(top + IVec3::Y, normal_xz)) { continue; }
            if let Some(stage) = self.ladder_stage(top, normal_xz, &built_scaffolds, &fixture_cells) {
                stages.insert(stage);
            }
        }
        (stages.len() as u32).max(1)
    }

    //依次按支架接梯、直达接梯和桥接楼面推断单段木梯所属阶段。
    fn ladder_stage(
        &self,
        top: IVec3,
        normal_xz: IVec2,
        built_scaffolds: &HashMap<IVec3, Vec<IVec2>>,
        fixture_cells: &HashMap<IVec3, u32>,
    ) -> Option<LadderStage> {
        let n = IVec3::new(normal_xz.x, 0, normal_xz.y);
        if n == IVec3::ZERO { return None; }
        let anchor = top - n - IVec3::Y;
        if let Some(normals) = built_scaffolds.get(&anchor) {
            let ordered = normals.iter().copied().filter(|&sn| sn == normal_xz)
                .chain(normals.iter().copied().filter(|&sn| sn != normal_xz));
            for sn in ordered {
                if let Some(round) = self.voxel_round_at(anchor - IVec3::new(sn.x, 0, sn.y)) {
                    return Some(LadderStage::Masonry(round));
                }
            }
        }
        let side = top - n;
        if built_scaffolds.get(&side).is_some_and(|normals| normals.contains(&normal_xz)) {
            let mut col_top = side;
            while built_scaffolds.get(&(col_top + IVec3::Y)).is_some_and(|normals| normals.contains(&normal_xz)) {
                col_top += IVec3::Y;
            }
            if let Some(round) = self.voxel_round_at(col_top - n).or_else(|| self.voxel_round_at(side - n)) {
                return Some(LadderStage::Masonry(round));
            }
        }
        for radius in [1, 2] {
            for down in 0..=3 {
                let target = top - n * radius + IVec3::Y * down;
                if let Some(&round) = fixture_cells.get(&target) {
                    return Some(LadderStage::Fixture(round));
                }
                if let Some(round) = self.voxel_round_at(target) {
                    return Some(LadderStage::Masonry(round));
                }
            }
        }
        self.voxel_round_at(anchor).map(LadderStage::Masonry)
    }

    //将中途拆除的连续支架列归属到解锁其拆除的最高依赖轮次，按轮次去重。
    fn reduction_steps(&self, scaffolds: &[ScaffoldCell]) -> u32 {
        let mut removed: Vec<_> = scaffolds.iter()
            .filter(|s| s.built && s.removed)
            .map(|s| s.cell)
            .collect();
        if removed.is_empty() { return 0; }
        removed.sort_unstable_by_key(|p| (p.x, p.z, p.y));
        removed.dedup();
        let mut stages = HashSet::new();
        let mut prev: Option<IVec3> = None;
        for cell in removed {
            //同一立柱连续拆除时，最低一格的覆盖范围已包含上段全部目标。
            if prev == Some(cell - IVec3::Y) {
                prev = Some(cell);
                continue;
            }
            prev = Some(cell);
            if let Some(round) = self.scaffold_reduction_round(cell) {
                stages.insert(round);
            }
        }
        (stages.len() as u32).max(1)
    }

    //查出覆盖范围内阻止支架提前拆除的最高依赖轮次。
    fn scaffold_reduction_round(&self, cell: IVec3) -> Option<u32> {
        let masonry = self.pieces.iter()
            .filter(|p| support_work::scaffold_covers_box(cell, p.lo, p.hi, self.reach.radius))
            .map(|p| p.depth)
            .max();
        let fixture = self.fixture_edges.iter().enumerate()
            .filter(|(_, edges)| edges.iter().any(|&e| support_work::scaffold_covers(cell, e, super::super::hammer::TOOL.radius)))
            .map(|(i, _)| self.fixture_round(i))
            .max();
        match (masonry, fixture) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }
}
