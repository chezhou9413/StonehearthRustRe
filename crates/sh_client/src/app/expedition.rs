use sh_assets::i18n as lang;
use sh_sim::{ReEmbarkCrew, reembark};

use super::{RunningState, SfxKind};

//房主在重连时发回已派出的队伍。此时只查验本地档案，不主动写盘。
fn offer_recovery(state: &mut RunningState, crew: ReEmbarkCrew) {
    let ui = &mut state.ui_state;
    ui.crew_picker.submitting = false;
    match reembark::crew_saved(&state.project_root, &crew) {
        Ok(true) => return,
        Ok(false) => ui.reembark_feedback = None,
        Err(reason) => ui.reembark_feedback = Some(Err(reason)),
    }
    ui.reembark_recovery = Some(crew);
}

//写入失败仍保留回执。重试只操作本地文件，不再发送远征请求。
fn save_remote(state: &mut RunningState, crew: ReEmbarkCrew) -> Result<ReEmbarkCrew, String> {
    let root = &state.project_root;
    let result = reembark::crew_saved(root, &crew).and_then(|saved| {
        if saved { Ok(()) } else { reembark::store_crew(root, &crew) }
    });
    if let Err(reason) = result {
        state.ui_state.reembark_recovery = Some(crew);
        return Err(reason);
    }
    Ok(crew)
}

//同一帧优先处理已收到的回执，避免把旧邀请再次交给房主结算。
pub(super) fn process(state: &mut RunningState, submit: bool, recover: bool) {
    if let Some(crew) = state.remote_client.as_mut().and_then(|r| r.recovered_crew.take()) {
        offer_recovery(state, crew);
    }
    let result = if let Some(reply) = state.remote_client.as_mut().and_then(|r| r.exported_crew.take()) {
        reply.and_then(|crew| save_remote(state, crew))
    } else if recover && let Some(crew) = state.ui_state.reembark_recovery.take() {
        save_remote(state, crew)
    } else if submit {
        let picker = &state.ui_state.crew_picker;
        if let Some(remote) = state.remote_client.as_mut() {
            remote.export_crew(picker.citizens.clone(), picker.cargo());
            return;
        }
        sh_sim::export_reembark_crew(&state.project_root, &mut state.world, 0, &picker.citizens, picker.cargo())
    } else {
        return;
    };
    let ui = &mut state.ui_state;
    ui.crew_picker.submitting = false;
    match result {
        Ok(crew) => {
            ui.crew_picker.open = false;
            ui.reembark_recovery = None;
            ui.reembark_feedback = Some(Ok(lang::trf("client.app.expedition_s_files_have_preserved", &[format_args!("{}", crew.citizens.len()),
                    format_args!("{}", crew.unlocked_recipes.len()),
                    format_args!("{}", crew.unlocked_crops.len())])));
            state.audio.play_ui(SfxKind::UiConfirm);
        }
        Err(reason) => {
            ui.reembark_feedback = Some(Err(reason));
            state.audio.play_ui(SfxKind::UiCancel);
        }
    }
}
