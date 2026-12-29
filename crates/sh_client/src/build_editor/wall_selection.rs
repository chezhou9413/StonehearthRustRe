use sh_assets::i18n as lang;
use std::collections::{BTreeSet, HashMap};
use glam::{IVec2, IVec3};
use sh_assets::building_template::BuildVoxelKind as Kind;

use super::BuildingDraft;
use super::layout::Wall;

impl BuildingDraft {
    //选楼板时使用整间房，选墙面时只命中相应两柱之间的部分。
    pub fn select_part(&mut self, id: Option<u32>) {
        self.selected_fixtures.clear();
        if self.selected_structure != id || !self.selected_others.is_empty() || !self.selected_walls.is_empty() {
            self.selected_structure = id;
            self.block_faces.clear();
            self.selected_others.clear();
            self.selected_walls.clear();
            self.mesh_dirty = true;
        }
    }

    //由墙面实体反查墙线。交界柱优先选择当前点击面所朝的墙。
    pub fn wall_index(&self, p: IVec3, face: IVec3) -> Option<usize> {
        let v = self.voxels.get(&p)?;
        if !matches!(v.kind, Kind::Wall | Kind::Column) { return None; }
        self.layout.walls.iter().enumerate().filter(|(_, w)| w.contains(p))
            .max_by_key(|(_, w)| (w.normal.abs() == face.abs(), w.belongs(v.structure)))
            .map(|(i, _)| i)
    }

    //主选是墙段时不把所属房间当作整间选中。
    pub(super) fn whole_parts(&self) -> impl Iterator<Item = u32> + '_ {
        self.selected_others.iter().copied().chain(self.selected_structure.filter(|_| self.selected_walls.is_empty()))
    }

    //包括明确点选的整件、墙段和配件，整间房不拆成多段计数。
    pub fn selection_count(&self) -> usize {
        self.selected_fixtures.len() + self.selected_others.len()
            + self.selected_walls.len().max(usize::from(self.selected_structure.is_some()))
    }

    //配件与结构共享选区，混选时没有通用的拖动方式。
    pub fn mixed_fixture_selection(&self) -> bool {
        self.selected_structure.is_some() && !self.selected_fixtures.is_empty()
    }

    //直接点击选择一件，Shift 增减配件时保留已选墙段和整件。
    pub fn select_fixture(&mut self, index: usize, add: bool) {
        if !add { self.select_part(None); }
        if !self.selected_fixtures.insert(index) { self.selected_fixtures.remove(&index); }
    }

    //Shift 减选后按剩余选区更新提示，避免继续显示上一次操作。
    pub fn selection_hint(&self) -> Option<String> {
        let count = self.selection_count();
        if count == 0 { return None; }
        Some(if self.mixed_fixture_selection() {
            lang::trf("client.build_editor.selected_accessories_rotated_together_accessorie", &[format_args!("{count}")])
        } else if !self.selected_fixtures.is_empty() {
            lang::trf("client.build_editor.selected_spare_parts_shift_add", &[format_args!("{count}")])
        } else if let Some(face) = self.single_block_face() {
            lang::trf("client.build_editor.selected_g_drag_golden_arrows", &[format_args!("{}", face.cells.len())])
        } else if self.selected_material_tabs().is_empty() {
            lang::trf("client.build_editor.selected_common_material_parts_shift", &[format_args!("{count}")])
        } else if self.mixed_wall_selection() {
            lang::trf("client.build_editor.selected_want_move_whole_group", &[format_args!("{count}")])
        } else if self.wall_count() > 0 {
            lang::tr("client.build_editor.shift_adds_drops_wall_segment").into()
        } else {
            lang::trf("client.build_editor.selected_item_shift_point_increases", &[format_args!("{count}")])
        })
    }

    //点选检查以实际部件为单位，整间房已高亮时仍能单独选墙。
    pub fn part_selected_at(&self, p: IVec3, wall: Option<usize>) -> bool {
        if let Some(i) = wall { return self.selected_walls.contains(&i); }
        self.voxels.get(&p).is_some_and(|v| self.selected_voxel(p, v.structure))
    }

    //按住 Shift 增减整件或单段墙。双击墙面选取这一圈，已选整件仍各自保留。
    pub fn select_voxel(&mut self, p: IVec3, face: IVec3, wall: Option<usize>, all: bool, add: bool) {
        let Some(id) = self.voxels.get(&p).map(|v| v.structure) else { return };
        if !add { self.select_part(None); }
        if self.selected_walls.is_empty() && let Some(main) = self.selected_structure.take() {
            self.selected_others.push(main);
        }
        let mut side = self.selected_structure;
        if let Some(i) = wall {
            let w = &self.layout.walls[i];
            let room = if w.normal.dot(face) > 0 { w.peer.unwrap_or(w.owner) } else { w.owner };
            if all {
                for (index, edge) in self.layout.walls.iter().enumerate() {
                    if edge.belongs(room) && !self.selected_walls.contains(&index) { self.selected_walls.push(index); }
                }
                side = Some(room);
            } else if let Some(at) = self.selected_walls.iter().position(|&j| j == i) {
                self.selected_walls.remove(at);
            } else {
                self.selected_walls.push(i);
                side = Some(room);
            }
        } else if let Some(at) = self.selected_others.iter().position(|&part| part == id) {
            self.selected_others.remove(at);
            self.block_faces.remove(&id);
        } else {
            self.selected_others.push(id);
        }
        self.selected_structure = if let Some(&index) = self.selected_walls.last() {
            let last = &self.layout.walls[index];
            Some(side.filter(|&part| last.belongs(part)).unwrap_or(last.owner))
        } else { self.selected_others.pop() };
        self.mesh_dirty = true;
    }

    //楼板的快捷升降按整圈处理。明确选中墙时才限制到墙段。
    pub(super) fn wall_indices(&self) -> Vec<usize> {
        if !self.selected_walls.is_empty() { return self.selected_walls.clone(); }
        self.layout.walls.iter().enumerate().filter_map(|(i, w)|
            self.selected_structure.is_some_and(|id| w.belongs(id)).then_some(i)).collect()
    }

    //高亮和刷子更新都使用同一片选区。
    pub fn selected_voxel(&self, p: IVec3, owner: u32) -> bool {
        if let Some(face) = self.block_faces.get(&owner) { return face.cells.contains(&p); }
        self.whole_parts().any(|id| id == owner) || self.selected_walls.iter().any(|&i| self.layout.walls[i].contains(p))
    }

    //从楼板选整间房时使用该房间自己的参数，直接点选墙段时使用当前可见面。
    pub(super) fn wall_properties(&self, i: usize) -> (i32, &str, &str) {
        let w = &self.layout.walls[i];
        if self.selected_walls.is_empty() && w.peer == self.selected_structure
            && let Some(side) = &w.peer_side {
            return (side.height, &side.brush, &side.column);
        }
        (w.height, &w.brush, &w.column)
    }

    //界面分别显示最矮和最高墙段。多选升降只加减相同的格数。
    pub fn selected_heights(&self) -> Option<(i32, i32)> {
        if !self.selected_others.is_empty() || !self.selected_fixtures.is_empty() { return None; }
        let mut heights = self.wall_indices().into_iter().map(|i| self.wall_properties(i).0);
        let h = heights.next()?;
        Some(heights.fold((h, h), |(lo, hi), v| (lo.min(v), hi.max(v))))
    }

    //是否选中一面或多面墙，决定墙刷的覆盖范围与拖动提示。
    pub fn wall_count(&self) -> usize { self.selected_walls.len() }

    //只有选中的墙段和独立墙能单独指定剖视方向，整间房保留各自的外法线。
    pub fn wall_facing_selection(&self) -> Option<Option<IVec3>> {
        let index = self.selected_walls.first().copied().or_else(|| {
            let id = self.selected_structure?;
            self.layout.walls.iter().position(|w| w.free && w.owner == id)
        })?;
        Some(self.layout.walls[index].view_normal)
    }

    //按原来的柱归属重算转角，门窗挖掉的墙格也随选区更新。
    pub fn set_wall_facing(&mut self, normal: Option<IVec3>) {
        let indices = self.wall_indices();
        if indices.iter().all(|&i| self.layout.walls[i].view_normal == normal) { return; }
        self.record_edit();
        let mut levels = BTreeSet::new();
        for i in indices {
            let wall = &mut self.layout.walls[i];
            wall.view_normal = normal;
            levels.insert(wall.a.y);
        }
        for y in levels {
            for (foot, post) in self.layout.posts(y) {
                let wall = &self.layout.walls[post.index];
                for h in 0..wall.height {
                    let pos = foot + IVec3::Y * h;
                    if let Some(voxel) = self.voxels.get_mut(&pos).or_else(|| self.layout.portal_fill.get_mut(&pos))
                        && matches!(voxel.kind, Kind::Wall | Kind::Column) && wall.belongs(voxel.structure) {
                        voxel.wall = sh_assets::building_template::WallView::new(post.normal, h == 0);
                    }
                }
            }
        }
        self.mesh_dirty = true;
    }

    //同时选中整件和局部墙面时只开放共同的材质操作。
    pub fn mixed_wall_selection(&self) -> bool {
        !self.selected_others.is_empty() && !self.selected_walls.is_empty()
    }

    //提交时把墙段从房间编号中分离。开窗和开门不割断原墙，共墙和交点沿用实际生成墙柱的归属。
    pub(super) fn blueprint_walls(&self) -> HashMap<(u32, i32, i32), u32> {
        let mut walls = HashMap::new();
        let base = self.next_structure();
        let levels: BTreeSet<_> = self.layout.walls.iter().map(|w| w.a.y).collect();
        for y in levels {
            for (p, post) in self.layout.posts(y) {
                let owner = self.layout.walls[post.index].owner;
                walls.insert((owner, p.x, p.z), base + post.index as u32);
            }
        }
        let mut next = base + self.layout.walls.len() as u32;
        //山墙按屋面原轮廓分段。挑檐、手绘开孔和屋脊高度不改变墙段的连续性。
        for roof in self.roofs.iter().filter(|r| r.cfg.drop_walls) {
            for normal in [IVec2::NEG_X, IVec2::X, IVec2::NEG_Y, IVec2::Y] {
                let step = IVec2::new(normal.y.abs(), normal.x.abs());
                let on_edge = |p| roof.cells.contains(&p) && !roof.cells.contains(&(p + normal));
                let mut starts: Vec<_> = roof.cells.iter().copied().filter(|&p| on_edge(p) && !on_edge(p - step)).collect();
                starts.sort_unstable_by_key(|p| (p.x, p.y));
                for mut p in starts {
                    if roof.cells.contains(&(p - step)) {
                        walls.entry((roof.structure, p.x - step.x, p.y - step.y)).or_insert(next);
                    }
                    while on_edge(p) {
                        walls.entry((roof.structure, p.x, p.y)).or_insert(next);
                        p += step;
                    }
                    if roof.cells.contains(&p) { walls.entry((roof.structure, p.x, p.y)).or_insert(next); }
                    next += 1;
                }
            }
        }
        walls
    }


    //水平拖动手柄只作用于一段周墙。
    pub(super) fn single_wall(&self) -> Option<&Wall> {
        if let [i] = self.selected_walls.as_slice() { Some(&self.layout.walls[*i]) } else { None }
    }
}
