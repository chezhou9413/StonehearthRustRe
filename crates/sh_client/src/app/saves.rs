use sh_assets::i18n as lang;
use ironvoxel::loading::LoadTask;
use std::thread::JoinHandle;

use sh_assets::AssetDatabase;
use sh_sim::save::{delete_save_slot, list_save_slots, load_world_with_catalog, new_slot_id, prepare_save_payload, write_save_files_atomic};

use super::{AsyncWorldLoader, LoadedWorldPayload, RunningState, ScreenState, SfxKind};
use crate::ui_settings::QuitTarget;

//所有写操作串行提交，避免并发覆盖临时文件或在同一帧复制多个完整世界。
pub(super) struct PendingSave {
    slot: String,
    automatic: bool,
    task: JoinHandle<Result<(), String>>,
}

impl PendingSave {
    //文件提交和线程退出都成功才向用户确认。
    fn finish(self) -> Result<(), String> {
        self.task.join().map_err(|_| lang::tr("client.app.backstage_archive_thread_exited_abnormally").to_string())?
    }
}

//关闭窗口时等待正在写入的存档，避免程序退出留下半份文件。
impl Drop for RunningState {
    fn drop(&mut self) {
        if let Some(job) = self.save_job.take() && let Err(e) = job.finish() {
            log::error!("{}", lang::trf("client.app.failed_file_exit", &[format_args!("{e}")]));
        }
    }
}

//即使游戏时间停止也接收写入结果。只有当前请求仍有效且写入成功才能离开。
pub(super) fn poll(state: &mut RunningState) -> Option<QuitTarget> {
    if !state.save_job.as_ref().is_some_and(|job| job.task.is_finished()) { return None; }
    let job = state.save_job.take().unwrap();
    let (automatic, slot) = (job.automatic, job.slot.clone());
    let leaving = std::mem::take(&mut state.ui_state.quit_saving);
    match job.finish() {
        Ok(()) => {
            log::info!("存档写入完成，自动存档={automatic}，存档后退出={leaving}");
            if leaving { return state.ui_state.quit_request.take(); }
            state.save_slots = list_save_slots(&state.project_root);
            if !automatic || state.ui_state.selected_save_slot.as_ref() == Some(&slot) {
                state.ui_state.save_mod_review = None;
            }
            if !automatic {
                state.ui_state.selected_save_slot = Some(slot.clone());
                state.ui_state.save_confirmation = None;
                state.ui_state.focus_saved_slot = true;
                state.ui_state.new_save_name.clear();
                state.ui_state.save_feedback = Some(lang::trf("client.app.saved", &[format_args!("{slot}")]));
                state.audio.play_ui(SfxKind::UiConfirm);
            }
        }
        Err(e) => {
            log::error!("{}", lang::trf("client.app.write_save_failed", &[format_args!("{slot}"), format_args!("{e}")]));
            let source = if automatic { lang::tr("client.app.autosave") } else { lang::tr("client.app.save") };
            report_error(state, lang::trf("client.app.failed", &[format_args!("{source}"), format_args!("{e}")]));
        }
    }
    None
}

//保存失败时保留地图并显示原因，玩家可另选位置或继续游戏。
pub(super) fn report_error(state: &mut RunningState, error: String) {
    let ui = &mut state.ui_state;
    ui.quit_request = None;
    ui.quit_saving = false;
    ui.show_esc_menu = false;
    ui.save_confirmation = None;
    ui.save_mod_review = None;
    ui.save_feedback = Some(error);
    ui.show_save_panel = true;
    state.audio.play_ui(SfxKind::UiCancel);
}

//在模拟步之间只采集一次快照，写线程不借用正在运行的世界。
pub(super) fn start(state: &mut RunningState, slot: String, automatic: bool) {
    let blob = prepare_save_payload(&state.world, &slot, automatic);
    let root = state.project_root.clone();
    let capture = state.renderer.save_thumbnail();
    let task = std::thread::spawn(move || {
        let thumbnail = capture.and_then(|read| read()).unwrap_or_else(|e| {
            log::warn!("存档缩略图生成失败，继续保存地图。{e}");
            Vec::new()
        });
        write_save_files_atomic(&root, &blob, thumbnail)
    });
    if !automatic { state.ui_state.save_feedback = Some(lang::trf("client.app.saving", &[format_args!("{slot}")])); }
    state.save_job = Some(PendingSave { slot, automatic, task });
}

//只有明确点击覆盖时才能复用已有名称。客机不持有完整模拟数据。
pub(super) fn manual(state: &mut RunningState, overwrite: Option<String>) -> Result<(), String> {
    if state.remote_client.is_some() { return Err(lang::tr("client.app.online_archive_maintained_owner").into()); }
    if state.save_job.is_some() { return Err(lang::tr("client.app.writing_archive_please_wait").into()); }
    let slot = match overwrite {
        Some(slot) => slot,
        None => new_slot_id(&state.project_root, &state.ui_state.new_save_name)?,
    };
    start(state, slot, false);
    Ok(())
}

//退出前新建独立存档，不复用存档窗口里尚未提交的名字，也不覆盖玩家选中的存档。
pub(super) fn before_quit(state: &mut RunningState) -> Result<(), String> {
    if state.remote_client.is_some() { return Err(lang::tr("client.app.online_archive_maintained_owner").into()); }
    if state.save_job.is_some() { return Err(lang::tr("client.app.save_already_writing_please_wait").into()); }
    let slot = new_slot_id(&state.project_root, "")?;
    start(state, slot, false);
    state.ui_state.quit_saving = true;
    Ok(())
}

//读取或删除时避免碰到正在提交的同一槽位。
fn check_available(state: &RunningState, slot: &str) -> Result<(), String> {
    if state.save_job.as_ref().is_some_and(|job| job.slot.eq_ignore_ascii_case(slot)) {
        return Err(lang::tr("client.app.archive_still_writing_please_wait").into());
    }
    Ok(())
}

//只有实际删除成功才移除列表项。
pub(super) fn delete(state: &mut RunningState, slot: String) -> Result<(), String> {
    check_available(state, &slot)?;
    delete_save_slot(&state.project_root, &slot)?;
    state.save_slots = list_save_slots(&state.project_root);
    state.ui_state.selected_save_slot = None;
    state.ui_state.save_confirmation = None;
    state.ui_state.save_feedback = Some(lang::trf("client.app.deleted", &[format_args!("{slot}")]));
    Ok(())
}

//后台解压和重建地形，完成前保留当前世界。失败时回到发起操作的界面。
pub(super) fn load(state: &mut RunningState, assets: &AssetDatabase, paths: &sh_assets::AssetPaths, slot: String) -> Result<(), String> {
    check_available(state, &slot)?;
    if state.remote_client.is_some() || state.host_server.as_ref().is_some_and(|h| h.peer_count() > 0) {
        return Err(lang::tr("client.app.current_map_cannot_replaced_line").into());
    }
    let root = state.project_root.clone();
    let resources = assets.resources.clone();
    let crops = assets.crops.clone();
    let title = state.save_slots.iter().find(|m| m.slot_id == slot)
        .map(|m| m.town_name.clone()).unwrap_or_else(|| slot.clone());
    let paths = paths.clone();
    let config = assets.mod_config.clone();
    let language = state.settings.language.clone();
    let task = LoadTask::spawn(0.85, lang::tr("client.app.reading_archive_rebuilding_maps"), move |_| {
        let mut reordered = None;
        let world = load_world_with_catalog(&root, &slot, resources, crops, |order| {
            let mut quiet = |_: u8, _: &str| {};
            let mut progress = sh_assets::loading::Progress::new(&mut quiet);
            let loaded = AssetDatabase::load_ordered(&paths, &language, Some(&config), None, order, &mut progress)
                .map_err(|e| format!("{} · {e}", progress.stage))?;
            sh_assets::mod_manager::check_mod_errors(&loaded.0.mod_issues)?;
            let catalogs = (loaded.0.resources.clone(), loaded.0.crops.clone());
            reordered = Some(Box::new(loaded));
            Ok(catalogs)
        })?;
        Ok(LoadedWorldPayload { world, debug_init: None, reordered })
    });
    state.loader = Some(AsyncWorldLoader {
        title, task: Some(task), restore_from: Some(state.screen),
        display_progress: 0.0, bg_seed: 0,
    });
    state.screen = ScreenState::Loading;
    state.ui_state.show_save_panel = false;
    state.reset_world_input();
    Ok(())
}
