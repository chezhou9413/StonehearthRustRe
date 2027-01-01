use super::*;
use crate::{ui_assets::UiTextures, ui_game_skin::{checkbox, skin_button}};
use egui::{Align, Color32, ComboBox, Layout, RichText, ScrollArea, TextEdit, Ui, vec2};

//公开内容与私密材料各自滚动，标题始终标明可见范围。
fn section(ui: &mut Ui, key: &'static str, color: Color32, contents: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(Color32::from_black_alpha(52))
        .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(46, 33, 27))).inner_margin(16)
        .show(ui, |ui| {
            ui.heading(RichText::new(tr(key)).color(color));
            ui.spacing_mut().item_spacing = vec2(10., 9.);
            ScrollArea::vertical().id_salt(key).auto_shrink([false, false]).show(ui, contents);
        });
}

impl Feedback {
    //左栏编辑报告和公开附件，右栏核对联系方式与诊断资料。
    pub(super) fn form(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, source: &Source) {
        ui.columns(2, |cols| {
            if cols[0].is_enabled() {
                let dropped = cols[0].input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
                let public = cols[0].rect_contains_pointer(cols[0].max_rect());
                self.attach(dropped, !public);
            }
            section(&mut cols[0], "ui.feedback.public", Color32::from_rgb(255, 213, 102), |ui| {
                self.details(ui, tex, assets, source.playing);
            });
            section(&mut cols[1], "ui.feedback.private", Color32::from_rgb(170, 218, 244), |ui| {
                self.diagnostics(ui, tex, assets, source);
            });
        });
    }

    //问题和建议各占一行，按钮平分栏宽，不随中英文标签长度换行。
    fn categories(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase) {
        let width = (ui.available_width() - 2. * ui.spacing().item_spacing.x) / 3.;
        for row in Kind::ALL.chunks(3) {
            ui.horizontal(|ui| {
                for &kind in row {
                    if skin_button(ui, tex, assets, kind.label(), vec2(width, 38.), self.preset.kind == kind).clicked() {
                        self.preset.kind = kind;
                    }
                }
            });
        }
        if self.preset.kind == Kind::Mod {
            let selected = if self.preset.related.is_empty() { tr("ui.feedback.related") } else { &self.preset.related };
            ComboBox::from_id_salt("related_mod").width(ui.available_width()).truncate().selected_text(selected).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.preset.related, String::new(), tr("ui.feedback.related"));
                for m in &assets.resources.active_mods {
                    ui.selectable_value(&mut self.preset.related, m.namespace.clone(), format!("{}  {}", m.namespace, m.version));
                }
            });
        }
    }

    //补充只填写新内容，原分类和原描述保持不变。
    fn details(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, playing: bool) {
        let (title, hint) = if let Some(s) = &self.supplement {
            ui.strong(tr("ui.feedback.request"));
            ui.add(egui::Label::new(&s.note).wrap().selectable(true));
            ("ui.feedback.extra_text", "ui.feedback.extra_hint")
        } else {
            self.categories(ui, tex, assets);
            ("ui.feedback.description", "ui.feedback.hint")
        };
        ui.horizontal(|ui| {
            ui.strong(tr(title));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.small(format!("{} / 2800", self.draft.description.chars().count()));
            });
        });
        ui.add(TextEdit::multiline(&mut self.draft.description).hint_text(tr(hint))
            .char_limit(2800).desired_rows(6).margin(10).desired_width(f32::INFINITY));
        ui.horizontal_wrapped(|ui| {
            #[cfg(windows)]
            if skin_button(ui, tex, assets, tr("ui.feedback.add"), vec2(162., 37.), false).clicked() {
                self.picker = Some(thread::spawn(|| materials::choose(false).map(|paths| (paths, false))));
            }
            if playing {
                ui.add_enabled_ui(self.draft.attachments.len() < 12, |ui| {
                    if skin_button(ui, tex, assets, tr("ui.feedback.frame"), vec2(159., 37.), false).clicked() {
                        self.capture = true;
                    }
                });
            }
            ui.small(tr("ui.feedback.drag"));
        });
        self.media(ui, true);
        ui.small(tr("ui.feedback.formats"));
    }

    //旧反馈用原联系方式验证，补充时不覆盖新反馈预设。
    fn contact_field(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase) {
        ui.horizontal(|ui| {
            if self.supplement.is_some() {
                ui.strong(tr("ui.feedback.original_contact"));
                return;
            }
            ui.strong(tr("ui.feedback.contact"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if skin_button(ui, tex, assets, tr("ui.feedback.forget"), vec2(116., 33.), false).clicked() {
                    let cleared = Preset { ids: self.preset.ids.clone(), receipts: self.preset.receipts.clone(),
                        ..Default::default() };
                    match cleared.write() {
                        Err(e) => self.notice = e.to_string(),
                        Ok(()) => {
                            self.preset = cleared;
                            self.notice = tr("ui.feedback.forgotten").into();
                        }
                    }
                }
            });
        });
        //录制复现步骤时，避免把记住的联系方式一同录入公开视频。
        let contact_id = ui.make_persistent_id("feedback_contact");
        let editing = ui.memory(|m| m.has_focus(contact_id));
        let contact = match &mut self.supplement { Some(s) => &mut s.contact, None => &mut self.preset.contact };
        ui.add(TextEdit::singleline(contact).id(contact_id).password(!editing)
            .desired_width(f32::INFINITY).margin(9).char_limit(254).hint_text(tr("ui.feedback.contact_hint")));
        ui.small(tr(if self.supplement.is_some() { "ui.feedback.verify_contact" } else { "ui.feedback.remember" }));
        ui.separator();
    }

    //性能分类优先展示可选报告。
    fn diagnostics(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, source: &Source) {
        if self.needs_contact() { self.contact_field(ui, tex, assets); }
        #[cfg(windows)]
        if skin_button(ui, tex, assets, tr("ui.feedback.add_file"), vec2(186., 37.), false).clicked() {
            self.picker = Some(thread::spawn(|| materials::choose(true).map(|paths| (paths, true))));
        }
        ui.small(tr("ui.feedback.private_files"));
        self.file_list(ui, true, true);
        ui.separator();
        ui.label(tr("ui.feedback.auto"));
        if self.kind() == Kind::Performance { self.reports(ui, tex, assets); }
        if checkbox(ui, tex, assets, tr("ui.feedback.previous"), &mut self.draft.previous).changed() { self.load_log(); }
        if self.log.is_empty() { ui.colored_label(Color32::GOLD, tr("ui.feedback.missing_log")); }
        ui.horizontal(|ui| {
            ui.label(tr("ui.feedback.save"));
            let selected = if self.draft.slot.is_empty() { tr("ui.feedback.no_save") } else { &self.draft.slot };
            ComboBox::from_id_salt("feedback_slot").width(ui.available_width()).truncate().selected_text(selected).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.draft.slot, String::new(), tr("ui.feedback.no_save"));
                for name in &self.slots {
                    if ui.selectable_value(&mut self.draft.slot, name.clone(), name).clicked() { self.draft.live = false; }
                }
            });
        });
        if let Some(world) = source.world {
            ui.horizontal_wrapped(|ui| {
                if checkbox(ui, tex, assets, tr("ui.feedback.live"), &mut self.draft.live).changed() { self.draft.slot.clear(); }
                ui.small(format!("{} · {} {}", world.town_name, tr("ui.feedback.day"), world.calendar.total_day()));
            });
        } else if source.playing { ui.small(tr("ui.feedback.no_live")); }
        if self.kind() != Kind::Performance { self.reports(ui, tex, assets); }
    }

    //两项材料独立选择，缺失时显示具体原因。
    fn reports(&mut self, ui:&mut Ui, tex:&mut UiTextures, assets:&AssetDatabase) {
        for (i,item) in self.available.iter().enumerate() {
            ui.horizontal_wrapped(|ui|{
                ui.add_enabled_ui(item.is_ok(),|ui|{
                    let label = if i==0 { "ui.feedback.stress" } else { "ui.feedback.profile" };
                    checkbox(ui,tex,assets,tr(label),&mut self.draft.checked[i]);
                });
                ui.small(match item { Ok(m)=>&m.label, Err(e)=>e });
            });
        }
    }

    //只在确认后公开媒体，缩略图点击即可放大检查。
    fn media(&mut self, ui:&mut Ui, edit:bool) {
        if let Some(frame) = &self.draft.frame {
            let tex = &frame.preview;
            let size = tex.size_vec2();
            let mut remove = false;
            ui.horizontal_wrapped(|ui|{
                let fit = if edit { size*(86./size.y).min(150./size.x) } else {size};
                if ui.add(egui::ImageButton::new((tex.id(),fit))).clicked() { self.preview = edit; }
                if edit {
                    ui.vertical(|ui| {
                        ui.label(format!("{} · {:.1} MiB",tr("ui.feedback.scene"),frame.data.len() as f64/materials::MIB as f64));
                        remove = ui.button(tr("ui.feedback.remove")).clicked();
                    });
                }
            });
            if remove { self.draft.frame=None; self.draft.nonce=None; }
        }
        self.file_list(ui, false, edit);
    }

    //编辑和确认页面采用相同的分栏规则，私密文件不会出现在公示摘要里。
    fn file_list(&mut self, ui: &mut Ui, private: bool, edit: bool) {
        self.draft.attachments.retain(|file|{
            if (file.kind == "file") != private { return true; }
            let mut keep = true;
            ui.push_id(&file.path, |ui| {
                ui.horizontal_wrapped(|ui|{
                    ui.label(file.path.file_name().unwrap().to_string_lossy());
                    ui.small(format!("{:.1} KiB", file.size as f64 / 1024.));
                    if edit { keep = !ui.link(tr("ui.feedback.remove")).clicked(); }
                });
            });
            keep
        });
    }

    //按公开范围分组展示本次实际选中的材料。
    pub(super) fn review(&mut self, ui:&mut Ui) {
        ui.strong(tr("ui.feedback.public"));
        ui.label(self.summary());
        self.media(ui,false);
        ui.separator();
        ui.strong(tr("ui.feedback.private"));
        if !self.contact().is_empty() { ui.label(format!("{}  ••••••", tr("ui.feedback.contact"))); }
        self.file_list(ui, true, false);
        if self.draft.live { ui.label(tr("ui.feedback.live")); }
        if !self.draft.slot.is_empty() { ui.label(&self.draft.slot); }
        for (item,on) in self.available.iter().zip(self.draft.checked) {
            if on && let Ok(m) = item {
                for (_,p) in &m.paths { ui.label(p.file_name().unwrap().to_string_lossy()); }
            }
        }
        ui.label(self.environment.as_deref().unwrap());
        ui.monospace(&self.log);
    }
}
