use std::collections::HashSet;
use glam::{IVec3, Vec3};
use sh_assets::building_template::BlockKind;

use super::BuildingDraft;

//一组手绘方块只保存选中的格和初始点击面的法线。
#[derive(Debug, Clone)]
pub(super) struct BlockFace {
    pub cells: HashSet<IVec3>,
    pub normal: IVec3,
}

//只有共面的四个相邻方向可以扩展面选区，拆分构件时使用全部六个方向。
pub(super) const NEIGHBORS: [IVec3; 6] = [
    IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z,
];

impl BuildingDraft {
    //按命中格直接识别手绘方块，避免把房屋的山墙和屋瓦交给局部挤出。
    pub fn is_block_cell(&self, p: IVec3) -> bool {
        let Some(v) = self.voxels.get(&p) else { return false };
        BlockKind::from_voxel(v.kind, v.wall).is_some() && self.free_blocks(v.structure)
    }

    //房间、楼梯、整墙和自动屋顶各自管理结构编号。
    fn free_blocks(&self, id: u32) -> bool {
        !self.layout.stairs.contains_key(&id) && !self.layout.walls.iter().any(|w| w.belongs(id))
            && !self.roofs.iter().any(|r| r.structure == id)
    }

    //新笔画或挤出面可以接通多组同类方块。只认共面相邻，保留各格材质和开孔背衬。
    pub(super) fn join_blocks(&mut self, id: u32, kind: BlockKind) {
        let mut neighbors = HashSet::new();
        for (&pos, v) in &self.voxels {
            if v.structure != id { continue; }
            for dir in NEIGHBORS {
                let q = pos + dir;
                if let Some(other) = self.voxels.get(&q).or_else(|| self.layout.portal_fill.get(&q))
                    && other.structure != id && BlockKind::from_voxel(other.kind, other.wall) == Some(kind)
                {
                    neighbors.insert(other.structure);
                }
            }
        }
        neighbors.retain(|&owner| self.free_blocks(owner));
        if neighbors.is_empty() { return; }
        for v in self.voxels.values_mut().chain(self.layout.portal_fill.values_mut()) {
            if neighbors.contains(&v.structure) { v.structure = id; }
        }
    }

    //只有单个构件的面选区可以沿法线挤出，多件仍可以一起移动。
    pub(super) fn single_block_face(&self) -> Option<&BlockFace> {
        if self.selection_count() != 1 { return None; }
        self.block_faces.get(&self.selected_structure?)
    }

    //界面显示实际格数，避免把一块连通面误报为一个方格。
    pub fn block_cell_count(&self) -> usize {
        self.block_faces.values().map(|face| face.cells.len()).sum()
    }

    //双击从命中格向外寻找同一切片内相连的裸露格，不跨台阶和断开的边。
    fn connected_face(&self, id: u32, start: IVec3, normal: IVec3) -> HashSet<IVec3> {
        let owns = |p| self.voxels.get(&p).is_some_and(|v| v.structure == id);
        let mut cells = HashSet::from([start]);
        let mut pending = vec![start];
        while let Some(p) = pending.pop() {
            for dir in NEIGHBORS {
                if dir.dot(normal) != 0 { continue; }
                let q = p + dir;
                if owns(q) && !owns(q + normal) && cells.insert(q) { pending.push(q); }
            }
        }
        cells
    }

    //Shift 在同一构件上只改变格子集合，最后一格移出后才取消这整件的选择。
    pub fn select_block(&mut self, p: IVec3, normal: IVec3, double: bool, add: bool) {
        let id = self.voxels[&p].structure;
        if !add || !self.whole_parts().any(|part| part == id) {
            self.select_voxel(p, normal, None, false, add);
        }
        if double {
            let cells = self.connected_face(id, p, normal);
            self.block_faces.insert(id, BlockFace { cells, normal });
        } else {
            let face = self.block_faces.entry(id).or_insert_with(|| BlockFace { cells: HashSet::new(), normal });
            if !face.cells.insert(p) { face.cells.remove(&p); }
            if face.cells.is_empty() { self.select_voxel(p, normal, None, false, true); }
        }
        self.mesh_dirty = true;
    }

    //框选只截取起点所在构件和所在平面的实际方格，保留开孔。
    pub fn select_block_rect(&mut self, start: IVec3, end: IVec3, normal: IVec3) {
        let id = self.voxels[&start].structure;
        let (lo, hi) = (start.min(end), start.max(end));
        let cells = self.voxels.iter().filter_map(|(&p, v)| {
            (v.structure == id && p.cmpge(lo).all() && p.cmple(hi).all()).then_some(p)
        }).collect();
        self.block_faces.insert(id, BlockFace { cells, normal });
        self.mesh_dirty = true;
        self.feedback = self.selection_hint();
    }

    //普通墙、整间房、参数化屋顶和楼梯有各自的编辑器，不能当作自由方块重新分类。
    pub fn selected_blocks(&self) -> Option<BlockKind> {
        if self.selection_count() != 1 || !self.selected_walls.is_empty() { return None; }
        self.block_kind_for(self.selected_structure?)
    }

    //混合选区里的手绘墙块和屋面块仍按方块改色。
    pub(super) fn block_kind_for(&self, id: u32) -> Option<BlockKind> {
        if let Some(face) = self.block_faces.get(&id) {
            let v = &self.voxels[face.cells.iter().next()?];
            return BlockKind::from_voxel(v.kind, v.wall);
        }
        if !self.free_blocks(id) { return None; }
        let v = self.voxels.values().find(|v| v.structure == id)?;
        BlockKind::from_voxel(v.kind, v.wall)
    }

    //整组改类只写剖视信息，保留手绘颜色、用料、局部开孔和配件。返回墙面外侧的指示箭头位置。
    pub fn change_block_kind(&mut self, kind: BlockKind) -> Option<(Vec3, IVec3)> {
        let id = self.selected_structure?;
        if self.selected_blocks()? == kind { return None; }
        let mut next = self.snapshot();
        let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
        for (&p, v) in next.voxels.iter().chain(next.layout.portal_fill.iter()) {
            if v.structure == id {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        for (&p, v) in next.voxels.iter_mut().chain(next.layout.portal_fill.iter_mut()) {
            if v.structure == id { (v.kind, v.wall) = kind.voxel(p.y == lo.y); }
        }
        let faces = std::mem::take(&mut self.block_faces);
        self.commit_change(next, id);
        self.block_faces = faces;
        let BlockKind::Wall(normal) = kind else { return None };
        let center = (lo + hi + IVec3::ONE).as_vec3() * 0.5;
        let half_size = (hi - lo + IVec3::ONE).as_vec3() * 0.5;
        Some((center + normal.as_vec3() * (half_size + Vec3::splat(0.5)), normal))
    }
}
