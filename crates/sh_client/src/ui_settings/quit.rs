use sh_assets::i18n as lang;
use egui::{Align, Context, Layout, vec2};
use sh_assets::AssetDatabase;

use crate::ui::{ScreenState, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, fitted_modal, skin_button, skin_button_variant, window_content};

//退出确认保留目的地，取消时仍回到原来的菜单或地图。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum QuitTarget {
    Menu,
    Desktop,
}

//退出前显示居中确认框，本地局内可存档时提供保存后离开与不保存离开选项。
pub fn draw_quit_confirm(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    state: &mut UiState,
    screen: ScreenState,
    actions: &mut UiActions,
    can_save: bool,
) {
    let Some(target) = state.quit_request else {
        return;
    };
    let allow_save = screen == ScreenState::InGame && can_save;
    let busy = state.save_busy || state.quit_saving;
    let (title, question, save_label, accept) = match target {
        QuitTarget::Menu if allow_save => (
            lang::tr("ui.settings.return_title"),
            lang::tr("ui.settings.save_progress_before_returning_main"),
            lang::tr("ui.settings.save_return"),
            lang::tr("ui.settings.return_without_saving"),
        ),
        QuitTarget::Desktop if allow_save => (
            lang::tr("ui.settings.quit_desktop"),
            lang::tr("ui.settings.save_progress_before_quitting"),
            lang::tr("ui.settings.save_quit"),
            lang::tr("ui.settings.quit_without_saving"),
        ),
        QuitTarget::Menu if screen == ScreenState::InGame => {
            (lang::tr("ui.settings.return_title"), lang::tr("ui.settings.returning_main_menu_will_end"), "", lang::tr("ui.settings.return_title"))
        }
        QuitTarget::Menu => (lang::tr("ui.settings.return_title"), lang::tr("ui.settings.returning_main_menu_will_discard"), "", lang::tr("ui.settings.return_title")),
        QuitTarget::Desktop => (lang::tr("ui.settings.quit_desktop"), lang::tr("ui.settings.quit_game"), "", lang::tr("ui.settings.quit_desktop")),
    };
    let status = if state.quit_saving {
        match target {
            QuitTarget::Menu => Some(lang::tr("ui.settings.saving_game_before_returning_main")),
            QuitTarget::Desktop => Some(lang::tr("ui.settings.saving_game_before_quitting")),
        }
    } else if state.save_busy {
        Some(lang::tr("ui.settings.saving_game"))
    } else {
        None
    };
    //窄屏改为纵排，极小窗口交给模态画布等比例缩放。
    let stacked = allow_save && ctx.screen_rect().width() < 520.0;
    let draft = allow_save && !state.active_draft.is_empty();
    let size = if stacked { vec2(388.0, 358.0) } else { vec2(540.0, 244.0) };
    let mut save_and_quit = false;
    let mut confirmed = false;
    let mut cancelled = false;
    let dismiss = fitted_modal(ctx, "quit_confirm", size, |ui, _| {
        window_content(ui, tex, assets, title, size, false, |ui, tex| {
            ui.vertical_centered(|ui| {
                ui.label(status.unwrap_or(question));
                if draft && !busy {
                    ui.colored_label(egui::Color32::GOLD, lang::tr("ui.settings.unsubmitted_building_plans_will_lost"));
                }
                ui.add_space(12.0);
                let layout = if stacked { Layout::top_down(Align::Center) } else { Layout::left_to_right(Align::Center) };
                ui.with_layout(layout, |ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 6.0);
                    let width = if stacked { 226.0 } else { 148.0 };
                    let button = vec2(width, 44.0);
                    if !stacked {
                        let count = if busy { 1.0 } else if allow_save { 3.0 } else { 2.0 };
                        ui.add_space(((ui.available_width() - (width + 10.0) * count + 10.0) * 0.5).max(0.0));
                    }
                    if !busy {
                        if allow_save {
                            save_and_quit = skin_button_variant(ui, tex, assets, save_label, button, SkinButtonStyle::Green).clicked();
                        }
                        confirmed = skin_button_variant(ui, tex, assets, accept, button, SkinButtonStyle::Warn).clicked();
                    }
                    let cancel = if state.quit_saving { lang::tr("ui.settings.stay_game") } else { lang::tr("ui.settings.cancel") };
                    cancelled = skin_button(ui, tex, assets, cancel, button, false).clicked();
                });
            });
        });
    });
    if save_and_quit {
        actions.save_before_quit = true;
        actions.small_click = true;
    } else if confirmed || cancelled || dismiss {
        actions.back_to_menu = confirmed && target == QuitTarget::Menu;
        actions.exit_app = confirmed && target == QuitTarget::Desktop;
        state.quit_saving = false;
        state.quit_request = None;
        actions.closed_menu = true;
    }
}
