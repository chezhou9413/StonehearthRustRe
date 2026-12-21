use sh_assets::i18n::{self as lang, ExpectText as _};
use egui::{Context, Ui, vec2};
use winit::keyboard::{KeyCode, ModifiersState};

use super::{AssetDatabase, GameSettings, UiActions, UiState, UiTextures, skin_button, window_content};
use crate::settings::hotkeys::{Binding, GROUPS, bindings, combination, modifier};

//只在玩家确认后替换冲突项，设置窗口取消时一并丢弃。
#[derive(Clone, Debug)]
pub(crate) struct Capture {
    row: Binding,
    alternate: bool,
    conflict: Option<String>,
    pending_modifier: Option<KeyCode>,
}

//地图和漫步分开处理，同一个方向键可在两个视角中独立设置。
fn overlaps(a: Binding, b: Binding) -> bool {
    a.0.starts_with("walk:") == b.0.starts_with("walk:")
        || matches!(a.0, "back" | "walk") || matches!(b.0, "back" | "walk")
}

//清空时保留空值，避免读档时重新使用默认组合键。
fn assign(settings: &mut GameSettings, row: Binding, alternate: bool, combo: String) {
    let keys = if alternate { &mut settings.secondary_hotkeys } else { &mut settings.hotkeys };
    keys.insert(row.0.to_owned(), combo);
}

//同一指令的主键和备用键互换时只保留一个位置。
fn commit(settings: &mut GameSettings, edit: &Capture, combo: String, replace: bool) {
    if !combo.is_empty() {
        for row in bindings().filter(|&row| overlaps(row, edit.row)) {
            if !replace && row.0 != edit.row.0 { continue; }
            for alt in [false, true] {
                if settings.binding(row, alt).eq_ignore_ascii_case(&combo) {
                    assign(settings, row, alt, String::new());
                }
            }
        }
    }
    assign(settings, edit.row, edit.alternate, combo);
}

//只处理开始录制后新按下的物理键，按住不放的旧按键不会被录入。
pub(crate) fn capture(state: &mut UiState, code: KeyCode, mods: ModifiersState, pressed: bool) {
    let Some(edit) = &mut state.hotkey_capturing else { return };
    if edit.conflict.is_some() { return; }
    if pressed && modifier(code) {
        edit.pending_modifier = Some(code);
        return;
    }
    if !pressed && edit.pending_modifier != Some(code) { return; }
    edit.pending_modifier = None;
    let draft = state.settings_draft.as_mut().expect_text("ui.settings.draft_required_record_key_binding");
    let combo = combination(code, mods);
    if bindings().any(|row| row.0 != edit.row.0 && overlaps(row, edit.row) && draft.matches_key(row, &combo)) {
        edit.conflict = Some(combo);
        return;
    }
    commit(draft, edit, combo, false);
    state.hotkey_capturing = None;
}

//每项提供两个独立的录制按钮，旋转键也用于独立家具。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, draft: &mut GameSettings,
                   state: &mut UiState, actions: &mut UiActions) {
    let width = ((ui.available_width() - 156.0) * 0.5).clamp(55.0, 164.0);
    for &(title, rows) in GROUPS {
        egui::Grid::new(title).spacing(vec2(10.0, 5.0)).show(ui, |ui| {
            ui.strong(lang::tr(title));
            ui.label(lang::tr("ui.settings.primary"));
            ui.label(lang::tr("ui.settings.secondary"));
            ui.end_row();
            for &row in rows {
                ui.label(lang::tr(row.1));
                for alt in [false, true] {
                    let active = state.hotkey_capturing.as_ref().is_some_and(|edit| edit.row.0 == row.0 && edit.alternate == alt);
                    let key = draft.binding(row, alt);
                    let label = if active { lang::tr("ui.settings.press_key") } else if key.is_empty() { lang::tr("ui.settings.unbound") } else { key };
                    let response = skin_button(ui, tex, assets, label, vec2(width, 29.0), active);
                    if response.clicked() {
                        state.hotkey_capturing = Some(Capture { row, alternate: alt, conflict: None, pending_modifier: None });
                        actions.small_click = true;
                    }
                }
                ui.end_row();
            }
        });
    }
    if skin_button(ui, tex, assets, lang::tr("ui.settings.restore_default_bindings"), vec2(150.0, 30.0), false).clicked() {
        draft.hotkeys = GameSettings::default_hotkeys();
        draft.secondary_hotkeys = GameSettings::default_secondary_hotkeys();
        state.hotkey_capturing = None;
        actions.small_click = true;
    }
}

//冲突弹窗允许替换、保留两边或取消这次录制。
pub(super) fn dialog(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, draft: &mut GameSettings,
                     state: &mut UiState, actions: &mut UiActions) {
    let Some(edit) = &state.hotkey_capturing else { return };
    let title = format!("{} · {}", lang::tr(edit.row.1), if edit.alternate { lang::tr("ui.settings.secondary") } else { lang::tr("ui.settings.primary") });
    let size = vec2(524.0, 270.0).min(ctx.screen_rect().size());
    let mut finished = false;
    let result = egui::Modal::new("assign_hotkey".into()).frame(egui::Frame::NONE).show(ctx, |ui| {
        window_content(ui, tex, assets, &title, size, false, |ui, tex| {
            if let Some(combo) = &edit.conflict {
                let names: Vec<_> = bindings()
                    .filter(|&r| r.0 != edit.row.0 && overlaps(r, edit.row) && draft.matches_key(r, combo))
                    .map(|r| lang::tr(r.1)).collect();
                ui.label(lang::trf("ui.settings.already_bound", &[format_args!("{combo}"), format_args!("{}", names.join(lang::tr("ui.common.list_separator")))]));
                ui.label(lang::tr("ui.settings.keep_both_bindings_building_designer"));
            } else {
                ui.label(lang::tr("ui.settings.keys.capture"));
                ui.label(lang::tr("ui.settings.keys.modifier"));
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let button = vec2(((ui.available_width() - 20.0) / 3.0).clamp(1.0, 130.0), 39.0);
                if let Some(combo) = &edit.conflict {
                    for (label, replace) in [(lang::tr("ui.settings.replace_existing_binding"), true), (lang::tr("ui.settings.keep_both"), false)] {
                        if skin_button(ui, tex, assets, label, button, false).clicked() {
                            commit(draft, edit, combo.clone(), replace);
                            finished = true;
                        }
                    }
                } else if skin_button(ui, tex, assets, lang::tr("ui.settings.clear"), button, false).clicked() {
                    assign(draft, edit.row, edit.alternate, String::new());
                    finished = true;
                }
                finished |= skin_button(ui, tex, assets, lang::tr("ui.settings.cancel"), button, false).clicked();
            });
        });
    });
    if finished || result.should_close() {
        state.hotkey_capturing = None;
        actions.small_click = true;
    }
}
