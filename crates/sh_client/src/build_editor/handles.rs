use sh_assets::i18n as lang;
use glam::{IVec2, IVec3, Vec3};
use sh_assets::{AssetDatabase, building_template::BrushCache};

use super::BuildingDraft;

//箭头类型既决定使用的模型，也决定拖动时锁定的轴。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Direct(IVec3),
    Move,
    Lift,
    Push,
    Extrude,
    Height,
    Offset,
    Stretch,
}

//操作锚点使用世界坐标，方向为零表示在水平面内移动。
#[derive(Clone, Copy, Debug)]
pub struct Handle {
    pub op: Operation,
    pub center: Vec3,
    pub axis: IVec3,
}

impl BuildingDraft {
    //按墙段或构件包围盒摆放箭头，墙高箭头相对中点向右三格、向上一格。
    pub fn handles(&self, assets: &AssetDatabase, shift: bool) -> Vec<Handle> {
        use Operation::*;
        let mut result = Vec::new();
        if self.selected_structure.is_none() || self.mixed_wall_selection() || self.mixed_fixture_selection() { return result; }
        if !shift && let Some(face) = self.single_block_face() {
            let (min, max) = face.cells.iter().fold((IVec3::MAX, IVec3::MIN),
                |(a, b), &p| (a.min(p), b.max(p)));
            let axis = face.normal;
            let middle = min + (max - min + IVec3::ONE) / 2;
            let edge = if axis.element_sum() > 0 { max } else { min };
            let cell = middle + axis * ((edge - middle).dot(axis) + 1);
            result.push(Handle { op: Extrude, center: cell.as_vec3() + Vec3::splat(0.5), axis });
            return result;
        }
        let mut min = IVec3::MAX;
        let mut max = IVec3::MIN;
        if self.selected_walls.is_empty() {
            for (&p, _) in self.voxels.iter().filter(|(_, v)| self.whole_parts().any(|id| id == v.structure)) {
                min = min.min(p);
                max = max.max(p);
            }
        } else {
            for &i in &self.selected_walls {
                let wall = &self.layout.walls[i];
                min = min.min(wall.a);
                max = max.max(wall.b + IVec3::Y * (wall.height - 1));
            }
        }
        if min.x > max.x { return result; }
        let mid = (min + max + IVec3::ONE) / 2;
        let center = mid.as_vec3() + Vec3::splat(0.5);
        let top = center.with_y(max.y as f32 + 1.5);
        let high = top + Vec3::new(3.0, 1.0, 0.0);
        let side = |axis: IVec3| center + axis.as_vec3() * (1.0 +
            if axis.element_sum() > 0 { (max - mid).dot(axis) } else { (min - mid).dot(axis) } as f32);
        let mut add = |op, center, axis| result.push(Handle { op, center, axis });
        if !self.selected_walls.is_empty() {
            add(Height, high, IVec3::Y);
            if let Some(w) = self.single_wall() {
                if w.free {
                    add(Move, top, IVec3::ZERO);
                    for dir in [w.step(), -w.step()] { add(Stretch, side(dir), dir); }
                } else {
                    add(Push, side(w.normal), w.normal);
                }
            }
        } else if self.selected_stairs().is_some() {
            add(Move, top, IVec3::ZERO);
            add(Height, high, IVec3::Y);
            for dir in [IVec3::X, -IVec3::X, IVec3::Z, -IVec3::Z] { add(Stretch, side(dir), dir); }
        } else if let Some((cfg, tile, _)) = self.selected_roof() {
            add(Move, top, IVec3::ZERO);
            if !assets.brushes.is_flat_roof(&tile)
                && (cfg.slope_front || cfg.slope_back || cfg.slope_left || cfg.slope_right)
            {
                add(Height, high, IVec3::Y);
                if cfg.drop_walls { add(Offset, top + Vec3::Y * 0.45, IVec3::Y); }
            }
            for dir in [IVec3::X, -IVec3::X, IVec3::Z, -IVec3::Z] { add(Stretch, side(dir), dir); }
        } else {
            add(Move, top, IVec3::ZERO);
            add(Lift, top + Vec3::Y * 1.35, IVec3::Y);
        }
        result
    }

    //从同一个起始草图计算当前光标对应的变形，不把上一次预览累计到本次。
    pub fn manipulate(&mut self, before: &BuildingDraft, handle: Handle, delta: IVec3, shift: bool, terrain: &sh_sim::VoxelWorld,
                      assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        use Operation::*;
        let id = self.selected_structure.ok_or(lang::tr("client.build_editor.please_select_structure_edit"))?;
        let status = match handle.op {
            Direct(hit) => self.drag_structure(hit, delta, shift, terrain, assets, cache)?,
            Extrude => self.extrude_blocks(before, delta, terrain, assets, cache)?,
            Move | Lift => self.move_part(id, shift, delta, terrain, assets, cache)?,
            Push => self.push_wall(self.selected_walls[0], delta, shift, terrain, assets, cache)?,
            Height | Stretch if self.selected_stairs().is_some() => {
                self.resize_stairs(handle.axis, delta, terrain, assets, cache)?;
                lang::tr("client.build_editor.stairs_have_adjusted")
            }
            Height | Offset if self.selected_roof().is_some() => {
                let (cfg, _, max) = self.selected_roof().unwrap();
                let mut cfg = cfg.clone();
                if handle.op == Offset {
                    cfg.y_offset = (cfg.y_offset + delta.y).max(0);
                } else {
                    cfg.max_height = (cfg.max_height + delta.y).clamp(0, max);
                }
                cfg.normalize();
                self.change_roof(cfg, terrain, assets, cache)?;
                lang::tr("client.build_editor.roof_adjusted")
            }
            Height => {
                self.change_wall_height(delta.y, terrain, assets, cache)?;
                lang::tr("client.build_editor.wall_adjusted")
            }
            Stretch if self.selected_roof().is_some() => {
                self.stretch_roof(id, handle.axis, delta, terrain, assets, cache)?;
                lang::tr("client.build_editor.roof_boundary_adjusted")
            }
            Stretch => {
                let i = self.selected_walls[0];
                let mut next = self.snapshot();
                let wall = &mut next.layout.walls[i];
                if handle.axis.element_sum() < 0 { wall.a += delta; } else { wall.b += delta; }
                if wall.length() < 1 { return Err(lang::tr("client.build_editor.stand_alone_wall_needs_two")); }
                let y = wall.a.y;
                self.rebuild_walls(&mut next, y, None, assets, cache)?;
                self.finish_part_edit(next, id, terrain, assets, cache)?;
                self.selected_walls.push(i);
                self.merge_free_wall(assets, cache);
                lang::tr("client.build_editor.length_wall_adjusted")
            }
            Offset => return Err(lang::tr("client.build_editor.selected_structure_slope_height")),
        };
        if self.feedback.is_none() { self.feedback = Some(status.into()); }
        Ok(())
    }

    //移动屋面外边缘，同时平移该侧山墙的颜色和窗口，保持原有天窗与瓦片的平面位置。
    fn stretch_roof(&mut self, id: u32, dir: IVec3, delta: IVec3, terrain: &sh_sim::VoxelWorld,
                    assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        let mut next = self.snapshot();
        let r = next.roofs.iter_mut().find(|r| r.structure == id).unwrap();
        let (mut a, mut b) = r.cells.iter().fold((IVec2::MAX, IVec2::MIN), |(a, b), &p| (a.min(p), b.max(p)));
        let shift = IVec2::new(delta.x, delta.z);
        let n = IVec2::new(dir.x, dir.z);
        let edge = a.dot(n).max(b.dot(n));
        if dir.element_sum() > 0 { b += shift; } else { a += shift; }
        if (b - a).min_element() < 1 { return Err(lang::tr("client.build_editor.roof_needs_kept_wide_deep")); }
        if a.min_element() < 0 || b.x >= terrain.size_x() || b.y >= terrain.size_z() { return Err(lang::tr("client.build_editor.s_coming_out_map")); }
        let follows = |p: IVec3| p.dot(dir) == edge;
        self.slide_gable(&mut next.fixtures, &mut next.layout.portal_fill, id, follows, delta)?;
        r.wall_edits = r.wall_edits.drain().map(|(p, v)| (if follows(p) { p + delta } else { p }, v)).collect();
        //外拉时只延伸贴着选中边的部分，内推时裁掉越界格，保留凹角和天井。
        let distance = shift.dot(n);
        if distance > 0 {
            for &p in self.roofs.iter().find(|roof| roof.structure == id).unwrap().cells.iter()
                .filter(|p| p.dot(n) == edge)
            {
                for step in 1..=distance { r.cells.insert(p + n * step); }
            }
        } else {
            r.cells.retain(|p| p.dot(n) <= edge + distance);
        }
        if r.cfg.slope_left || r.cfg.slope_right { r.cfg.max_height = r.cfg.max_height.min((b.x - a.x + 2) / 2 + 1); }
        if r.cfg.slope_front || r.cfg.slope_back { r.cfg.max_height = r.cfg.max_height.min((b.y - a.y + 2) / 2 + 1); }
        self.finish_roof(next, id, terrain, assets, cache)
    }
}
