use sh_assets::i18n as lang;
use super::{RunningState, SelectedTarget, SfxKind};
use sh_sim::ConnectionState;

//本地直接读取结算结果。客机等待房主按最新库存和实际队列核对。
pub(super) fn submit(state: &mut RunningState, site_id: u32, op: u8) {
    let build = &mut state.ui_state.custom_build;
    if build.pending_restock.is_some() { return; }
    build.restock_notice = None;
    build.notice = None;
    if let Some(remote) = state.remote_client.as_mut() {
        remote.restock_result = None;
        match remote.request_restock(site_id, op) {
            Ok(()) => build.pending_restock = Some(site_id),
            Err(reason) => finish(state, site_id, Err(reason)),
        }
    } else {
        let result = state.world.restock_building(0, site_id, op == 3);
        finish(state, site_id, result);
    }
}

//切换工地不会让之前的回执显示在另一张造价单上。
pub(super) fn receive_confirmation(state: &mut RunningState) {
    let Some(id) = state.ui_state.custom_build.pending_restock else { return; };
    if let Some(remote) = state.remote_client.as_mut() {
        if let Some((target, result)) = remote.restock_result.take() && target == id {
            finish(state, id, result);
            return;
        }
        if remote.state == ConnectionState::Connected { return; }
    }
    finish(state, id, Err(lang::tr("client.app.disconnected_please_reconnect_check_actual").into()));
}

//按当前工地保留短时回执，只在仍选中时播放结果音。
fn finish(state: &mut RunningState, id: u32, result: Result<String, String>) {
    let build = &mut state.ui_state.custom_build;
    build.pending_restock = None;
    let (text, sound) = match result {
        Ok(text) => (text, SfxKind::BuildSubmit),
        Err(reason) => (reason, SfxKind::BuildError),
    };
    build.restock_notice = Some((id, state.egui_ctx.input(|i| i.time) + 5.0, text));
    if state.selected == Some(SelectedTarget::Building(id)) { state.audio.play_ui(sound); }
}
