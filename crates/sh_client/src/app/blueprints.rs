use sh_assets::i18n as lang;
use glam::IVec3;
use sh_assets::building_template::CompiledBlueprint;
use sh_sim::{BlueprintMode, BlueprintPayload, ConnectionState, PlayerCommand};

use super::RunningState;
use crate::audio::SfxKind;
use crate::ui::{SelectedTarget, ToolMode};
use crate::ui_build::{SiteEdit, SiteEditAction};

//记录提交的是模板还是哪一次草图编辑，客机收到回执后才交付草图。
#[derive(Clone, Copy)]
pub(super) enum Submission {
    Template { instant: bool },
    Start,
    Draft { revision: u64, start: bool },
    Revision { id: u32, revision: u64, start: bool },
}

//等待房主时记住交互目标，延迟回执不接管玩家刚切换的工具或模板。
pub(super) struct Pending {
    source: Submission,
    tool: ToolMode,
    selected: Option<SelectedTarget>,
    template: Option<egui::Id>,
}

//预设按目录下标定位，自定义模板按文件名定位。重新排序不影响正在等待的落图。
fn template_choice(state: &RunningState) -> Option<egui::Id> {
    let ui = &state.ui_state;
    (state.tool == ToolMode::PlaceTemplate).then(|| egui::Id::new((
        ui.selected_template_idx, &ui.selected_custom_template, ui.placement_rot_steps.rem_euclid(4), ui.template_sunk,
        ui.skip_template_conflicts,
    )))
}

//改图草稿和普通手绘草图独立保存。放弃时只丢弃尚未提交的改动。
pub(super) fn edit_site(state: &mut RunningState, action: SiteEditAction, brushes: &sh_assets::building_template::BrushCatalog) {
    if state.pending_blueprint.is_some() { return; }
    state.clear_marquee();
    match action {
        SiteEditAction::Open(id) => {
            if state.ui_state.site_edit.is_none() {
                let site = state.world.building(id).filter(|s| s.owner == state.world.viewer)
                    .ok_or(lang::tr("client.app.t_find_own_blueprint"));
                let (site, draft) = match site.and_then(|s| crate::build_editor::BuildingDraft::from_site(&state.world, s, brushes).map(|d| (s, d))) {
                    Ok(pair) => pair,
                    Err(reason) => {
                        state.ui_state.custom_build.notice = Some((state.egui_ctx.input(|i| i.time) + 3.0, reason.into()));
                        state.audio.play_ui(SfxKind::BuildError);
                        return;
                    }
                };
                let remodel = (site.phase != sh_sim::ConstructionPhase::Designing).then(|| crate::ui_build::Remodel {
                    revision: site.remodels,
                    installed: state.world.installed_fixtures(site).into_iter().map(|f| (f.cell, f.uri.clone())).collect(),
                });
                let previous = Box::new(std::mem::replace(&mut state.ui_state.active_draft, draft));
                state.ui_state.site_edit = Some(SiteEdit { id, remodel, previous });
            }
            state.ui_state.activate_tool(&mut state.tool, ToolMode::Select);
            state.ui_state.custom_build.name_edit = None;
            state.ui_state.custom_build.drawers.clear();
            state.ui_state.show_build_panel = true;
            state.ui_state.active_draft.mesh_dirty = true;
            state.selected = None;
            state.audio.play_ui(SfxKind::BuildButton);
        }
        SiteEditAction::Plan => place_draft(state, false),
        SiteEditAction::Cancel => {
            if let Some(id) = restore_draft(state) {
                state.selected = state.world.building(id).is_some().then_some(SelectedTarget::Building(id));
                state.tool = ToolMode::Select;
                state.audio.play_ui(SfxKind::UiCancel);
            }
        }
    }
}

//编辑器共用一个预览网格，切回手绘图后重新上传原有模型。
fn restore_draft(state: &mut RunningState) -> Option<u32> {
    let edit = state.ui_state.site_edit.take()?;
    state.clear_marquee();
    state.ui_state.active_draft = *edit.previous;
    state.ui_state.active_draft.mesh_dirty = true;
    state.ui_state.custom_build.name_edit = None;
    Some(edit.id)
}

//重新读取后取消过期预览，仍存在的自定义模板由文件标识重新定位。
pub(super) fn reload_templates(state: &mut RunningState) {
    state.template_preview = None;
    let ui = &mut state.ui_state;
    ui.skip_template_conflicts = false;
    ui.saved_templates = crate::build_editor::load_saved_templates(&state.project_root, &state.world.resources);
    ui.template_index.invalidate_saved();
    if let Some(id) = &ui.selected_custom_template
        && !ui.saved_templates.iter().any(|bp| bp.id == *id)
    {
        ui.selected_custom_template = None;
        ui.blueprint_problem = None;
        if state.tool == ToolMode::PlaceTemplate { state.tool = ToolMode::Select; }
    }
}

//导入只改本机模板库，放置时仍由房主按普通自定义蓝图校验。
pub(super) fn import_templates(state: &mut RunningState, assets: &sh_assets::AssetDatabase,
    paths: &sh_assets::AssetPaths, action: crate::build_editor::import::ImportAction) {
    use crate::build_editor::import::{ImportAction, TemplateImport};
    use crate::ui_build_designer::BuildConfirmation;
    let picker = match action {
        ImportAction::Open => Box::new(TemplateImport::open(paths, &state.ui_state.saved_templates)),
        ImportAction::Save(mut picker) => {
            let selected = picker.entries.iter().filter(|e| e.selected).count();
            let count = picker.save(&paths.root, assets, &mut state.brush_cache);
            if count != 0 {
                reload_templates(state);
                let ui = &mut state.ui_state;
                ui.template_search.clear();
                ui.template_kingdom_filter = 1;
                ui.custom_build.template_materials_ready = false;
                ui.custom_build.template_fixtures_ready = false;
                state.audio.play_ui(SfxKind::BuildSave);
                if count == selected {
                    let message = lang::trf("ui.build_templates.import_done", &[format_args!("{count}")]);
                    ui.custom_build.notice = Some((state.egui_ctx.input(|i| i.time) + 3.0, message));
                    return;
                }
            } else {
                state.audio.play_ui(SfxKind::BuildError);
            }
            picker
        }
    };
    state.ui_state.build_confirmation = Some(BuildConfirmation::Import(picker));
}

//在本地副本上改名，不带入施工进度、工人预约或脚手架。
pub(super) fn save_template(state: &mut RunningState, site_id: Option<u32>, name: String) {
    let design = if let Some(id) = site_id {
        state.world.building(id).filter(|s| s.owner == state.world.viewer
            && s.phase != sh_sim::ConstructionPhase::Demolishing)
            .ok_or_else(|| lang::tr("client.app.unable_preserve_site_longer_exists").to_owned())
            .map(|site| site.to_blueprint())
    } else {
        state.ui_state.active_draft.compile(&state.world)
            .ok_or_else(|| lang::tr("client.app.unable_save_blank_sketch").to_owned())
            .map(|(_, bp)| bp)
    };
    let result = design.and_then(|mut bp| {
        bp.display_name.clone_from(&name);
        crate::build_editor::save_custom_template(&state.project_root, &bp, &state.world.resources)
    });
    let (message, sound) = match result {
        Ok(_) => {
            reload_templates(state);
            (lang::trf("client.app.saved_templates", &[format_args!("{name}")]), SfxKind::BuildSave)
        }
        Err(err) => (err, SfxKind::BuildError),
    };
    state.ui_state.custom_build.notice = Some((state.egui_ctx.input(|i| i.time) + 2.5, message));
    state.audio.play_ui(sound);
}

//保留草图原有世界标高，提交失败时仍可继续编辑。
pub(super) fn place_draft(state: &mut RunningState, start: bool) {
    state.ui_state.active_draft.refresh_conflicts(&state.world);
    if state.ui_state.active_draft.has_fixture_conflicts() {
        state.audio.play_ui(SfxKind::BuildError);
        return;
    }
    let draft = &state.ui_state.active_draft;
    if let Some((origin, bp)) = draft.compile(&state.world) {
        let unsupported = state.world.unsupported_cells(&bp, origin);
        if let Some(p) = unsupported.first() {
            let message = lang::trf("client.app.yes_grid_unconnected_support_first", &[format_args!("{}", unsupported.len()),
                format_args!("{}", p.x),
                format_args!("{}", p.y),
                format_args!("{}", p.z)]);
            state.ui_state.active_draft.unsupported = unsupported;
            state.ui_state.active_draft.feedback = Some(message);
            state.audio.play_ui(SfxKind::BuildError);
            return;
        }
        let source = if let Some(edit) = &state.ui_state.site_edit {
            Submission::Revision { id: edit.id, revision: draft.revision, start }
        } else { Submission::Draft { revision: draft.revision, start } };
        submit(state, &bp, origin, source);
    }
}

//已落地的模板由所属玩家单独确认，房主会按当前地形重新检查。
pub(super) fn start(state: &mut RunningState, site_id: u32) {
    if state.pending_blueprint.is_some() { return; }
    let auto_queue = state.settings.building_auto_queue_crafters;
    if state.remote_client.is_some() {
        send(state, Submission::Start, PlayerCommand::StartBuildingConstruction { site_id, auto_queue });
    } else {
        let result = state.world.start_building_construction(0, site_id, auto_queue).map_err(str::to_owned);
        finish(state, Submission::Start, result, true);
    }
}

//直接开工与提交图纸共用一条指令，避免图纸已保存却没有真正开始施工。
pub(super) fn submit(state: &mut RunningState, bp: &CompiledBlueprint, origin: IVec3, source: Submission) {
    if state.pending_blueprint.is_some() { return; }
    //只在套用模板时解除品质要求，保留手绘图纸和已建房屋的指定品质。
    let mut template;
    let bp = if matches!(source, Submission::Template { .. }) && state.world.ace_enabled()
        && state.settings.ignore_building_template_fixture_quality && bp.fixtures.iter().any(|f| f.quality.is_some()) {
        template = bp.clone();
        for fixture in &mut template.fixtures { fixture.quality = None; }
        &template
    } else { bp };
    let build = BlueprintMode::Start { auto_queue: state.settings.building_auto_queue_crafters };
    let (replace, mode) = match source {
        Submission::Template { instant } => (None, if instant { BlueprintMode::Instant } else { BlueprintMode::Plan }),
        Submission::Revision { id, start, .. } => {
            let mode = if let Some(remodel) = state.ui_state.site_edit.as_ref().and_then(|e| e.remodel.as_ref()) {
                if !start { return; }
                BlueprintMode::Remodel { revision: remodel.revision, auto_queue: state.settings.building_auto_queue_crafters }
            } else if start { build } else { BlueprintMode::Plan };
            (Some(id), mode)
        }
        Submission::Draft { start: false, .. } => (None, BlueprintMode::Plan),
        Submission::Draft { start: true, .. } => (None, if state.ui_state.dev_god_mode { BlueprintMode::Instant } else { build }),
        Submission::Start => unreachable!("{}", lang::tr("client.app.don_t_have_submit_drawings")),
    };
    if state.remote_client.is_some() {
        send(state, source, PlayerCommand::PlaceBlueprint {
            bp: Box::new(BlueprintPayload::from_compiled(bp)), origin: origin.to_array(), replace, mode,
        });
    } else {
        let result = state.world.submit_blueprint(0, replace, bp, origin, mode).map_err(str::to_owned);
        finish(state, source, result, true);
    }
}

//同一时间只等待一份回执。网络未连接时立即保留设计并提示原因。
fn send(state: &mut RunningState, source: Submission, command: PlayerCommand) {
    if let Some(remote) = state.remote_client.as_mut().filter(|r| r.state == ConnectionState::Connected) {
        if let Err(reason) = remote.send_command(command) {
            finish(state, source, Err(reason), true);
            return;
        }
        state.pending_blueprint = Some(Pending {
            source, tool: state.tool, selected: state.selected, template: template_choice(state),
        });
    } else {
        finish(state, source, Err(lang::tr("client.app.yet_connected_owner").to_owned()), true);
    }
}

//断线或房主拒绝落位时，保留玩家的设计与失败原因。
pub(super) fn receive_confirmation(state: &mut RunningState) {
    let Some(pending) = &state.pending_blueprint else { return };
    let result = match &mut state.remote_client {
        Some(r) if r.state == ConnectionState::Connected => r.blueprint_result.take(),
        _ => Some(Err(lang::tr("client.app.connection_owner_disconnected").to_owned())),
    };
    if let Some(result) = result {
        let same_target = pending.tool == state.tool && pending.selected == state.selected
            && pending.template == template_choice(state);
        let source = pending.source;
        state.pending_blueprint = None;
        finish(state, source, result, same_target);
    }
}

//只选中真实创建的建筑，后续编辑过的草图继续保留。
fn finish(state: &mut RunningState, source: Submission, result: Result<u32, String>, same_target: bool) {
    let draft_changed = match source {
        Submission::Draft { revision, .. } | Submission::Revision { revision, .. } =>
            state.ui_state.active_draft.revision != revision,
        _ => false,
    };
    let id = match result {
        Ok(id) => id,
        Err(problem) => {
            if !same_target || draft_changed || matches!(source, Submission::Start) {
                if same_target && matches!(source, Submission::Start) { state.ui_state.show_build_panel = true; }
                state.ui_state.custom_build.notice = Some((state.egui_ctx.input(|i| i.time) + 5.0, problem));
            } else if matches!(source, Submission::Template { .. }) {
                state.ui_state.blueprint_problem = Some(problem);
            } else {
                state.ui_state.active_draft.feedback = Some(problem);
            }
            state.audio.play_ui(SfxKind::BuildError);
            return;
        }
    };
    let started = match source {
        Submission::Start => {
            if same_target { state.ui_state.custom_build.notice = None; }
            state.audio.play_ui(SfxKind::BuildSubmit);
            return;
        }
        Submission::Template { instant } => {
            if same_target { state.ui_state.blueprint_problem = None; }
            instant
        }
        Submission::Draft { start, .. } | Submission::Revision { start, .. } => {
            if draft_changed {
                let message = if start { lang::tr("client.app.work_started_design_time_submission") }
                    else { lang::tr("client.app.blueprints_time_submission_have_saved") };
                state.ui_state.custom_build.notice = Some((state.egui_ctx.input(|i| i.time) + 5.0, message.into()));
                return;
            }
            if matches!(source, Submission::Revision { .. }) {
                restore_draft(state);
            } else {
                state.ui_state.active_draft.finish_design();
                state.ui_state.custom_build.name_edit = None;
            }
            start
        }
    };
    if same_target {
        state.selected = Some(SelectedTarget::Building(id));
        if !started { state.ui_state.show_build_panel = true; }
        state.tool = ToolMode::Select;
    }
    if started {
        state.audio.play_ui(SfxKind::BuildSubmit);
    } else if !matches!(source, Submission::Template { .. }) {
        state.audio.play_ui(SfxKind::BuildSave);
    }
}
