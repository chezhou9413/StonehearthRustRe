use sh_assets::i18n as lang;
use std::collections::{HashMap, HashSet};
use glam::{IVec2, IVec3};
use sh_assets::{AssetDatabase, building_template::{BrushCache, BuildVoxelKind as Kind}};

use super::draft::{BuildingDraft, DraftSnapshot};
use super::layout::Wall;

impl BuildingDraft {
    //分墙工具再次点到直墙的分段柱时合并两侧，真实转角和门窗不参与。
    pub fn split_target(&self, hit: IVec3) -> Result<(usize, Option<usize>, IVec3, IVec3), &'static str> {
        let i = self.wall_index(hit, IVec3::ZERO).ok_or(lang::tr("client.build_editor.please_select_flat_wall"))?;
        let walls = &self.layout.walls;
        let w = &walls[i];
        let foot = hit.with_y(w.a.y);
        let top = foot + IVec3::Y * (w.height - 1);
        if foot == w.a || foot == w.b {
            let mut adjacent = walls.iter().enumerate().filter(|(j, side)| *j != i && side.contains(foot));
            if let Some((j, _)) = adjacent.next() && adjacent.next().is_none() {
                let (left, right) = if foot == w.a { (j, i) } else { (i, j) };
                if super::layout::Layout::can_join(&walls[left], &walls[right])
                    && (0..w.height).all(|y| self.voxels.get(&(foot + IVec3::Y * y)).is_some_and(|v| v.kind == Kind::Column))
                {
                    return Ok((left, Some(right), foot, top));
                }
            }
            return Err(lang::tr("client.build_editor.keep_wall_both_sides_column"));
        }
        if (0..w.height).any(|y| self.voxels.get(&(foot + IVec3::Y * y)).is_none_or(|v| v.kind != Kind::Wall || !w.belongs(v.structure))) {
            return Err(lang::tr("client.build_editor.t_go_through_door_window"));
        }
        Ok((i, None, foot, top))
    }

    //以柱心为分界，显示分段后两面墙各自的跨度。合并时沿用两侧的外端柱。
    pub fn split_spans(&self, hit: IVec3) -> Option<[IVec3; 3]> {
        let (left, right, _, top) = self.split_target(hit).ok()?;
        let walls = &self.layout.walls;
        Some([walls[left].a.with_y(top.y), top, walls[right.unwrap_or(left)].b.with_y(top.y)])
    }

    //去掉共用的分段柱，独立墙的墙格及门窗背衬一起归回左段。
    fn join_wall(&mut self, i: usize, j: usize, assets: &AssetDatabase, cache: &mut BrushCache) {
        let left = &self.layout.walls[i];
        let foot = left.b;
        let owner = left.owner;
        let span = left.length();
        let wall_brush = left.brush.clone();
        let right = &self.layout.walls[j];
        if right.free {
            for v in self.voxels.values_mut().chain(self.layout.portal_fill.values_mut()) {
                if v.structure == right.owner { v.structure = owner; }
            }
        }
        let mat = assets.brushes.material_for_brush(&wall_brush, Kind::Wall);
        for y in 0..right.height {
            let v = self.voxels.get_mut(&(foot + IVec3::Y * y)).unwrap();
            v.kind = Kind::Wall;
            v.brush.clone_from(&wall_brush);
            v.mat = mat;
            v.color = cache.sample_color(&assets.vfs, &assets.registry, &wall_brush, span, y, 0, v.color);
        }
        self.layout.walls[i].b = right.b;
        self.layout.walls.remove(j);
        self.mesh_dirty = true;
    }

    //独立墙不经过房间轮廓重建，复位或调回等高时从两端收回分段柱。
    pub(super) fn merge_free_wall(&mut self, assets: &AssetDatabase, cache: &mut BrushCache) {
        if !self.selected_others.is_empty() || self.selected_walls.len() > 1 { return; }
        while let Some(wall) = self.layout.walls.iter().find(|w| w.free && Some(w.owner) == self.selected_structure) {
            let Some((i, j)) = [wall.a, wall.b].into_iter().find_map(|p| {
                let (i, j, ..) = self.split_target(p).ok()?;
                Some((i, j?))
            }) else { break };
            self.selected_structure = Some(self.layout.walls[i].owner);
            self.join_wall(i, j, assets, cache);
            if let Some(selected) = self.selected_walls.first_mut() { *selected = i - usize::from(j < i); }
        }
    }

    //分开的两段墙可以独立调高、刷漆和推拉。
    pub fn split_wall(&mut self, hit: IVec3, assets: &AssetDatabase, cache: &mut BrushCache, brush: &str)
        -> Result<&'static str, &'static str>
    {
        let (i, join, foot, _) = self.split_target(hit)?;
        self.push_undo();
        if let Some(j) = join {
            self.join_wall(i, j, assets, cache);
            return Ok(lang::tr("client.build_editor.wall_joined"));
        }
        let left = &mut self.layout.walls[i];
        let mut right = left.clone();
        right.a = foot;
        right.column = brush.to_owned();
        left.b = foot;
        //独立墙按构件平移，分开的墙身和被门窗遮住的墙格必须一起换归属。
        if right.free {
            let owner = self.next_structure();
            for (p, v) in self.voxels.iter_mut().chain(&mut self.layout.portal_fill) {
                if v.structure == right.owner && right.contains(*p) && p.with_y(foot.y) != foot {
                    v.structure = owner;
                }
            }
            right.owner = owner;
        }
        let mat = assets.brushes.material_for_brush(brush, Kind::Column);
        for y in 0..right.height {
            let v = self.voxels.get_mut(&(foot + IVec3::Y * y)).unwrap();
            v.kind = Kind::Column;
            v.brush = brush.to_owned();
            v.mat = mat;
            v.color = cache.sample_color(&assets.vfs, &assets.registry, brush, 0, y, 0, v.color);
        }
        self.layout.walls.push(right);
        self.mesh_dirty = true;
        Ok(lang::tr("client.build_editor.walls_organized_so_they_adjusted"))
    }

    //直拖墙面只取法线方向的距离，拖楼板和独立墙则平移整个构件。
    pub fn drag_structure(&mut self, hit: IVec3, delta: IVec3, shift: bool, terrain: &sh_sim::VoxelWorld,
                          assets: &AssetDatabase, cache: &mut BrushCache)
        -> Result<&'static str, &'static str>
    {
        let v = self.voxels.get(&hit).ok_or(lang::tr("client.build_editor.moving_structure_selected"))?;
        if self.mixed_wall_selection() { return Err(lang::tr("client.build_editor.entire_section_wall_only_replaced")); }
        if self.selected_walls.len() > 1 { return Err(lang::tr("client.build_editor.please_pick_only_one_wall")); }
        if let Some(&i) = self.selected_walls.iter().find(|&&i| self.layout.walls[i].contains(hit))
            && !self.layout.walls[i].free {
            return self.push_wall(i, delta, shift, terrain, assets, cache);
        }
        self.move_part(v.structure, shift, delta, terrain, assets, cache)
    }

    //同一个扫掠区域从收缩方交给扩张方，外墙则在房间与空地之间增减方格。
    fn sweep(&self, next: &mut DraftSnapshot, w: &Wall, amount: i32) -> Result<(), &'static str> {
        let dir = w.normal * amount.signum();
        let (from, to) = if amount > 0 { (w.peer, Some(w.owner)) } else { (Some(w.owner), w.peer) };
        for x in 0..w.length() {
            let p = w.a + w.step() * x + dir.min(IVec3::ZERO);
            for n in 0..amount.abs() {
                let q = p + dir * n;
                if self.layout.tiles.get(&q).copied() != from { return Err(lang::tr("client.build_editor.walls_t_go_through_other")); }
                if let Some(id) = to { next.layout.tiles.insert(q, id); } else { next.layout.tiles.remove(&q); }
            }
            if let Some(id) = from && (amount.abs()..amount.abs() + 2).any(|n|
                self.layout.tiles.get(&(p + dir * n)) != Some(&id))
            {
                return Err(lang::tr("client.build_editor.s_least_one_room_between"));
            }
        }
        Ok(())
    }

    //推拉屋檐轮廓时区分墙的两侧。跨过两间房的整片屋面不随隔墙移动。
    fn move_eaves(&self, next: &mut DraftSnapshot, w: &Wall, d: IVec3, moved: &HashSet<u32>) -> Result<(), &'static str> {
        let flat = |p: IVec3| IVec2::new(p.x, p.z);
        for (r, old) in next.roofs.iter_mut().zip(&self.roofs) {
            if moved.contains(&r.structure) || r.y != w.a.y + w.height { continue; }
            let Some(n) = [w.normal, -w.normal].into_iter().find(|&n| {
                w.feet().any(|p| p != w.a && p != w.b && old.cells.contains(&flat(p))
                    && old.cells.contains(&flat(p - n)) && !old.cells.contains(&flat(p + n)))
            }) else { continue };
            for foot in w.feet().filter(|&p| old.cells.contains(&flat(p)) && !old.cells.contains(&flat(p + n))) {
                let side = if foot == w.a { -w.step() } else { w.step() };
                let split = (foot == w.a || foot == w.b) && old.cells.contains(&flat(foot + side));
                if d.dot(n) > 0 {
                    for depth in 1..=d.dot(n) { r.cells.insert(flat(foot + n * depth)); }
                } else if !split {
                    for depth in 0..-d.dot(n) { r.cells.remove(&flat(foot - n * depth)); }
                }
            }
            let follows = |p: IVec3| w.contains(p.with_y(w.a.y)) && old.cells.contains(&flat(p))
                && !old.cells.contains(&flat(p + n));
            self.slide_gable(&mut next.fixtures, &mut next.layout.portal_fill, old.structure, follows, d)?;
            r.wall_edits = old.wall_edits.iter().map(|(&p, edit)|
                (if follows(p) { p + d } else { p }, edit.clone())).collect();
        }
        Ok(())
    }

    //公共墙两侧共用一份墙面和配件，联动房间的楼板与屋顶一次性入栈。
    pub(super) fn push_wall(&mut self, i: usize, delta: IVec3, shift: bool, terrain: &sh_sim::VoxelWorld,
                            assets: &AssetDatabase, cache: &mut BrushCache)
        -> Result<&'static str, &'static str>
    {
        let w = &self.layout.walls[i];
        let amount = w.normal.dot(delta);
        if amount == 0 { return Err(lang::tr("client.build_editor.drag_direction_vertically_over_wall")); }
        let offset = w.normal * amount;
        let moved = w.shifted(offset);
        if moved.a.min_element() < 0 || !terrain.in_bounds(moved.b.x, moved.b.y, moved.b.z) { return Err(lang::tr("client.build_editor.move_back_wall_get_out")); }
        let mut next = self.snapshot();
        self.sweep(&mut next, w, amount)?;
        let mut movers = self.supported_parts(w.owner, |p| w.contains(p), shift, None);
        movers.remove(&w.owner);
        if let Some(other) = w.peer { movers.remove(&other); }
        for f in &mut next.fixtures {
            let p = f.local_pos;
            let normal = f.support_normal();
            let on_wall = f.wall_mounted && normal.abs() == w.normal.abs()
                && w.contains(p - normal) && !self.layout.portal_fill.contains_key(&p);
            if w.contains(p) || on_wall {
                f.local_pos += offset;
            } else {
                let depth = (p - w.a).dot(w.normal);
                if (amount.min(0)..=amount.max(0)).contains(&depth) && w.contains(p - w.normal * depth) {
                    return Err(lang::tr("client.build_editor.please_remove_furniture_accessories_have"));
                }
            }
        }
        self.move_eaves(&mut next, w, offset, &movers)?;
        self.translate_parts(&mut next, &movers, offset, assets, cache)?;
        let index = next.layout.walls.iter().position(|wall| wall.owner == w.owner && wall.a == w.a && wall.b == w.b)
            .ok_or(lang::tr("client.build_editor.walls_longer_supported_when_push"))?;
        next.layout.walls[index] = moved.clone();
        let mut next_id = super::room_split::next_structure_id(self, &next);
        let mut origins = HashMap::new();
        next.layout.split_disconnected(w.a.y, &mut next_id, &mut origins);
        next.layout.outline_with_origins(w.a.y, &moved, &origins);
        next.layout.merge_room_splits(w.a.y, |id| w.belongs(id));
        let floor = self.voxels.get(&(w.a - IVec3::Y)).ok_or(lang::tr("client.build_editor.pushing_wall_requires_complete_edge"))?;
        self.rebuild_floors_with_origins(&mut next, w.a.y, &floor.brush, &origins, assets, cache)?;
        self.rebuild_walls_with_origins(&mut next, w.a.y, Some((w, offset)), &origins, assets, cache)?;
        let selected = next.layout.walls.iter().position(|v| v.contains(moved.a) && v.contains(moved.b));
        let selected_id = selected
            .map(|idx| {
                let v = &next.layout.walls[idx];
                let orig = |id| origins.get(&id).copied().unwrap_or(id);
                [Some(v.owner), v.peer]
                    .into_iter()
                    .flatten()
                    .find(|&id| orig(id) == w.owner)
                    .unwrap_or(v.owner)
            })
            .unwrap_or(w.owner);
        let shared = w.peer.is_some();
        self.finish_part_edit(next, selected_id, terrain, assets, cache)?;
        self.selected_walls.extend(selected);
        Ok(if shared { lang::tr("client.build_editor.synchronize_rooms_both_sides_wall") }
            else if movers.is_empty() { lang::tr("client.build_editor.walls_doors_windows_floors_roofs") }
            else { lang::tr("client.build_editor.walls_have_moved_structures_supports") })
    }
}
