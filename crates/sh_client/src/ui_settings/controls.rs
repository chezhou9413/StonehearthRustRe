use egui::{Context, Ui, vec2};
use winit::keyboard::{KeyCode, ModifiersState};

use super::{AssetDatabase, GameSettings, UiActions, UiState, UiTextures, skin_button, window_content};
use crate::settings::hotkeys::{BUILD, Binding, GLOBAL, combination};

//只在玩家确认后替换冲突项，设置窗口取消时一并丢弃。
#[derive(Clone, Debug)]
pub(crate) struct Capture {
    row: Binding,
    alternate: bool,
    conflict: Option<String>,
}

//清空时保留空值，避免读档时重新使用默认组合键。
fn assign(settings: &mut GameSettings, row: Binding, alternate: bool, combo: String) {
    let keys = if alternate { &mut settings.secondary_hotkeys } else { &mut settings.hotkeys };
    keys.insert(row.0.to_owned(), combo);
}

//同一指令的主键和备用键互换时只保留一个位置。
fn commit(settings: &mut GameSettings, edit: &Capture, combo: String, replace: bool) {
    if !combo.is_empty() {
        for &row in GLOBAL.iter().chain(BUILD) {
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
pub(crate) fn capture(state: &mut UiState, code: KeyCode, mods: ModifiersState) {
    if code == KeyCode::Escape {
        state.hotkey_capturing = None;
        return;
    }
    let Some(edit) = &mut state.hotkey_capturing else { return };
    if edit.conflict.is_some() { return; }
    let draft = state.settings_draft.as_mut().expect("正在录制按键的设置页必须有草稿");
    let combo = if matches!(code, KeyCode::Backspace | KeyCode::Delete) { String::new() }
        else if let Some(key) = combination(code, mods) { key } else { return };
    if GLOBAL.iter().chain(BUILD).any(|&row| row.0 != edit.row.0 && draft.matches_key(row, &combo)) {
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
    for (title, rows) in [("常用指令", GLOBAL), ("建筑设计器", BUILD)] {
        egui::Grid::new(title).spacing(vec2(10.0, 5.0)).show(ui, |ui| {
            ui.strong(title);
            ui.label("主键");
            ui.label("备用键");
            ui.end_row();
            for &row in rows {
                ui.label(row.1);
                for alt in [false, true] {
                    let active = state.hotkey_capturing.as_ref().is_some_and(|edit| edit.row.0 == row.0 && edit.alternate == alt);
                    let key = draft.binding(row, alt);
                    let label = if active { "等待按键" } else if key.is_empty() { "未设置" } else { key };
                    let response = skin_button(ui, tex, assets, label, vec2(width, 29.0), active);
                    if response.clicked() {
                        state.hotkey_capturing = Some(Capture { row, alternate: alt, conflict: None });
                        actions.small_click = true;
                    }
                }
                ui.end_row();
            }
        });
    }
    if skin_button(ui, tex, assets, "恢复默认键位", vec2(150.0, 30.0), false).clicked() {
        draft.hotkeys = GameSettings::default_hotkeys();
        draft.secondary_hotkeys.clear();
        state.hotkey_capturing = None;
        actions.small_click = true;
    }
}

//原版冲突弹窗允许替换、保留两边或取消这次录制。
pub(super) fn dialog(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, draft: &mut GameSettings,
                     state: &mut UiState, actions: &mut UiActions) {
    let Some(edit) = &state.hotkey_capturing else { return };
    let title = format!("{} · {}", edit.row.1, if edit.alternate { "备用键" } else { "主键" });
    let size = vec2(524.0, 270.0).min(ctx.screen_rect().size());
    let mut finished = false;
    let result = egui::Modal::new("assign_hotkey".into()).frame(egui::Frame::NONE).show(ctx, |ui| {
        window_content(ui, tex, assets, &title, size, false, |ui, tex| {
            if let Some(combo) = &edit.conflict {
                let names: Vec<_> = GLOBAL.iter().chain(BUILD)
                    .filter(|&&r| r.0 != edit.row.0 && draft.matches_key(r, combo)).map(|r| r.1).collect();
                ui.label(format!("{combo} 已用于{}", names.join("、")));
                ui.label("保留时，建筑设计器会优先响应当前工具可用的指令。");
            } else {
                ui.label("请按字母、数字、逗号、句号、F1 至 F10 或翻页键。可同时按住 Ctrl、Alt 或 Shift。");
                ui.label("按退格键或 Delete 清空，按 Esc 取消。Ctrl+Z 和 Ctrl+Y 留给撤销和重做。");
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let button = vec2(((ui.available_width() - 20.0) / 3.0).clamp(1.0, 130.0), 39.0);
                if let Some(combo) = &edit.conflict {
                    for (label, replace) in [("替换旧键位", true), ("同时保留", false)] {
                        if skin_button(ui, tex, assets, label, button, false).clicked() {
                            commit(draft, edit, combo.clone(), replace);
                            finished = true;
                        }
                    }
                } else if skin_button(ui, tex, assets, "清空", button, false).clicked() {
                    assign(draft, edit.row, edit.alternate, String::new());
                    finished = true;
                }
                finished |= skin_button(ui, tex, assets, "取消", button, false).clicked();
            });
        });
    });
    if finished || result.should_close() {
        state.hotkey_capturing = None;
        actions.small_click = true;
    }
}
