use sh_assets::i18n as lang;
use std::collections::HashSet;

use glam::IVec3;
use sh_assets::{AssetDatabase, building_template::{BlockKind, BrushCache}, defs::ResourceCatalog};
use sh_sim::VoxelWorld;

use super::{BuildingDraft, blocks::NEIGHBORS, check_geometry};

impl BuildingDraft {
    //在预览副本上沿第一次点选的法线拉伸。向外从下一格开始，向内先削选中的这一层。
    pub(super) fn extrude_blocks(&mut self, before: &BuildingDraft, delta: IVec3, terrain: &VoxelWorld,
                                assets: &AssetDatabase, cache: &mut BrushCache) -> Result<&'static str, &'static str> {
        let id = before.selected_structure.ok_or(lang::tr("client.build_editor.please_select_diamonds_first"))?;
        let face = before.single_block_face().ok_or(lang::tr("client.build_editor.select_only_group_diamonds"))?;
        let kind = before.selected_blocks().ok_or(lang::tr("client.build_editor.only_squeeze_out_squares"))?;
        let normal = face.normal;
        let distance = delta.dot(normal);
        if distance == 0 { return Err(lang::tr("client.build_editor.please_drag_arrow_direction")); }
        let mut changed = 0;
        if distance > 0 {
            //同一列加选多格时，外侧格的颜色优先，重叠部分只写一次。
            let mut starts: Vec<_> = face.cells.iter().copied().collect();
            starts.sort_unstable_by_key(|p| std::cmp::Reverse(p.dot(normal)));
            for start in starts {
                let end = start + delta;
                if !terrain.in_bounds(end.x, end.y, end.z) { return Err(lang::tr("client.build_editor.squares_behind_stretch_go_beyond")); }
                for n in 1..=distance {
                    let p = start + n * normal;
                    if let Some(other) = self.voxels.get(&p).or_else(|| self.layout.portal_fill.get(&p)) {
                        if other.structure != id { return Err(lang::tr("client.build_editor.stretches_through_other_components")); }
                        continue;
                    }
                    self.voxels.insert(p, before.voxels[&start].clone());
                    changed += 1;
                }
            }
        } else {
            let mut removed = HashSet::new();
            for &start in &face.cells {
                for n in 0..-distance {
                    let p = start - n * normal;
                    if !terrain.in_bounds(p.x, p.y, p.z) { break; }
                    if self.voxels.get(&p).or_else(|| self.layout.portal_fill.get(&p)).is_some_and(|v| v.structure == id) {
                        removed.insert(p);
                    }
                }
            }
            self.detach_cut_fixtures(&removed, &assets.resources)?;
            for p in removed {
                if self.voxels.remove(&p).is_some() { changed += 1; }
            }
        }
        if changed == 0 { return Err(lang::tr("client.build_editor.changeable_squares_range")); }
        if distance > 0 { self.join_blocks(id, kind); }
        self.regroup_blocks(id, kind);
        self.reflow_preview(before, cache, assets, terrain)?;
        check_geometry(&self.voxels, &self.fixtures, terrain, &assets.resources)?;
        self.select_part(None);
        if self.voxels.is_empty() {
            self.base_ground_y = None;
            self.floor_offset = 0;
        }
        let lost = before.fixtures.len() - self.fixtures.len();
        let action = if distance > 0 { lang::tr("client.build_editor.zoomed_out_diamonds") } else { lang::tr("client.build_editor.declined_diamonds") };
        self.feedback = Some(if lost == 0 { lang::trf("client.build_editor.gol_revoked", &[format_args!("{action}"), format_args!("{changed}")]) }
            else { lang::trf("client.build_editor.grids_also_removed_spare_parts", &[format_args!("{action}"), format_args!("{changed}"), format_args!("{lost}")]) });
        Ok(action)
    }

    //先恢复被削去位置的洞口，保留切口外的墙格。失去背板或底面的配件也随本次编辑移除。
    fn detach_cut_fixtures(&mut self, removed: &HashSet<IVec3>, catalog: &ResourceCatalog) -> Result<(), &'static str> {
        for index in (0..self.fixtures.len()).rev() {
            let f = &self.fixtures[index];
            let spec = catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref())
                .ok_or(lang::tr("client.build_editor.lack_positioning_data_accessories"))?;
            let touches = |d: IVec3| removed.contains(&(f.local_pos + d));
            let affected = if f.wall_mounted && spec.portal_cut.is_some() {
                spec.fixture_cells(f.rotation_deg).any(touches)
            } else {
                spec.fixture_support(f.rotation_deg, f.support_normal()).any(touches)
            };
            if affected { self.detach_fixture(index, catalog)?; }
        }
        Ok(())
    }

    //孔洞背后的原墙参与连通性计算。按最低格稳定分配编号，切开的各段随后能独立移动。
    pub(super) fn regroup_blocks(&mut self, id: u32, kind: BlockKind) {
        let mut remaining: HashSet<_> = self.voxels.iter().chain(self.layout.portal_fill.iter())
            .filter_map(|(&p, v)| (v.structure == id).then_some(p)).collect();
        let mut starts: Vec<_> = remaining.iter().copied().collect();
        starts.sort_unstable_by_key(|p| (p.y, p.z, p.x));
        let mut next = self.next_structure();
        let mut owner = id;
        let mut pending = Vec::new();
        for start in starts {
            if !remaining.remove(&start) { continue; }
            pending.push(start);
            while let Some(p) = pending.pop() {
                let v = self.voxels.get_mut(&p).or_else(|| self.layout.portal_fill.get_mut(&p)).unwrap();
                v.structure = owner;
                (v.kind, v.wall) = kind.voxel(p.y == start.y);
                for dir in NEIGHBORS {
                    let q = p + dir;
                    if remaining.remove(&q) { pending.push(q); }
                }
            }
            owner = next;
            next += 1;
        }
    }
}
