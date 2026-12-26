mod report;

use std::thread::{self, JoinHandle};

use egui::{Color32, Context, ScrollArea, TextEdit, Ui, vec2};
use serde::Serialize;
use sh_assets::{AssetDatabase, i18n::{tr, trf}, logger};

use crate::ui::UiActions;
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, checkbox, fitted_modal, skin_button, skin_button_variant, window_content};
pub(crate) use report::environment;
use report::{ISSUES, Report, redact, tail};

pub(crate) const GROUP: &str = "386067624";

//分类使用固定英文标识，界面和离线报告采用当前语言。
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    #[default]
    Bug,
    Crash,
    Performance,
    Multiplayer,
    Mod,
    Suggestion,
}

impl Kind {
    //按钮与报告标题共用分类名称。
    fn label(self) -> &'static str {
        tr(match self {
            Self::Bug => "ui.feedback.bug",
            Self::Crash => "ui.feedback.crash",
            Self::Performance => "ui.feedback.performance",
            Self::Multiplayer => "ui.feedback.multiplayer",
            Self::Mod => "ui.feedback.mods",
            Self::Suggestion => "ui.feedback.suggestion",
        })
    }
}

//只在打开窗口时采集一次环境与日志，失败或关闭窗口时保留草稿。
#[derive(Default)]
pub(crate) struct Feedback {
    pub open: bool,
    kind: Kind,
    description: String,
    environment: Option<String>,
    log: Option<String>,
    attach_log: bool,
    attach_environment: bool,
    preview: Option<Report>,
    notice: String,
    upload: Option<JoinHandle<Result<u64, String>>>,
    issue: Option<u64>,
}

impl Feedback {
    //首次进入主菜单时检查上次的程序异常和导致退出的图形设备错误。
    pub fn check_crash(&mut self) {
        if logger::file_error().is_some() { return; }
        match tail(true) {
            Ok(log) if log.contains("[ERROR] [panic] [panic]") || log.contains("[ERROR] [render] [gpu]") => {
                self.kind = Kind::Crash;
                self.open = true;
                self.notice = tr("ui.feedback.detected").into();
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => log::warn!("{} {e}", tr("ui.feedback.read_failed")),
        }
    }

    //闪退只读上一次日志，切换到建议时默认不附带任何诊断。
    fn select(&mut self, kind: Kind) {
        if (kind == Kind::Crash) != (self.kind == Kind::Crash) {
            self.load_log(kind);
        }
        self.kind = kind;
        self.attach_environment = !matches!(kind, Kind::Crash | Kind::Suggestion);
        self.attach_log = kind != Kind::Suggestion && self.log.is_some();
    }

    //日志磁盘错误需要展示给玩家，不能误把旧文件当作本次日志。
    fn load_log(&mut self, kind: Kind) {
        let result = match logger::file_error() {
            Some(e) => Err(e.to_owned()),
            None => tail(kind == Kind::Crash).map_err(|e| e.to_string()),
        };
        self.log = match result {
            Ok(text) if !text.is_empty() => Some(redact(&text)),
            Ok(_) => None,
            Err(e) => {
                self.notice = format!("{} {e}", tr("ui.feedback.read_failed"));
                None
            }
        };
    }

    //把玩家确认的选项转换成发送内容。
    fn report(&self) -> Report {
        Report {
            kind: self.kind,
            version: env!("CARGO_PKG_VERSION"),
            description: redact(self.description.trim()),
            environment: if self.attach_environment { self.environment.clone().unwrap() } else { String::new() },
            log: if self.attach_log { self.log.clone().unwrap() } else { String::new() },
            previous: self.kind == Kind::Crash,
        }
    }

    //网络请求在后台执行，界面线程仅接收已完成的结果。
    fn receive(&mut self) {
        if self.upload.as_ref().is_some_and(JoinHandle::is_finished) {
            match self.upload.take().unwrap().join() {
                Ok(Ok(number)) => self.issue = Some(number),
                Ok(Err(e)) => self.notice = format!("{} {e}", tr("ui.feedback.failed")),
                Err(_) => self.notice = tr("ui.feedback.failed").into(),
            }
        }
    }

    //主菜单和局内共用同一份表单，关闭后回到原菜单。
    pub fn draw(&mut self, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
        actions: &mut UiActions, snapshot: impl FnOnce() -> String) {
        self.receive();
        if self.environment.is_none() {
            self.environment = Some(snapshot());
            self.load_log(self.kind);
            self.select(self.kind);
        }
        let size = if self.issue.is_some() { vec2(520.0, 265.0) } else { vec2(664.0, 576.0) };
        let mut close = false;
        let dismissed = fitted_modal(ctx, "player_feedback", size, |ui, _| {
            close |= window_content(ui, tex, assets, tr("ui.feedback.title"), size, true, |ui, tex| {
                if let Some(number) = self.issue {
                    ui.vertical_centered(|ui| {
                        ui.add_space(12.0);
                        ui.heading(format!("{} #{number}", tr("ui.feedback.sent")));
                        ui.add_space(16.0);
                        ui.horizontal(|ui| {
                            if skin_button(ui, tex, assets, tr("ui.feedback.copy_id"), vec2(150.0, 44.0), false).clicked() {
                                ctx.copy_text(format!("#{number}"));
                            }
                            if skin_button(ui, tex, assets, tr("ui.feedback.view"), vec2(154.0, 44.0), false).clicked() {
                                ctx.open_url(egui::OpenUrl::new_tab(format!("{ISSUES}/{number}")));
                            }
                            close = skin_button(ui, tex, assets, tr("ui.feedback.done"), vec2(132.0, 44.0), true).clicked();
                        });
                    });
                    return;
                }
                ui.spacing_mut().item_spacing = vec2(6.0, 8.0);
                let busy = self.upload.is_some();
                ui.add_enabled_ui(!busy, |ui| {
                    ScrollArea::vertical().id_salt(("report_body", self.preview.is_some())).max_height(330.0)
                        .auto_shrink([false, false]).show(ui, |ui| {
                            if let Some(report) = &self.preview {
                                ui.strong(tr("ui.feedback.public"));
                                ui.label(report.summary());
                                if self.attach_log {
                                    ui.separator();
                                    ui.strong(tr("ui.feedback.private"));
                                    ui.monospace(&report.log);
                                }
                            } else {
                                self.form(ui, tex, assets);
                            }
                        });
                });
                self.buttons(ui, tex, assets, busy);
                if busy {
                    ui.horizontal(|ui| { ui.spinner(); ui.label(tr("ui.feedback.sending")); });
                } else {
                    ScrollArea::vertical().id_salt("report_notice").show(ui, |ui| {
                        ui.colored_label(Color32::GOLD, &self.notice);
                    });
                }
            });
        });
        if close || dismissed {
            if self.issue.is_some() || (self.upload.is_none() && self.description.trim().is_empty()) {
                *self = Self::default();
            }
            self.open = false;
            actions.closed_menu = true;
        }
    }

    //玩家只需填写发生了什么，建议和闪退分别调整附件默认值。
    fn form(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase) {
        ui.horizontal_wrapped(|ui| {
            for kind in [Kind::Bug, Kind::Crash, Kind::Performance, Kind::Multiplayer, Kind::Mod, Kind::Suggestion] {
                if skin_button(ui, tex, assets, kind.label(), vec2(96.0, 40.0), self.kind == kind).clicked() && self.kind != kind {
                    self.notice.clear();
                    self.select(kind);
                }
            }
        });
        let hint = if self.kind == Kind::Crash { "ui.feedback.crash_hint" } else { "ui.feedback.hint" };
        ui.add(TextEdit::multiline(&mut self.description).hint_text(tr(hint))
            .char_limit(1500).desired_rows(4).desired_width(f32::INFINITY));
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(self.log.is_some(), |ui| {
                let key = if self.kind == Kind::Crash { "ui.feedback.previous" } else { "ui.feedback.current" };
                checkbox(ui, tex, assets, tr(key), &mut self.attach_log);
            });
            checkbox(ui, tex, assets, tr("ui.feedback.environment"), &mut self.attach_environment);
        });
        ui.label(tr("ui.feedback.privacy"));
        if ui.link(format!("{} {GROUP} · {}", tr("ui.about.qq_group"), tr("ui.about.copy_group"))).clicked() {
            ui.ctx().copy_text(GROUP.into());
            self.notice = tr("ui.about.group_copied").into();
        }
    }

    //浏览器只打开仓库的空白表单，公开摘要由玩家粘贴，日志不进入剪贴板或网址。
    fn buttons(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, busy: bool) {
        if ui.add_enabled(!busy, egui::Link::new(tr("ui.feedback.browser"))).clicked() {
            ui.ctx().copy_text(self.report().summary());
            ui.ctx().open_url(egui::OpenUrl::new_tab(format!("{ISSUES}/new")));
            self.notice = tr("ui.feedback.paste").into();
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let size = vec2(136.0, 46.0);
            let key = if self.preview.is_some() { "ui.feedback.back" } else { "ui.feedback.preview" };
            if skin_button(ui, tex, assets, tr(key), size, false).clicked() {
                self.preview = self.preview.is_none().then(|| self.report());
            }
            if skin_button(ui, tex, assets, tr("ui.feedback.copy"), size, false).clicked() {
                ui.ctx().copy_text(self.report().summary());
                self.notice = tr("ui.feedback.copied").into();
            }
            if skin_button(ui, tex, assets, tr("ui.feedback.export"), size, false).clicked() {
                self.notice = match self.report().export() {
                    Ok(path) => {
                        let mut msg = trf("ui.feedback.saved", &[format_args!("{}", path.display())]);
                        #[cfg(windows)]
                        if let Err(e) = std::process::Command::new("explorer.exe").arg("/select,").arg(&path).spawn() {
                            msg.push_str(&format!(" · {e}"));
                        }
                        msg
                    }
                    Err(e) => format!("{} {e}", tr("ui.feedback.export_failed")),
                };
            }
            if busy { ui.disable(); }
            if skin_button_variant(ui, tex, assets, tr("ui.feedback.send"), vec2(180.0, 46.0), SkinButtonStyle::Green).clicked() {
                if self.description.trim().is_empty() && !(self.kind == Kind::Crash && self.attach_log) {
                    self.notice = tr("ui.feedback.required").into();
                } else {
                    let report = self.report();
                    self.notice.clear();
                    match thread::Builder::new().name("sh-feedback".into()).spawn(move || report.send()) {
                        Ok(handle) => self.upload = Some(handle),
                        Err(e) => self.notice = format!("{} {e}", tr("ui.feedback.failed")),
                    }
                }
            }
        });
    }
}
