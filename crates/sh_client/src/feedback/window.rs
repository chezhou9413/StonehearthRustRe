use super::{Feedback, Source, Tab, report::SITE};
use crate::{ui::UiActions, ui_assets::UiTextures, ui_game_skin::{
    SkinButtonStyle, fitted_modal, skin_button, skin_button_variant, window_content,
}};
use egui::{Align, Color32, Context, FontId, Layout, Response, ScrollArea, TextStyle, Ui, vec2};
use sh_assets::{AssetDatabase, i18n::{tr, trf}};
use std::sync::atomic::Ordering;

//交给 Windows 处理 HTTPS 协议关联，避免直接启动需要提升权限的浏览器进程。
#[cfg(windows)]
fn open_browser(url: &str) -> std::io::Result<()> {
    use windows_sys::Win32::UI::{
        Shell::{SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::SW_SHOWNORMAL,
    };
    let target: Vec<_> = url.encode_utf16().chain([0]).collect();
    //空动词使用系统默认操作，地址缓冲区在调用返回前保持有效。
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI,
        lpFile: target.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..unsafe { std::mem::zeroed() }
    };
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

//公示、详情和原图只拼接固定站点及数字编号，失败时保留可选中的完整地址。
pub(super) fn web_link(button: Response, path: impl std::fmt::Display, notice: &mut String) {
    if !button.clicked() { return; }
    let url = format!("{SITE}{path}");
    #[cfg(windows)]
    if let Err(err) = open_browser(&url) {
        *notice = trf("ui.feedback.browser_failed", &[format_args!("{err}"), format_args!("{url}")]);
    }
    #[cfg(not(windows))]
    {
        let _ = notice;
        button.ctx.open_url(egui::OpenUrl::new_tab(url));
    }
}

//状态文字允许选中复制，较长的错误信息在原位滚动。
pub(super) fn message(ui: &mut Ui, text: &str) {
    if text.is_empty() { return; }
    ScrollArea::vertical().id_salt("feedback_notice").min_scrolled_height(0.).max_height(64.).show(ui, |ui| {
        ui.add(egui::Label::new(egui::RichText::new(text).color(Color32::GOLD)).wrap().selectable(true));
    });
}

impl Feedback {
    //主菜单、局内按钮和快捷键共用同一份草稿与上传状态。
    pub fn draw(&mut self, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
        actions: &mut UiActions, source: Source, snapshot: impl FnOnce() -> String) {
        self.receive(ctx);
        if self.environment.is_none() && self.issue.is_none() { self.prepare(&source, assets, snapshot); }
        let size = if self.issue.is_some() { vec2(620., 330.) } else { vec2(1080., 764.) };
        let mut close = false;
        let dismissed = fitted_modal(ctx, "player_feedback", size, |ui, _| {
            let closed = window_content(ui, tex, assets, tr("ui.feedback.title"), size, true, |ui, tex| {
                ui.spacing_mut().item_spacing = vec2(14., 10.);
                ui.spacing_mut().button_padding = vec2(8., 5.);
                for (style, size) in [(TextStyle::Body, 16.), (TextStyle::Button, 16.), (TextStyle::Small, 14.)] {
                    ui.style_mut().text_styles.insert(style, FontId::proportional(size));
                }
                if let Some((number, appended)) = self.issue {
                    close = self.receipt(ui, tex, assets, number, appended);
                    return;
                }
                let busy = self.upload.is_some() || self.encode.is_some() || self.capture || self.picker.is_some();
                ui.add_enabled_ui(!busy, |ui| self.tabs(ui, tex, assets));
                if self.tab != Tab::Form {
                    if let Some(request) = self.board.draw(ui, tex, assets, (self.tab == Tab::Mine).then_some(&self.preset.ids)) {
                        self.begin_supplement(request);
                    }
                    return;
                }
                ui.add_enabled_ui(!busy, |ui| {
                    //为公开提示、操作栏和上传进度留位，附件数量不影响提交按钮位置。
                    let body = vec2(ui.available_width(), ui.available_height() - 132.);
                    ui.allocate_ui(body, |ui| {
                        if self.preview {
                            ScrollArea::vertical().id_salt("feedback_preview").auto_shrink([false, false])
                                .show(ui, |ui| self.review(ui));
                        } else {
                            self.form(ui, tex, assets, &source);
                        }
                    });
                    ui.label(tr("ui.feedback.privacy"));
                    self.footer(ui, tex, assets, &source);
                });
                if self.upload.is_some() {
                    let progress = self.progress.load(Ordering::Relaxed) as f32 / 100.;
                    ui.add(egui::ProgressBar::new(progress).show_percentage().animate(true));
                } else if busy {
                    ui.spinner();
                } else {
                    message(ui, &self.notice);
                }
            });
            close |= closed;
        });
        if close || dismissed {
            self.open = false;
            self.environment = None;
            self.issue = None;
            self.preview = false;
            self.tab = Tab::Form;
            actions.closed_menu = true;
        }
    }

    //左侧切换页面，右侧只保留一组站外操作。
    fn tabs(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            if let Some(s) = &self.supplement {
                ui.heading(format!("{}  #{}", tr("ui.feedback.supplement"), s.id));
                if skin_button(ui, tex, assets, tr("ui.feedback.cancel_supplement"), vec2(168., 42.), false).clicked() {
                    self.cancel_supplement();
                }
            } else {
                for (tab, key) in [(Tab::Form, "ui.feedback.compose"), (Tab::Public, "ui.feedback.board"), (Tab::Mine, "ui.feedback.mine")] {
                    let text = if tab == Tab::Mine && self.needs_info() { tr("ui.feedback.mine_request") } else { tr(key) };
                    if skin_button(ui, tex, assets, text, vec2(160., 42.), self.tab == tab).clicked() && self.tab != tab {
                        self.tab = tab;
                        if tab != Tab::Form {
                            self.board.refresh((tab == Tab::Mine).then_some(&self.preset.ids), 0);
                        }
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let notice = if self.tab == Tab::Form { &mut self.notice } else { &mut self.board.notice };
                let site = skin_button_variant(ui, tex, assets, tr("ui.feedback.site"), vec2(158., 38.), SkinButtonStyle::Blue);
                web_link(site.on_hover_text(SITE), "/", notice);
                if skin_button(ui, tex, assets, tr("ui.feedback.copy_url"), vec2(112., 38.), false).clicked() {
                    ui.ctx().copy_text(SITE.to_owned());
                    *notice = tr("ui.feedback.url_copied").into();
                }
            });
        });
    }

    //编辑与预览共用操作栏，提交按钮始终在最右侧。
    fn footer(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, source: &Source) {
        ui.horizontal(|ui| {
            let key = if self.preview { "ui.feedback.back" } else { "ui.feedback.preview" };
            if skin_button(ui, tex, assets, tr(key), vec2(154., 44.), false).clicked() { self.preview = !self.preview; }
            if skin_button(ui, tex, assets, tr("ui.feedback.copy"), vec2(178., 44.), false).clicked() {
                ui.ctx().copy_text(self.summary());
                self.notice = tr("ui.feedback.copied").into();
            }
            if skin_button(ui, tex, assets, tr("ui.feedback.export"), vec2(209., 44.), false).clicked() {
                self.notice = match self.report(assets).export(&self.summary()) {
                    Ok(path) => trf("ui.feedback.saved", &[format_args!("{}", path.display())]),
                    Err(e) => format!("{} {e}", tr("ui.feedback.export_failed")),
                };
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let text = if self.supplement.is_some() { "ui.feedback.send_supplement" } else { "ui.feedback.send" };
                if skin_button_variant(ui, tex, assets, tr(text), vec2(200., 46.), SkinButtonStyle::Green).clicked()
                    && let Err(e) = self.submit(assets, source) { self.notice = e; }
            });
        });
    }

    //回执可以直接跳到对应网页或本机的提交记录。
    fn receipt(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, number: u64, appended: bool) -> bool {
        let mut done = false;
        ui.vertical_centered(|ui| {
            ui.add_space(10.);
            let key = if appended { "ui.feedback.supplement_sent" } else { "ui.feedback.sent" };
            ui.heading(format!("{}  #{number}", tr(key)));
            let view = skin_button_variant(ui, tex, assets, tr("ui.feedback.view"), vec2(178., 40.), SkinButtonStyle::Blue);
            web_link(view, format_args!("/#{number}"), &mut self.notice);
            ui.horizontal(|ui| {
                if skin_button(ui, tex, assets, tr("ui.feedback.copy_id"), vec2(175., 44.), false).clicked() {
                    ui.ctx().copy_text(format!("#{number}"));
                }
                if skin_button(ui, tex, assets, tr("ui.feedback.mine"), vec2(178., 44.), false).clicked() {
                    self.issue = None;
                    self.tab = Tab::Mine;
                    self.board.refresh(Some(&self.preset.ids), 0);
                }
                done = skin_button(ui, tex, assets, tr("ui.feedback.done"), vec2(170., 44.), true).clicked();
            });
            message(ui, &self.notice);
        });
        done
    }
}
