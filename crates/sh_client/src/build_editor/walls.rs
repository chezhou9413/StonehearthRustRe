use sh_assets::i18n as lang;
use std::collections::{HashMap, HashSet};
use glam::{IVec2, IVec3};
use sh_assets::{AssetDatabase, building_template::{BrushCache, BuildVoxelKind as Kind, WallView}};

use super::draft::{BuildingDraft, DraftSnapshot, DraftVoxel};
use super::layout::{Post, Wall};


impl BuildingDraft {

    //剥离本层全部原墙和门窗背后的墙格，避免非胜出墙段在交点残留旧格。
    fn strip_walls(&self, next: &mut DraftSnapshot, y: i32) {
        for w in self.layout.walls.iter().filter(|w| w.a.y == y) {
            for p in w.feet() {
                for dy in 0..w.height {
                    let q = p + IVec3::Y * dy;
                    let belongs = |v: &DraftVoxel| w.belongs(v.structure) && matches!(v.kind, Kind::Wall | Kind::Column);
                    if next.voxels.get(&q).is_some_and(belongs) { next.voxels.remove(&q); }
                    if next.layout.portal_fill.get(&q).is_some_and(belongs) { next.layout.portal_fill.remove(&q); }
                }
            }
        }
    }

    //同层墙体一起成形。原位保留颜色和开孔，平移时从墙段旧坐标搬来，新添的高度按墙刷采样。
    pub(super) fn rebuild_walls(&self, next: &mut DraftSnapshot, y: i32, slide: Option<(&Wall, IVec3)>,
                                assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        self.rebuild_walls_with_origins(next, y, slide, &HashMap::new(), assets, cache)
    }

    //拆分的墙体用原房间号判断可见侧，避免把另一侧的门窗开口和涂色带过来。
    pub(super) fn rebuild_walls_with_origins(&self, next: &mut DraftSnapshot, y: i32, slide: Option<(&Wall, IVec3)>,
        origins: &HashMap<u32, u32>, assets: &AssetDatabase, cache: &mut BrushCache,
    ) -> Result<(), &'static str> {
        self.rebuild_walls_with_maps(next, y, slide, origins, &HashMap::new(), assets, cache)
    }

    //按拆分和合并映射核对归属，只有同一房间延续下来的墙柱才继承旧涂色和挖空。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn rebuild_walls_with_maps(&self, next: &mut DraftSnapshot, y: i32, slide: Option<(&Wall, IVec3)>,
        origins: &HashMap<u32, u32>, merged: &HashMap<u32, u32>, assets: &AssetDatabase, cache: &mut BrushCache,
    ) -> Result<(), &'static str> {
        let orig = |id| origins.get(&id).copied().unwrap_or(id);
        let old_room = |id| merged.get(&id).copied().unwrap_or(id);
        let old = self.layout.posts(y);
        let mut new: Vec<_> = next.layout.posts(y).into_iter().collect();
        new.sort_unstable_by_key(|(foot, _)| (foot.y, foot.z, foot.x));
        self.strip_walls(next, y);
        for (foot, post) in new {
            let w = &next.layout.walls[post.index];
            let src = match slide {
                Some((edge, delta)) if edge.contains(foot - delta) => foot - delta,
                _ => foot,
            };
            let previous = old.get(&src).filter(|v| v.pillar == post.pillar)
                .map(|v| &self.layout.walls[v.index])
                .filter(|before| post.pillar || before.step() == w.step())
                .filter(|before| old_room(before.owner) == orig(w.owner));
            self.write_post(next, foot, post, previous.map(|w| (src, w)), assets, cache)?;
        }
        Ok(())
    }

    //每个交点只写一次。旧位置的涂色和手工开孔跟随墙体，新增部分按该段墙刷取样。
    pub(super) fn write_post(&self, next: &mut DraftSnapshot, foot: IVec3, post: Post,
        previous: Option<(IVec3, &Wall)>, assets: &AssetDatabase, cache: &mut BrushCache,
    ) -> Result<(), &'static str> {
        let w = &next.layout.walls[post.index];
        let (kind, brush) = if post.pillar { (Kind::Column, &w.column) } else { (Kind::Wall, &w.brush) };
        let mat = assets.brushes.material_for_brush(brush, kind);
        let span = (foot - w.a).dot(w.step());
        for dy in 0..w.height {
            let p = foot + IVec3::Y * dy;
            let view = WallView::new(post.normal, dy == 0);
            let mut body = None;
            //原本被遮住的墙面重新露出时，用自己的画刷生成，不复制邻室的漆色和洞口。
            if let Some((src, prev)) = previous.filter(|(_, v)| dy < v.height
                && v.peer != Some(w.owner) && w.peer != Some(v.owner)) {
                let old_pos = src + IVec3::Y * dy;
                match self.voxels.get(&old_pos).or_else(|| self.layout.portal_fill.get(&old_pos)) {
                    None => continue,
                    Some(v) if v.kind == kind && v.structure == prev.owner => {
                        body = Some(DraftVoxel { structure: w.owner, wall: view, ..v.clone() });
                    }
                    Some(v) if src == foot && (next.voxels.contains_key(&p)
                        || next.roofs.iter().any(|r| r.structure == v.structure)) => continue,
                    _ => {}
                }
            }
            if let Some(v) = next.voxels.get(&p)
                && !next.roofs.iter().any(|r| r.structure == v.structure)
            {
                return Err(lang::tr("client.build_editor.walls_will_pass_through_floors"));
            }
            let voxel = body.unwrap_or_else(|| DraftVoxel {
                structure: w.owner, mat, kind, wall: view, brush: brush.clone(),
                color: cache.sample_color(&assets.vfs, &assets.registry, brush, span, dy, 0, [0.38, 0.30, 0.22]),
            });
            next.voxels.insert(p, voxel);
        }
        Ok(())
    }

    //汇总所有受影响的墙顶。上层由多面墙承托时，取仍然有效的最高支点，防止重复升降。
    fn lift_supported(&self, next: &mut DraftSnapshot, y: i32, assets: &AssetDatabase, cache: &mut BrushCache) -> Result<HashMap<u32, IVec3>, &'static str> {
        let old = self.layout.posts(y);
        let new = next.layout.posts(y);
        let mut supports = HashMap::<u32, i32>::new();
        for (&p, before) in &old {
            let w = &self.layout.walls[before.index];
            let top = p + IVec3::Y * w.height;
            let dy = next.layout.walls[new[&p].index].height - w.height;
            let mut add = |id| {
                let v = supports.entry(id).or_insert(dy);
                *v = (*v).max(dy);
            };
            if let Some(v) = self.voxels.get(&top) && !w.belongs(v.structure) { add(v.structure); }
            for r in &self.roofs {
                if r.y == top.y && r.cells.contains(&IVec2::new(top.x, top.z)) { add(r.structure); }
            }
            if dy != 0 {
                for (i, f) in self.fixtures.iter().enumerate() {
                    if f.local_pos == top && self.parent_of(f, assets) == Some(w.owner) {
                        next.fixtures[i].local_pos.y += dy;
                    }
                }
            }
        }
        self.strip_walls(next, y);
        let mut shifts = supports.clone();
        for (&id, &dy) in &supports {
            for part in self.supported_parts(id, |_| true, true, None) {
                let prior = shifts.entry(part).or_insert(dy);
                *prior = (*prior).max(dy);
            }
        }
        let shifts = shifts.into_iter().filter_map(|(id, dy)|
            (dy != 0).then_some((id, IVec3::Y * dy))).collect();
        self.move_structures(next, &shifts, assets, cache)?;
        Ok(shifts)
    }

    //上层先调整，随后再随下层搬动。跨层选择和所有附属结构只提交一次撤销。
    pub fn change_wall_height(&mut self, delta: i32, terrain: &sh_sim::VoxelWorld, assets: &AssetDatabase,
                              cache: &mut BrushCache) -> Result<(), &'static str> {
        let id = self.selected_structure.ok_or(lang::tr("client.build_editor.please_select_wall"))?;
        let levels: std::collections::BTreeSet<_> = self.wall_indices().into_iter().filter_map(|i| {
            let w = &self.layout.walls[i];
            let height = self.wall_properties(i).0;
            ((height + delta).max(1) != height).then_some(w.a.y)
        }).collect();
        if levels.is_empty() { return Err(lang::tr("client.build_editor.keep_least_one_wall_high")); }
        if levels.len() == 1 {
            return self.adjust_level(id, *levels.first().unwrap(), delta, terrain, assets, cache);
        }
        let mut preview = self.preview_copy();
        for y in levels.into_iter().rev() {
            preview.adjust_level(id, y, delta, terrain, assets, cache)?;
        }
        let removed = self.fixtures.len() - preview.fixtures.len();
        self.accept_preview(preview);
        if removed > 0 { self.feedback = Some(lang::trf("client.build_editor.yes_parts_have_removed_sketch", &[format_args!("{removed}")])); }
        Ok(())
    }

    //按墙脚重找选区，重排后的墙段编号可能已指向其他房间。
    fn adjust_level(&mut self, id: u32, y: i32, delta: i32, terrain: &sh_sim::VoxelWorld,
                    assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        let mut next = self.snapshot();
        let mut affected = HashSet::new();
        for i in self.wall_indices() {
            let w = &mut next.layout.walls[i];
            if w.a.y != y { continue; }
            let mut other = w.take_peer();
            let side = if self.selected_walls.is_empty() {
                other.as_mut().filter(|wall| wall.owner == id).unwrap_or(&mut *w)
            } else { &mut *w };
            side.height = (side.height + delta).max(1);
            if y + side.height > terrain.size_y() { return Err(lang::tr("client.build_editor.top_wall_will_above_map")); }
            if let Some(other) = other { w.join(other); }
            affected.insert(w.owner);
            affected.extend(w.peer);
        }
        let top = |layout: &super::layout::Layout| layout.walls.iter().filter(|w| w.a.y == y
            && (affected.contains(&w.owner) || w.peer.is_some_and(|peer| affected.contains(&peer))))
            .map(|w| w.a.y + w.height).max();
        if let (Some(old), Some(new)) = (top(&self.layout), top(&next.layout))
            && self.base_ground_y.is_some_and(|base| base + self.floor_offset >= old)
        {
            next.floor_offset += new - old;
        }
        next.layout.merge_room_splits(y, |id| affected.contains(&id));
        let shifts = self.lift_supported(&mut next, y, assets, cache)?;
        self.rebuild_walls(&mut next, y, None, assets, cache)?;
        let mut selected = Vec::new();
        for &i in &self.selected_walls {
            let wall = &self.layout.walls[i];
            let d = shifts.get(&wall.owner).copied().unwrap_or_default();
            next.layout.matching_segments(wall.owner, &wall.shifted(d), &mut selected);
        }
        self.finish_part_edit(next, id, terrain, assets, cache)?;
        self.selected_walls = selected;
        self.merge_free_wall(assets, cache);
        Ok(())
    }
}
