use super::*;
use crate::build_editor::import::{Entry, ImportAction, TemplateImport};
use egui::{Label, RichText, Ui, vec2};

//导入前逐项确认，错误信息保留在对应文件旁边。
pub(super) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, state: &mut UiState,
    actions: &mut UiActions, mut picker: Box<TemplateImport>) {
    actions.clicked_ui = true;
    let size = vec2(672.0, 520.0);
    let mut close = false;
    let mut cancel_clicked = false;
    let mut save = false;
    let dismissed = fitted_modal(ctx, "import_building_templates", size, |ui, _| {
        close = window_content(ui, tex, assets, lang::tr("ui.build_templates.import_title"), size, true, |ui, tex| {
            let body = ui.available_rect_before_wrap();
            let field = Rect::from_min_size(body.min, vec2(body.width() - 102.0, 32.0));
            let refresh = Rect::from_min_size(field.right_top() + vec2(6.0, 0.0), vec2(96.0, 32.0));
            let mut scan = false;
            if let Some(path) = ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone())) {
                picker.source = path.display().to_string();
                scan = true;
            }
            skin::region(ui, field, |ui| {
                let response = ui.add_sized(field.size(), egui::TextEdit::singleline(&mut picker.source)
                    .hint_text(lang::tr("ui.build_templates.import_path")).desired_width(field.width()));
                if response.changed() {
                    picker.entries.clear();
                    picker.error = None;
                }
                scan |= response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                response.on_hover_text(&picker.source);
            });
            skin::region(ui, refresh, |ui| {
                scan |= paper_btn(ui, lang::tr("ui.build_templates.import_scan"), false, refresh.size()).clicked();
            });
            if scan { picker.scan(&state.saved_templates); }
            let footer = body.with_min_y(body.bottom() - 44.0);
            let options = body.with_min_y(field.bottom() + 5.0).with_max_y(field.bottom() + 35.0);
            let list = body.with_min_y(options.bottom() + 4.0).with_max_y(footer.top() - 10.0);
            ui.painter().rect_filled(list, 2.0, Color32::from_rgb(36, 32, 29));
            let available = picker.entries.iter().filter(|e| e.status.is_none()).count();
            let mut all = available > 0 && picker.entries.iter().all(|e| e.status.is_some() || e.selected);
            skin::region(ui, options, |ui| {
                ui.horizontal(|ui| {
                    if ui.add_enabled(available > 0, egui::Checkbox::new(&mut all, lang::tr("ui.build_templates.import_all"))).changed() {
                        for e in &mut picker.entries { e.selected = all && e.status.is_none(); }
                    }
                    ui.separator();
                    ui.label(lang::tr("ui.build_templates.import_tip"));
                });
            });
            skin::region(ui, list.shrink(6.0), |ui| {
                if let Some(reason) = &picker.error {
                    ui.colored_label(Color32::GOLD, reason);
                } else if picker.entries.is_empty() {
                    ui.label(lang::tr("ui.build_templates.import_path"));
                } else {
                    egui::ScrollArea::vertical().id_salt("original_templates")
                        .show_rows(ui, 36.0, picker.entries.len(), |ui, range| {
                            for i in range { row(ui, &mut picker.entries[i]); }
                        });
                }
            });
            let selected = picker.entries.iter().filter(|e| e.selected).count();
            let accept = footer.with_min_x(footer.right() - 176.0);
            let cancel = Rect::from_min_size(footer.min, vec2(128.0, 44.0));
            skin::region(ui, cancel, |ui| {
                cancel_clicked = skin_button_variant(ui, tex, assets, lang::tr("ui.build_templates.import_close"),
                    cancel.size(), SkinButtonStyle::Metal).clicked();
            });
            skin::region(ui, accept, |ui| {
                let label = lang::trf("ui.build_templates.import_selected", &[format_args!("{selected}")]);
                save = ui.add_enabled_ui(selected != 0, |ui| {
                    skin_button_variant(ui, tex, assets, &label, accept.size(), SkinButtonStyle::Green)
                }).inner.clicked();
            });
        });
    });
    if dismissed || close || cancel_clicked { actions.closed_menu = true; }
    else if save { actions.import_templates = Some(ImportAction::Save(picker)); }
    else { state.build_confirmation = Some(BuildConfirmation::Import(picker)); }
}

//保留原始文件名便于区分同名蓝图，较长的路径和诊断悬停查看。
fn row(ui: &mut Ui, entry: &mut Entry) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let tick = rect.with_max_x(rect.left() + 26.0);
    let left = tick.right() + 6.0;
    let name = rect.with_min_x(left).with_max_x(left + 236.0);
    let detail = rect.with_min_x(name.right() + 6.0);
    skin::region(ui, tick, |ui| {
        ui.add_enabled(entry.status.is_none(), egui::Checkbox::without_text(&mut entry.selected));
    });
    let (label, color) = match &entry.status {
        Some(Ok(())) => (lang::tr("ui.build_templates.import_exists").to_owned(), Color32::LIGHT_GREEN),
        Some(Err(reason)) => (reason.clone(), Color32::LIGHT_RED),
        None => (entry.path.file_name().unwrap_or_default().to_string_lossy().into_owned(), Color32::LIGHT_GRAY),
    };
    let tip = format!("{}\n{}\n{label}", entry.name, entry.path.display());
    let mut clicked = false;
    for (area, text, color) in [(name, &entry.name, Color32::WHITE), (detail, &label, color)] {
        let response = ui.put(area, Label::new(RichText::new(text).color(color)).truncate().selectable(false).sense(Sense::click()));
        clicked |= response.on_hover_text(&tip).clicked();
    }
    if clicked && entry.status.is_none() { entry.selected = !entry.selected; }
}
