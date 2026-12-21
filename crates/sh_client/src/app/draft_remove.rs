use std::collections::HashSet;

use glam::IVec3;
use sh_assets::AssetDatabase;

use crate::build_editor::BuildingDraft;
use crate::map_marks::{MapMarks, MarkFace};
use super::{RunningState, SfxKind};

//门窗与家具独立移除，命中房间外墙时以所属房间为单位。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Removal {
    Fixture(usize),
    Part(u32),
}

//同一张图上移动光标时，只要命中的构件、楼层和支撑条件没变就能复用试删结果。
#[derive(Clone, Copy, PartialEq, Eq)]
struct Selection {
    target: Removal,
    shift: bool,
    revision: u64,
    terrain: u64,
    site: Option<u32>,
    floor: i32,
    hide_roof: bool,
}

//预览和松开鼠标时共用一次编辑结果，提交前不改动草图与撤销栈。
pub(super) struct RemovalPreview {
    selection: Selection,
    floor_brush: String,
    result: Result<BuildingDraft, &'static str>,
    faces: Vec<MarkFace>,
}

//共墙重建后仍然存在的格子不变红。悬空而连带移除的配件使用各自的旋转碰撞盒。
fn removed_faces(before: &BuildingDraft, after: &BuildingDraft, assets: &AssetDatabase) -> Vec<MarkFace> {
    let ceiling = before.ceiling();
    let mut cells = HashSet::new();
    for (&p, voxel) in &before.voxels {
        if !after.voxels.contains_key(&p) && before.visible_voxel(p, voxel, ceiling) {
            cells.insert(p);
        }
    }
    let retained: HashSet<_> = after.fixtures.iter()
        .map(|f| (f.local_pos, f.rotation_deg, f.uri.as_str())).collect();
    for f in &before.fixtures {
        if !before.visible_fixture(f, ceiling) || retained.contains(&(f.local_pos, f.rotation_deg, f.uri.as_str())) { continue; }
        if let Some(spec) = assets.resources.find(&f.uri).and_then(|id| assets.resources.get(id).meta.furniture.as_ref()) {
            cells.extend(spec.fixture_cells(f.rotation_deg).map(|d| f.local_pos + d).filter(|p| p.y < ceiling));
        }
    }
    MapMarks::removal_faces(&cells)
}

impl RunningState {
    //配件被墙挡住时由最近的可见草图格接收点击。
    pub(super) fn removal_target(&self) -> Option<(IVec3, Removal)> {
        let ray = self.cursor_ray()?;
        let draft = &self.ui_state.active_draft;
        match self.pick_draft(ray)? {
            super::draft_drag::DraftHit::Fixture(i) => Some((draft.fixtures[i].local_pos, Removal::Fixture(i))),
            super::draft_drag::DraftHit::Voxel(hit) => Some((hit.cell, Removal::Part(draft.voxels[&hit.cell].structure))),
        }
    }

    //使用真正的移除逻辑试算支撑、墙体回填和配件去留。
    fn prepare_removal(&mut self, assets: &AssetDatabase) -> Option<IVec3> {
        let (p, target) = self.removal_target()?;
        let draft = &self.ui_state.active_draft;
        let floor = &self.ui_state.custom_build.floor_brush;
        let selection = Selection {
            target, shift: super::held(&self.keys_down, super::Hold::MultiSelect), revision: draft.revision,
            terrain: self.world.terrain.nav_revision, site: self.ui_state.site_edit.as_ref().map(|s| s.id),
            floor: draft.floor_offset, hide_roof: draft.hide_roof,
        };
        if self.removal_preview.as_ref().is_some_and(|prev| prev.selection == selection && prev.floor_brush == *floor) {
            return Some(p);
        }
        let mut next = draft.preview_copy();
        let result = match target {
            Removal::Fixture(i) => {
                next.select_fixture(i, false);
                next.remove_selected_fixtures(&assets.resources)
            }
            Removal::Part(root) => next.remove_parts(root, selection.shift, &self.world.terrain,
                floor, assets, &mut self.brush_cache),
        };
        let faces = if result.is_ok() { removed_faces(draft, &next, assets) } else { Vec::new() };
        self.removal_preview = Some(RemovalPreview {
            selection, floor_brush: floor.clone(), result: result.map(|()| next), faces,
        });
        Some(p)
    }

    //无法完成操作时只标出命中位置，避免预告将会保留的构件。
    pub(super) fn preview_removal(&mut self, marks: &mut MapMarks, assets: &AssetDatabase) {
        if !self.pointer_in_world() { return; }
        let Some(p) = self.prepare_removal(assets) else { return };
        let preview = self.removal_preview.as_ref().unwrap();
        if preview.result.is_err() { marks.construction_issue(p); }
        else { marks.visible.extend_from_slice(&preview.faces); }
    }

    //松开时重新确认命中目标，整次操作只追加一步撤销。
    pub(super) fn finish_removal(&mut self, assets: &AssetDatabase) {
        self.clear_marquee();
        if self.prepare_removal(assets).is_none() { return; }
        match self.removal_preview.take().unwrap().result {
            Ok(next) => {
                self.ui_state.active_draft.accept_preview(next);
                self.audio.play_ui(SfxKind::BuildErase);
            }
            Err(reason) => {
                self.ui_state.active_draft.feedback = Some(reason.into());
                self.audio.play_ui(SfxKind::BuildError);
            }
        }
    }
}
