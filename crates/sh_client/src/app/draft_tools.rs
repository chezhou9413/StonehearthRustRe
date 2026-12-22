use sh_assets::i18n as lang;
use glam::{IVec2, IVec3, Vec2, Vec3};
use sh_assets::AssetDatabase;
use sh_sim::VoxelRayHit;

use super::{RunningState, SfxKind, ToolMode};
use crate::build_editor::{BuildingDraft, apply_paint_stroke};
use crate::map_marks::{MapMarks, Paint};

//按射线穿过网格面的先后次序拾取，保留命中面用于墙体和楼板开孔。
pub(super) fn surface_hit(draft: &BuildingDraft, origin: Vec3, dir: Vec3, far: f32) -> Option<VoxelRayHit> {
    hit_with_opening(draft, origin, dir, far, None, &[])
}

//移动门窗期间把原洞口纳入墙面拾取，不改动正在编辑的草图。
fn hit_with_opening(draft: &BuildingDraft, origin: Vec3, dir: Vec3, far: f32,
    opening: Option<(IVec3, IVec3)>, windows: &[sh_assets::vanilla::fixtures::WindowFrame]) -> Option<VoxelRayHit> {
    if draft.voxels.is_empty() && opening.is_none() && windows.is_empty() { return None; }
    let mut cell = origin.floor().as_ivec3();
    let step = dir.signum().as_ivec3();
    let mut next = Vec3::splat(f32::INFINITY);
    for axis in 0..3 {
        if dir[axis] != 0.0 {
            let edge = cell[axis] + i32::from(step[axis] > 0);
            next[axis] = (edge as f32 - origin[axis]) / dir[axis];
        }
    }
    let ceiling = draft.ceiling();
    let stride = dir.abs().recip();
    loop {
        let axis = if next.x <= next.y && next.x <= next.z { 0 } else if next.y <= next.z { 1 } else { 2 };
        let distance = next[axis];
        if distance > far { return None; }
        cell[axis] += step[axis];
        next[axis] += stride[axis];
        if draft.voxels.get(&cell).is_some_and(|v| draft.visible_voxel(cell, v, ceiling))
            || opening.is_some_and(|(lo, hi)| cell.cmpge(lo).all() && cell.cmplt(hi).all())
            || windows.iter().any(|w| w.contains(cell))
        {
            let mut normal = IVec3::ZERO;
            normal[axis] = -step[axis];
            return Some(VoxelRayHit { cell, normal, distance });
        }
    }
}

impl RunningState {
    //指针操作一次提交整个选区，放置工具只更新预览方向。
    pub(super) fn rotate_building(&mut self, step: i32, assets: &AssetDatabase) {
        if self.tool == ToolMode::Select {
            self.clear_marquee();
            self.last_draft_click = None;
            let replacing = self.ui_state.site_edit.as_ref().map(|edit| edit.id);
            let draft = &mut self.ui_state.active_draft;
            if let Err(reason) = draft.rotate_selection(step, &self.world, replacing, assets, &mut self.brush_cache) {
                draft.feedback = Some(reason.into());
                self.audio.play_ui(SfxKind::BuildError);
                return;
            }
            self.ui_state.custom_build.selection_materials(draft, assets);
        } else if self.tool == ToolMode::BuildStairs {
            let facing = &mut self.ui_state.active_draft.stairs_facing;
            *facing = sh_assets::building_template::GridTransform::new(step, IVec3::ZERO).direction(*facing);
        } else {
            let uri = match self.tool {
                ToolMode::PlaceTemplate | ToolMode::PlaceCampBanner | ToolMode::MoveCampProp(_) => None,
                ToolMode::BuildPortal => Some(&self.ui_state.active_draft.portal_uri),
                _ => self.ui_state.selected_furniture_uri.as_ref(),
            };
            if let Some(spec) = uri
                .and_then(|uri| self.world.resources.find(uri))
                .and_then(|id| self.world.resources.get(id).meta.furniture.as_ref())
                && spec.placeable_on_walls && !spec.placeable_on_ground && spec.door.is_none() { return; }
            let turns = &mut self.ui_state.placement_rot_steps;
            *turns = (*turns + step).rem_euclid(4);
        }
        self.audio.play_ui(SfxKind::BuildRotate);
    }

    //草图可与原有地表齐平，不能穿透当前视图里更近的地形或已建墙体。
    pub(super) fn draft_ray_limit(&self) -> f32 {
        self.hover_hit.map_or(self.camera.far, |hit| hit.distance + 0.001)
    }

    //吸管、分墙、开孔和涂刷共用光标下的可见方格。
    pub(super) fn draft_cell(&self, origin: Vec3, dir: Vec3) -> Option<IVec3> {
        surface_hit(&self.ui_state.active_draft, origin, dir, self.draft_ray_limit()).map(|hit| hit.cell)
    }

    //色板和吸管共用一次提交。选中构件时先完成改色，失败则回到原画刷所在的材质页。
    pub(super) fn choose_building_brush(&mut self, assets: &AssetDatabase, brush: String) {
        let build = &mut self.ui_state.custom_build;
        let tab = build.material_tab;
        let picked = self.tool == ToolMode::BuildEyedropper;
        if picked { self.tool = build.before_eyedropper; }
        let draft = &mut self.ui_state.active_draft;
        if self.tool == ToolMode::Select
            && let Err(reason) = draft.change_material(tab, &brush, &self.world.terrain, assets, &mut self.brush_cache)
        {
            build.select_material_tab(assets, tab);
            draft.feedback = Some(reason.into());
            self.audio.play_ui(SfxKind::BuildError);
            return;
        }
        build.set_brush_for_tab(tab, brush);
        build.mixed_brush = false;
        build.select_material_tab(assets, tab);
        if self.tool == ToolMode::Select && draft.block_cell_count() > 0 {
            draft.feedback = Some(lang::trf("client.app.already_square_colored_revoked_once", &[format_args!("{}", draft.block_cell_count())]));
        } else if self.tool == ToolMode::Select && draft.selection_count() > 1 && draft.feedback.is_none() {
            draft.feedback = Some(lang::trf("client.app.harmonized_s_good_material_revoked", &[format_args!("{}", draft.selection_count()), format_args!("{}", tab.label())]));
        } else if picked && draft.feedback.is_none() { draft.feedback = Some(lang::trf("client.app.already_draw_colours", &[format_args!("{}", tab.label())])); }
        self.audio.play_ui(SfxKind::BuildMaterial);
    }

    //优先拾取前方的蓝图，射线落到已有墙面或地面时按同一个表面计算支撑和朝向。
    pub(super) fn fixture_surface(&self, origin: Vec3, dir: Vec3, opening: Option<(IVec3, IVec3)>, uri: &str) -> Option<VoxelRayHit> {
        let draft = &self.ui_state.active_draft;
        let catalog = &self.world.resources;
        let mut surface = self.hover_hit.filter(|hit| self.world.terrain.fixture_support_at(hit.cell));
        let mut windows = Vec::new();
        if catalog.find(uri).and_then(|id| catalog.get(id).meta.furniture.as_ref()).is_some_and(|s| s.placeable_on_windows) {
            let ceiling = draft.ceiling();
            windows.extend(draft.fixtures.iter().filter(|f| draft.visible_fixture(f, ceiling))
                .filter_map(|f| f.window_frame(catalog)));
            surface = self.window_hit(origin, dir).or(surface);
        }
        let limit = surface.map_or(self.draft_ray_limit(), |h| h.distance.min(self.draft_ray_limit()));
        hit_with_opening(draft, origin, dir, limit, opening, &windows).or(surface)
    }

    //预览与点击使用同一个落点，开孔门窗只切除当前蓝图的墙格。
    pub(super) fn draft_fixture(&self) -> Result<sh_assets::building_template::BlueprintFixture, &'static str> {
        let (o, d) = self.cursor_ray().ok_or(lang::tr("client.app.please_point_structure_parts_placed"))?;
        let draft = &self.ui_state.active_draft;
        let uri = if self.tool == ToolMode::BuildPortal { draft.portal_uri.as_str() } else {
            self.ui_state.selected_furniture_uri.as_deref().ok_or(lang::tr("client.app.please_choose_accessories_first"))?
        };
        let hit = self.fixture_surface(o, d, None, uri).ok_or(lang::tr("client.app.please_point_ground_floor_wall"))?;
        draft.fixture_at(hit, uri, self.ui_state.placement_rot_steps * 90,
            &self.world, self.ui_state.site_edit.as_ref().map(|edit| edit.id))
    }


    //起笔后固定开孔平面。刷漆则持续收集光标实际经过的格子。
    pub(super) fn begin_draft_edit(&mut self, origin: Vec3, dir: Vec3) {
        self.clear_marquee();
        let Some(hit) = surface_hit(&self.ui_state.active_draft, origin, dir, self.draft_ray_limit()) else { return };
        self.drag_start_cell = Some(hit.cell);
        self.drag_start_cursor = self.cursor_pixels().unwrap();
        self.drag_start_normal = hit.normal;
        self.drag_current_xz = Some(IVec2::new(hit.cell.x, hit.cell.z));
        if self.tool == ToolMode::BuildPaint {
            self.add_paint_cell(hit.cell);
        } else {
            self.audio.play_ui(SfxKind::BuildSelect);
        }
    }

    //按鼠标事件补采笔迹，帧率偏低时也能沿可见表面连续涂刷。每个采样点单独拾取，避免刷穿凹角。
    pub(super) fn paint_to_cursor(&mut self, from: Vec2) {
        let Some(to) = self.cursor_pixels() else { return };
        let size = &self.renderer.config;
        let viewport = Vec2::new(size.width as f32, size.height as f32);
        let count = (to - from).abs().max_element().ceil() as usize;
        for step in 1..=count {
            let pixel = from.lerp(to, step as f32 / count as f32);
            let (origin, dir) = self.camera.screen_ray(pixel, viewport);
            let limit = self.pointer_terrain_hit(origin, dir).map_or(self.camera.far, |hit| hit.distance + 0.001);
            if let Some(hit) = surface_hit(&self.ui_state.active_draft, origin, dir, limit) {
                self.add_paint_cell(hit.cell);
            }
        }
    }

    //笔迹去重，刷漆声只看是否跨格，来回刷同一段时仍有反馈。
    pub(super) fn add_paint_cell(&mut self, cell: IVec3) {
        if self.last_paint_cell != Some(cell) {
            self.last_paint_cell = Some(cell);
            self.paint_cells.insert(cell);
            self.audio.play_ui(SfxKind::BuildPaint);
        }
    }

    //在起点命中的面上求矩形对角点。轻点只挖去一个方块。
    fn hole_bounds(&self) -> Option<(IVec3, IVec3)> {
        let (origin, dir) = self.cursor_ray()?;
        let Some(start) = self.drag_start_cell else {
            let cell = self.draft_cell(origin, dir)?;
            return Some((cell, cell));
        };
        if self.cursor_pixels()?.distance(self.drag_start_cursor) < 5.0 { return Some((start, start)); }
        let normal = self.drag_start_normal.as_vec3();
        let on_face = start.as_vec3() + Vec3::splat(0.5) + normal * 0.5;
        let t = (on_face - origin).dot(normal) / dir.dot(normal);
        if !(0.0..=self.camera.far).contains(&t) { return None; }
        let cell = (origin + dir * t).floor().as_ivec3();
        let end = cell + (start - cell) * self.drag_start_normal.abs();
        Some((start.min(end), start.max(end)))
    }

    //标出真实受影响的三维范围，隐藏屋顶时不覆盖隐藏的瓦片。
    pub(super) fn preview_draft_edit(&self, marks: &mut MapMarks) {
        if !self.pointer_in_world() { return; }
        if self.tool == ToolMode::BuildEraser {
            if let Some((min, max)) = self.hole_bounds() {
                marks.draft_box(min, max, Paint::new([0, 255, 0], 46, 255, 0.09));
            }
        } else if let Some(rgb) = sh_assets::building_template::parse_hex_srgb(&self.ui_state.custom_build.block_brush) {
            let paint = Paint::new(rgb, 212, 255, 0.055);
            for &p in &self.paint_cells { marks.draft_box(p, p, paint); }
            if let Some((o, d)) = self.cursor_ray()
                && let Some(p) = self.draft_cell(o, d)
                && !self.paint_cells.contains(&p)
            {
                marks.draft_box(p, p, paint);
            }
        }
    }

    //每一笔只占一次撤销记录。松开鼠标后再交给草图，取消拖动不会留下半笔。
    pub(super) fn finish_draft_edit(&mut self, assets: &AssetDatabase) {
        if self.tool == ToolMode::BuildEraser {
            if let Some((min, max)) = self.hole_bounds() {
                let draft = &mut self.ui_state.active_draft;
                let t = &self.world.terrain;
                match draft.erase_box_3d(min, max, t, assets, &mut self.brush_cache) {
                    Ok(true) => self.audio.play_ui(SfxKind::BuildHole),
                    Ok(false) => {}
                    Err(reason) => {
                        draft.feedback = Some(reason.into());
                        self.audio.play_ui(SfxKind::BuildError);
                    }
                }
            }
        } else {
            let cfg = &self.ui_state.custom_build;
            apply_paint_stroke(&mut self.ui_state.active_draft, &mut self.brush_cache, assets,
                &self.paint_cells, &cfg.block_brush);
        }
        self.clear_marquee();
    }
}
