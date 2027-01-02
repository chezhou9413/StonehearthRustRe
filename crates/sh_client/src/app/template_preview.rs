use sh_assets::i18n as lang;
use glam::IVec3;
use sh_assets::{AssetDatabase, building_template::CompiledBlueprint};
use sh_sim::{GameWorld, TemplateFootprint, VoxelRayHit};

use super::{RunningState, blueprints::{self, Submission}};
use crate::terrain_vision::BuildingVision;
use crate::{audio::SfxKind, renderer::{GpuMesh, TemplateGhost}, ui::{ScreenState, ToolMode}};

//鼠标未跨格时也要留意其他玩家改图、搬家、划区或撤销工地。
#[derive(PartialEq)]
struct Target {
    cell: IVec3,
    normal: IVec3,
    sunk: bool,
    terrain: u64,
    scene: u64,
    furniture: u64,
    counts: [usize; 7],
}

impl Target {
    //记录影响预览的地形和占地变化，静止时复用上次检查。
    fn new(world: &GameWorld, hit: VoxelRayHit, sunk: bool) -> Self {
        Self {
            cell: hit.cell, normal: hit.normal, sunk, terrain: world.terrain.nav_revision,
            scene: world.rev_world_state, furniture: world.spatial.layout.furniture,
            counts: [world.buildings.len(), world.furniture.len(), world.stockpile_slots.len(),
                world.farm_plots.len(), world.pasture_zones.len(), world.trapping_zones.len(), world.props.len()],
        }
    }
}

//保留上一次可放置的表面格，转向时重新计算它在局部坐标中的偏移。
pub(super) struct TemplatePreview {
    key: (bool, usize, i32, bool, BuildingVision),
    bp: CompiledBlueprint,
    //冲突配件保留在画面和草图里，选址时只检查可直接落地的部分。
    placement: Option<CompiledBlueprint>,
    footprint: Result<TemplateFootprint, &'static str>,
    mesh: Option<GpuMesh>,
    fixture_ceiling: i32,
    anchor: IVec3,
    wall_only: bool,
    checked: Option<Target>,
    last_surface: Option<IVec3>,
    origin: Option<IVec3>,
    valid: bool,
}

impl TemplatePreview {
    //纯配件组合没有地基，不响应下沉快捷键。
    pub(super) fn has_foundation(&self) -> bool {
        !self.bp.voxels.is_empty()
    }

    //渲染与提交共用同一个落点，包含贴边移动后的偏移。
    pub(super) fn drawing(&self) -> Option<TemplateGhost<'_>> {
        Some(TemplateGhost { bp: &self.bp, fixture_ceiling: self.fixture_ceiling,
            mesh: self.mesh.as_ref(), origin: self.origin?, valid: self.valid })
    }

    //壁挂件只向墙面贴合，水平模板从上一次有效位置沿主轴回找。
    fn resolve(&mut self, world: &GameWorld, hit: VoxelRayHit, existing_floor: bool) -> Result<bool, &'static str> {
        let (surface, anchor) = if self.wall_only && hit.normal.y == 0 {
            let mut anchor = self.anchor;
            anchor.y = self.bp.size.y / 2;
            let axis = if hit.normal.x != 0 { 0 } else { 2 };
            anchor[axis] = if hit.normal[axis] > 0 { 0 } else { self.bp.size[axis] - 1 };
            (hit.cell + hit.normal, anchor)
        } else {
            (hit.cell + IVec3::Y, self.anchor + IVec3::Y * i32::from(self.bp.sunk_floor))
        };
        let requested = surface - anchor;
        self.origin = Some(requested);
        if self.wall_only {
            if hit.normal.y != 0 { return Err(lang::tr("client.app.please_point_wall")); }
            if !self.bp.fixtures.iter().any(|f| f.support_normal() == hit.normal) {
                return Err(lang::tr("client.app.please_turn_fittings_wall_place"));
            }
        } else if hit.normal != IVec3::Y { return Err(lang::tr("client.app.please_point_top_surface_ground")); }
        if self.bp.sunk_floor && existing_floor { return Err(lang::tr("client.app.we_t_sink_built_floors")); }
        let previous = self.last_surface.map(|p| p - anchor);
        let footprint = self.footprint.as_ref().map_err(|&reason| reason)?;
        let origin = world.template_origin(self.placement.as_ref().unwrap_or(&self.bp), footprint, requested, previous)?;
        if !self.wall_only { self.last_surface = Some(origin + anchor); }
        self.origin = Some(origin);
        Ok(origin != requested)
    }
}

//选中其他模板时清空贴边记录，只转动同一模板则保留上一次抓住的世界格。
pub(super) fn update_preview(state: &mut RunningState, assets: &AssetDatabase) {
    let selected = if state.tool == ToolMode::PlaceTemplate && state.screen == ScreenState::InGame {
        state.ui_state.selected_blueprint(assets)
    } else { None };
    let Some((custom, index, raw)) = selected else {
        state.template_preview = None;
        state.ui_state.blueprint_problem = None;
        state.ui_state.template_adjusted = false;
        state.ui_state.template_on_floor = false;
        return;
    };
    let skip = state.ui_state.skip_template_conflicts && !raw.meta.fixture_conflicts.is_empty();
    let key = (custom, index, state.ui_state.placement_rot_steps.rem_euclid(4), skip, state.ui_state.vision.building);
    if state.template_preview.as_ref().is_none_or(|p| p.key != key) {
        let mut bp = raw.rotated(key.2, &assets.resources);
        let mut placement = None;
        if skip || !raw.meta.fixture_conflicts.is_empty() && bp.design.is_some() {
            if !skip { placement = Some(bp.clone()); }
            let filtered = placement.as_mut().unwrap_or(&mut bp);
            let mut index = 0;
            filtered.fixtures.retain(|_| {
                let keep = raw.meta.fixture_conflicts.binary_search(&index).is_err();
                index += 1;
                keep
            });
            filtered.meta.fixture_conflicts.clear();
        }
        let wall_only = !bp.fixtures.is_empty() && bp.voxels.is_empty() && bp.fixtures.iter().all(|f| f.wall_mounted);
        let (mesh, fixture_ceiling) = if bp.voxels.is_empty() {
            (None, i32::MAX)
        } else {
            let (data, ceiling) = crate::mesh::build_template_mesh(&bp, key.4);
            (Some(GpuMesh::upload(&state.renderer.device, &data, "template_preview")), ceiling)
        };
        let last_surface = state.template_preview.as_ref().filter(|p| (p.key.0, p.key.1) == (custom, index))
            .and_then(|p| p.last_surface);
        state.template_preview = Some(TemplatePreview {
            footprint: TemplateFootprint::new(&state.world, placement.as_ref().unwrap_or(&bp)),
            key, bp, placement, mesh, fixture_ceiling, anchor: raw.placement_anchor(key.2), wall_only,
            checked: None, last_surface, origin: None, valid: false,
        });
    }
    let preview = state.template_preview.as_mut().unwrap();
    let Some(hit) = state.hover_hit else {
        preview.origin = None;
        preview.checked = None;
        preview.last_surface = None;
        preview.valid = false;
        state.ui_state.blueprint_problem = None;
        state.ui_state.template_adjusted = false;
        state.ui_state.template_on_floor = false;
        return;
    };
    let existing_floor = state.world.terrain.nav_flags(hit.cell.x, hit.cell.y, hit.cell.z)
        & sh_sim::voxel_world::NAV_BUILT_SOLID != 0;
    let sunk = preview.has_foundation() && state.ui_state.template_sunk.unwrap_or(raw.sunk_floor && !existing_floor);
    let target = Target::new(&state.world, hit, sunk);
    if preview.checked.as_ref() == Some(&target) {
        if state.ui_state.blueprint_problem.is_some() { preview.valid = false; }
        return;
    }
    preview.bp.sunk_floor = sunk;
    if let Some(bp) = &mut preview.placement { bp.sunk_floor = sunk; }
    let result = preview.resolve(&state.world, hit, existing_floor);
    preview.checked = Some(target);
    preview.valid = result.is_ok();
    state.ui_state.template_pasture = preview.valid && preview.origin.is_some_and(|origin|
        state.world.building_in_pasture(state.world.viewer, preview.bp.voxels.iter().map(|v| origin + v.local)));
    state.ui_state.template_on_floor = existing_floor;
    state.ui_state.template_adjusted = result == Ok(true);
    state.ui_state.blueprint_problem = result.err().map(str::to_owned);
    if preview.placement.is_some() && (!state.ui_state.active_draft.is_empty() || state.ui_state.site_edit.is_some()) {
        preview.valid = false;
        state.ui_state.blueprint_problem = Some(lang::tr("ui.build_designer.finish_draft_first").into());
    }
}

//点击无效位置保留正在放置的模板，等待确认或已切出工具时不残留旧预览。
pub(super) fn place_template(state: &mut RunningState, assets: &AssetDatabase) {
    if state.pending_blueprint.is_some() { return; }
    update_preview(state, assets);
    if let Some(mut p) = state.template_preview.take() {
        if let Some(origin) = p.origin.filter(|_| p.valid) {
            if p.placement.is_some() {
                //只在本机编辑，不把有冲突的图纸写进工地或发送给房主。
                let site = sh_sim::ConstructionSite::from_blueprint(0, &p.bp, origin);
                match crate::build_editor::BuildingDraft::from_site(&state.world, &site, &assets.brushes) {
                    Ok(mut draft) => {
                        if state.world.ace_enabled() && state.settings.ignore_building_template_fixture_quality {
                            for f in &mut draft.fixtures { f.quality = None; }
                        }
                        draft.fixture_conflicts = Some(Default::default());
                        draft.refresh_conflicts(&state.world);
                        let ui = &mut state.ui_state;
                        ui.activate_tool(&mut state.tool, ToolMode::Select);
                        ui.active_draft = draft;
                        ui.show_build_panel = true;
                        ui.custom_build.drawers.clear();
                        ui.blueprint_problem = None;
                        state.selected = None;
                        state.audio.play_ui(SfxKind::BuildButton);
                        return;
                    }
                    Err(reason) => {
                        state.ui_state.blueprint_problem = Some(reason.into());
                        state.audio.play_ui(SfxKind::BuildError);
                        state.template_preview = Some(p);
                        return;
                    }
                }
            }
            blueprints::submit(state, &p.bp, origin, Submission::Template { instant: state.ui_state.dev_god_mode });
            if state.tool != ToolMode::PlaceTemplate {
                state.ui_state.blueprint_problem = None;
                state.ui_state.template_adjusted = false;
                state.ui_state.template_on_floor = false;
                return;
            }
            if state.ui_state.blueprint_problem.is_some() { p.valid = false; }
        } else { state.audio.play_ui(SfxKind::BuildError); }
        state.template_preview = Some(p);
    }
}
