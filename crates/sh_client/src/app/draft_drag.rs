use std::time::{Duration, Instant};
use glam::{IVec2, IVec3, Vec2, Vec3};
use sh_assets::AssetDatabase;

use crate::build_editor::handles::{Handle, Operation};
use super::{RunningState, SfxKind, ToolMode, draft_arrows, draft_tools};

//同一条射线只返回最近的可见配件或草图格，供光标、选中和移除共用。
#[derive(Clone, Copy)]
pub(super) enum DraftHit {
    Fixture(usize),
    Voxel(sh_sim::VoxelRayHit),
}

//从按下到松开只保留最近一次有效位置的草图，拖回原位或取消时恢复原件。
pub(super) struct Drag {
    handle: Option<Handle>,
    fixture: Option<usize>,
    fixture_target: Option<(IVec3, IVec3)>,
    block_start: Option<(IVec3, IVec3)>,
    tool: ToolMode,
    revision: u64,
    last: Option<(IVec3, bool)>,
    sound: SfxKind,
    deselect_on_click: bool,
    pub waiting_for_end: bool,
    pub error: Option<&'static str>,
}

impl Drag {
    //绘制新构件时沿用框选量尺的格子，尚未选择任何手柄。
    pub fn drawing(tool: ToolMode, revision: u64) -> Self {
        Self {
            handle: None, tool, revision, last: None,
            fixture: None, fixture_target: None, block_start: None, deselect_on_click: false,
            error: None, sound: SfxKind::BuildDrag, waiting_for_end: false,
        }
    }
}

impl RunningState {
    //使用当前相机重新计算箭头位置。输入和渲染共享同一个拾取范围。
    pub(super) fn draft_handles(&self, assets: &AssetDatabase) -> (Vec<Handle>, Option<usize>) {
        if self.tool != ToolMode::Select || !self.ui_state.editing_draft(self.tool, self.selected) {
            return (Vec::new(), None);
        }
        let draft = self.ui_state.draft_preview.as_ref().unwrap_or(&self.ui_state.active_draft);
        if let Some(drag) = &self.draft_drag {
            if drag.block_start.is_some() { return (Vec::new(), None); }
            if let Some(mut h) = drag.handle && h.op == Operation::Extrude {
                if let Some((delta, _)) = drag.last { h.center += delta.as_vec3(); }
                return (vec![h], Some(0));
            }
        }
        let moving = self.draft_drag.as_ref().and_then(|drag| drag.handle)
            .is_some_and(|h| matches!(h.op, Operation::Move | Operation::Lift));
        let handles = draft.handles(assets, moving || super::held(&self.keys_down, super::Hold::MultiSelect));
        let size = &self.renderer.config;
        let screen = Vec2::new(size.width as f32, size.height as f32);
        //俯视时新出现的金色箭头可能正好挡住第二击，优先让原方块接收双击。
        let hover = self.cursor_pixels().filter(|_| self.pointer_in_world()).and_then(|mouse| {
            let i = draft_arrows::pick(&handles, self.camera.view_proj(), screen, mouse)?;
            let double = handles[i].op == Operation::Extrude && self.last_draft_click.is_some_and(|(time, _, _, last)|
                time.elapsed() <= Duration::from_millis(360) && last.distance(mouse) <= 6.0);
            (!double).then_some(i)
        });
        (handles, hover)
    }

    //按每个碰撞盒的进入距离选择最近的可见配件。墙后和当前楼层以上的物件不拦截。
    pub(super) fn pick_draft(&self, (origin, dir): (Vec3, Vec3)) -> Option<DraftHit> {
        let draft = &self.ui_state.active_draft;
        let limit = self.draft_ray_limit();
        let surface = draft_tools::surface_hit(draft, origin, dir, limit);
        let mut near = surface.map_or(limit, |hit| hit.distance);
        let mut selected = surface.map(DraftHit::Voxel);
        if draft.fixtures.is_empty() { return selected; }
        let ceiling = draft.ceiling();
        for (i, f) in draft.fixtures.iter().enumerate() {
            if !draft.visible_fixture(f, ceiling) { continue; }
            let Some(spec) = self.world.resources.find(&f.uri)
                .and_then(|id| self.world.resources.get(id).meta.furniture.as_ref()) else { continue };
            for (lo, hi) in spec.rotated_regions(f.rotation_deg) {
                if let Some(dist) = super::picking::ray_box_hit(origin, dir,
                    (f.local_pos + lo).as_vec3(), (f.local_pos + hi).as_vec3())
                    && dist < near
                {
                    near = dist;
                    selected = Some(DraftHit::Fixture(i));
                }
            }
        }
        selected
    }

    //箭头优先于配件和墙面。双击墙面选整圈，按住多选键可跨层增减选区。
    pub(super) fn begin_draft_drag(&mut self, assets: &AssetDatabase, mouse: Vec2, ray: (Vec3, Vec3)) -> bool {
        let (handles, hover) = self.draft_handles(assets);
        let target = if hover.is_none() { self.pick_draft(ray) } else { None };
        if let Some(DraftHit::Fixture(i)) = target {
            let draft = &mut self.ui_state.active_draft;
            let add = super::held(&self.keys_down, super::Hold::MultiSelect);
            let selected = draft.selected_fixtures.contains(&i);
            let deselect_on_click = selected && !add;
            if !deselect_on_click {
                draft.select_fixture(i, add);
                self.ui_state.custom_build.selection_materials(draft, assets);
            }
            draft.feedback = draft.selection_hint();
            self.selected = None;
            self.last_draft_click = None;
            self.audio.play_ui(SfxKind::BuildSelect);
            if selected && add { return true; }
            self.drag_start_cell = Some(draft.fixtures[i].local_pos);
            self.drag_start_cursor = mouse;
            self.draft_drag = Some(Drag { fixture: Some(i), deselect_on_click, ..Drag::drawing(self.tool, draft.revision) });
            return true;
        }
        let draft = &mut self.ui_state.active_draft;
        let mut block_start = None;
        let mut deselect_on_click = false;
        let mut removed = false;
        let handle = if let Some(i) = hover {
            self.last_draft_click = None;
            handles[i]
        } else {
            let Some(DraftHit::Voxel(hit)) = target else {
                self.last_draft_click = None;
                return false;
            };
            let wall = draft.wall_index(hit.cell, hit.normal);
            let block = wall.is_none() && draft.is_block_cell(hit.cell);
            let double = self.last_draft_click.take().is_some_and(|(time, p, normal, last)| {
                (wall.is_some() || block) && normal == hit.normal && time.elapsed() <= Duration::from_millis(360)
                    && p == hit.cell && last.distance(mouse) <= 6.0
            });
            if (wall.is_some() || block) && !double { self.last_draft_click = Some((Instant::now(), hit.cell, hit.normal, mouse)); }
            if block { block_start = Some((hit.cell, hit.normal)); }
            let add = super::held(&self.keys_down, super::Hold::MultiSelect);
            let selected = !double && draft.part_selected_at(hit.cell, wall);
            //按住已选构件可以直接拖动整组，只有原地松手才取消选择。
            deselect_on_click = selected && !add;
            removed = selected && add;
            if !deselect_on_click {
                if block { draft.select_block(hit.cell, hit.normal, double, add); }
                else { draft.select_voxel(hit.cell, hit.normal, wall, double, add); }
                self.ui_state.custom_build.selection_materials(draft, assets);
            }
            draft.feedback = draft.selection_hint();
            Handle { op: Operation::Direct(hit.cell), center: hit.cell.as_vec3() + Vec3::splat(0.5), axis: IVec3::ZERO }
        };
        self.selected = None;
        self.audio.play_ui(SfxKind::BuildSelect);
        if removed || draft.selected_structure.is_none() { return true; }
        let cell = handle.center.floor().as_ivec3();
        self.drag_start_cell = Some(cell);
        self.drag_start_cursor = mouse;
        self.drag_start_normal = handle.axis;
        self.drag_current_xz = Some(IVec2::new(cell.x, cell.z));
        self.draft_drag = Some(Drag {
            handle: Some(handle), block_start, deselect_on_click, ..Drag::drawing(self.tool, draft.revision)
        });
        true
    }

    //沿箭头轴穿过锚点建立面对相机的拖动平面，避免俯仰角和缩放改变每格的步长。
    fn handle_delta(&self, handle: Handle) -> Option<IVec3> {
        let mouse = self.cursor_pixels()?;
        if mouse.distance(self.drag_start_cursor) < self.drag_threshold() { return Some(IVec3::ZERO); }
        let size = &self.renderer.config;
        let screen = Vec2::new(size.width as f32, size.height as f32);
        let (origin, ray) = self.camera.screen_ray(self.drag_start_cursor, screen);
        let axis = handle.axis.as_vec3();
        let normal = if axis == Vec3::ZERO { Vec3::Y } else { ray - axis * axis.dot(ray) };
        let point = |(o, d): (Vec3, Vec3)| {
            let t = (handle.center - o).dot(normal) / d.dot(normal);
            (0.0..=self.camera.far).contains(&t).then_some(o + d * t)
        };
        let diff = point(self.camera.screen_ray(mouse, screen))? - point((origin, ray))?;
        let shift = if axis == Vec3::ZERO { diff.with_y(0.0) } else { axis * diff.dot(axis) };
        Some(shift.round().as_ivec3())
    }

    //根据鼠标现在命中的表面算朝向，只在跨格或换面时重算配件和原墙洞。
    fn preview_fixture_drag(&mut self, index: usize) {
        let draft = &self.ui_state.active_draft;
        let hit = if self.pointer_in_world() && self.cursor_pixels()
            .is_some_and(|pos| pos.distance(self.drag_start_cursor) >= self.drag_threshold())
            && let Some((origin, dir)) = self.cursor_ray()
        {
            let f = &draft.fixtures[index];
            let opening = self.world.resources.find(&f.uri)
                .and_then(|id| self.world.resources.get(id).meta.furniture.as_ref())
                .filter(|s| f.wall_mounted && s.portal_cut.is_some())
                .map(|s| {
                    let (lo, hi) = s.fixture_bounds(f.rotation_deg);
                    (f.local_pos + lo, f.local_pos + hi)
                });
            self.fixture_surface(origin, dir, opening, &f.uri)
        } else { None };
        let drag = self.draft_drag.as_mut().unwrap();
        let key = hit.as_ref().map(|h| (h.cell, h.normal));
        if key == drag.fixture_target { return; }
        drag.fixture_target = key;
        drag.error = None;
        if self.ui_state.draft_preview.take().is_some() { self.ui_state.active_draft.mesh_dirty = true; }
        let Some(hit) = hit else { return };
        drag.deselect_on_click = false;
        let mut pending = self.ui_state.active_draft.preview_copy();
        let replacing = self.ui_state.site_edit.as_ref().map(|edit| edit.id);
        match pending.move_fixture(index, hit, &self.world, replacing) {
            Ok(Some(portal)) => {
                drag.sound = if portal { SfxKind::BuildWindow } else { SfxKind::BuildDecor };
                self.ui_state.draft_preview = Some(pending);
            }
            Ok(None) => {}
            Err(reason) => drag.error = Some(reason),
        }
    }

    //超过五像素阈值才框选，移出起始平面时保留最后一次有效范围。
    fn preview_block_rect(&mut self, start: IVec3, normal: IVec3, assets: &AssetDatabase) {
        if !self.pointer_in_world() || !self.cursor_pixels().is_some_and(|p| p.distance(self.drag_start_cursor) > 5.0) { return; }
        let Some((origin, dir)) = self.cursor_ray() else { return };
        let draft = &self.ui_state.active_draft;
        let Some(hit) = draft_tools::surface_hit(draft, origin, dir, self.draft_ray_limit()) else { return };
        let drag = self.draft_drag.as_mut().unwrap();
        if hit.normal != normal || (hit.cell - start).dot(normal) != 0
            || draft.voxels[&hit.cell].structure != draft.voxels[&start].structure
            || drag.last == Some((hit.cell, false)) { return; }
        self.last_draft_click = None;
        drag.last = Some((hit.cell, false));
        drag.deselect_on_click = false;
        let draft = &mut self.ui_state.active_draft;
        draft.select_block_rect(start, hit.cell, normal);
        self.ui_state.custom_build.selection_materials(draft, assets);
    }

    //只在跨格或改变 Shift 状态时重新生成预览。越界或冲突时显示原因，不提交部分结果。
    pub(super) fn preview_drag(&mut self, assets: &AssetDatabase) {
        let Some(drag) = &self.draft_drag else { return };
        if self.tool != drag.tool || !self.ui_state.show_build_panel
            || drag.revision != self.ui_state.active_draft.revision
        {
            self.clear_marquee();
            return;
        }
        if self.ui_state.active_draft.mixed_fixture_selection() { return; }
        if let Some((start, normal)) = drag.block_start {
            return self.preview_block_rect(start, normal, assets);
        }
        if let Some(i) = drag.fixture { return self.preview_fixture_drag(i); }
        let shift = super::held(&self.keys_down, super::Hold::MultiSelect);
        let area = if drag.handle.is_none() { self.active_area() } else { None };
        let point = if !self.pointer_in_world() { None }
            else if let Some(h) = drag.handle { self.handle_delta(h).filter(|d| *d != IVec3::ZERO) }
            else { area.map(|a| IVec3::new(a.end.x, a.min.y, a.end.y)) };
        let drag = self.draft_drag.as_mut().unwrap();
        let key = point.map(|p| (p, shift && drag.handle.is_some()));
        if drag.last == key { return; }
        if drag.handle.is_none() && drag.last.is_some() && key.is_some() {
            self.audio.play_ui(SfxKind::BuildDrag);
        }
        drag.last = key;
        drag.error = None;
        if self.ui_state.draft_preview.take().is_some() { self.ui_state.active_draft.mesh_dirty = true; }
        let Some(delta) = point else { return };
        drag.deselect_on_click = false;
        if matches!(self.tool, ToolMode::BuildCustomRoom | ToolMode::BuildRoof)
            && area.is_some_and(|a| a.min.x == a.max.x || a.min.z == a.max.z) { return; }
        self.last_draft_click = None;
        let t = &self.world.terrain;
        let mut pending = self.ui_state.active_draft.preview_copy();
        let result = if let Some(h) = drag.handle {
            pending.manipulate(&self.ui_state.active_draft, h, delta, shift, t, assets, &mut self.brush_cache).map(|_| SfxKind::BuildDrag)
        } else {
            let kingdom = self.ui_state.custom_build.material_kingdom_synced.unwrap_or(self.world.kingdom);
            let door = &crate::ui_build::CustomBuildConfig::style(kingdom, assets).door;
            super::draft_stroke::stroke(&mut pending, &self.ui_state.active_draft, self.tool, area.unwrap(), &self.ui_state.custom_build,
                door, t, assets, &mut self.brush_cache)
        };
        match result {
            Ok(sound) => {
                drag.sound = sound;
                self.ui_state.draft_preview = Some(pending);
            }
            Err(reason) => drag.error = Some(reason),
        }
    }

    //按松开事件的实际位置再取一次格子，快速甩动也不会提交上一帧的位置。
    pub(super) fn finish_draft_drag(&mut self, assets: &AssetDatabase) {
        self.preview_drag(assets);
        //房间、独立墙和屋顶允许先点起点，再点终点。按下就拖则松手即完成。
        if matches!(self.tool, ToolMode::BuildCustomRoom | ToolMode::BuildCustomWall | ToolMode::BuildRoof)
            && self.pointer_in_world()
            && let Some(start) = self.drag_start_cell
            && self.drag_current_xz == Some(IVec2::new(start.x, start.z))
            && let Some(drag) = &mut self.draft_drag && !drag.waiting_for_end
        {
            drag.waiting_for_end = true;
            return;
        }
        let Some(drag) = self.draft_drag.take() else { return };
        if let Some(pending) = self.ui_state.draft_preview.take() {
            self.ui_state.active_draft.accept_preview(pending);
            self.audio.play_ui(drag.sound);
        } else if let Some(reason) = drag.error {
            self.ui_state.active_draft.feedback = Some(reason.into());
            self.audio.play_ui(SfxKind::BuildError);
        } else if drag.deselect_on_click && self.pointer_in_world()
            && self.cursor_pixels().is_some_and(|p| p.distance(self.drag_start_cursor) < self.drag_threshold())
        {
            self.ui_state.active_draft.select_part(None);
            self.ui_state.active_draft.feedback = None;
            self.ui_state.custom_build.close_drawer(crate::ui_build::BuildDrawer::Materials);
        }
        self.clear_marquee();
    }
}
