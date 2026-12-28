mod board;
mod dialog;
mod scroll;
pub(crate) use board::{Notifications, NOTICE_CATEGORIES, draw_list, pulse};

use egui::Context;
use sh_assets::AssetDatabase;
use sh_sim::{BulletinKind, GameWorld};

use crate::audio::SfxKind;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_quest_dialogs::{
    draw_active_quest_dialog, draw_immigration_report_dialog, draw_quest_feedback_banner,
    draw_town_upgrade_and_success_dialogs,
};

//收起正文时结束逐字显示和等候中的来访对话。
fn leave_bulletin(state: &mut UiState, actions: &mut UiActions, sound: SfxKind) {
    state.active_bulletin_id = None;
    state.story_reveal = None;
    state.pending_visit_dialog = None;
    actions.clicked_ui = true;
    actions.extra_sfx.push(sound);
}

//公告、剧情对话和城镇概览共用任务入口。
pub(crate) fn open_quest(quest_id: u32, state: &mut UiState, actions: &mut UiActions) {
    leave_bulletin(state, actions, SfxKind::BulletinPageDown);
    state.active_quest_id = Some(quest_id);
}

//统一推进右侧通知、剧情对话、商店和任务窗口。
pub fn draw_original_bulletins_and_dialogs(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    ui_state: &mut UiState,
    owner: u8,
    tool: &mut crate::ui::ToolMode,
    mut notices: Option<&mut crate::ui_build_designer::Notices>,
    actions: &mut UiActions,
) {
    draw_quest_feedback_banner(ctx, tex, assets, ui_state, notices.as_deref_mut(), actions);
    board::draw_notifications(ctx, tex, assets, world, ui_state, owner, notices, actions);

    //日报、城镇晋升和活跃任务使用各自的专用窗口。
    draw_immigration_report_dialog(ctx, tex, assets, world, ui_state, owner, actions);
    draw_town_upgrade_and_success_dialogs(ctx, tex, assets, world, ui_state, owner, actions);
    draw_active_quest_dialog(ctx, tex, assets, world, ui_state, owner, tool, actions);

    if !ui_state.reading_bulletin() {
        crate::ui_shop::draw(ctx, tex, assets, world, ui_state, owner, actions);
    }
    draw_generic_story_bulletin_dialog(ctx, tex, assets, world, ui_state, owner, actions);
}


//对话树和卷轴共用任务衔接，切换页面以模拟端返回的公告编号为准。
fn draw_generic_story_bulletin_dialog(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    ui_state: &mut UiState,
    owner: u8,
    actions: &mut UiActions,
) {
    //单机与联机都等模拟端确认选择后再翻页，手动打开另一项公告会中止自动衔接。
    if let Some((event, previous)) = ui_state.pending_visit_dialog.take()
        && ui_state.active_bulletin_id.is_none() && ui_state.active_quest_id.is_none()
    {
        let next = world.bulletins.iter().find(|b| b.continued_from == Some(previous) && b.visible_for(owner))
            .or_else(|| {
                let id = world.dialog_bulletin(owner, event?)?;
                world.bulletins.iter().find(|b| b.id == id && id != previous && b.visible_for(owner))
            });
        if let Some(next) = next {
            ui_state.open_bulletin(next, world, owner, actions);
        } else if world.bulletins.iter().any(|b| b.id == previous && ui_state.notifications.waiting_for_reply(b, owner)) {
            ui_state.pending_visit_dialog = Some((event, previous));
        }
    }
    let Some(bid) = ui_state.active_bulletin_id else {
        return;
    };
    let Some(b) = world.bulletins.iter().find(|b| b.id == bid && b.visible_for(owner)) else {
        ui_state.active_bulletin_id = None;
        //备货清单或商人回访倒计时到期时，只跟随同一封信的下一页。
        if let Some(next) = world.bulletins.iter().find(|b| b.continued_from == Some(bid) && b.visible_for(owner)) {
            ui_state.open_bulletin(next, world, owner, actions);
        }
        return;
    };
    //保存和同步的公告保留词条，换语言后按当前客户端重新排版。
    let mut local = b.clone();
    local.title = world.bulletin_text(b, &b.title);
    local.message = world.bulletin_text(b, &b.message);
    if b.kind == BulletinKind::TradeOffer && b.ref_id.is_none()
        && let Some((name, available, required)) = world.return_trade_stock(owner, b.id) {
        let stock = sh_assets::i18n::trf("ui.workshop.in_stock", &[format_args!("{available} / {required}")]);
        local.message.push_str(&format!("\n\n{name}　{stock}"));
    }
    local.speaker_name = b.speaker_name.as_deref().map(|s| world.bulletin_text(b, s));
    local.choices = b.choices.iter().map(|s| world.bulletin_text(b, s)).collect();
    let b = &local;
    let return_trade = b.kind == BulletinKind::TradeOffer && b.ref_id.is_none();
    if b.portrait_path.is_some() || (!b.choices.is_empty() && !return_trade) {
        dialog::draw(ctx, tex, assets, world, b, ui_state, actions);
    } else {
        scroll::draw(ctx, tex, assets, world, b, ui_state, actions);
    }
}
