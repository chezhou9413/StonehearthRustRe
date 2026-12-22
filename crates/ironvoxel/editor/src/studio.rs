mod files;
pub(crate) mod models;
mod window;
#[cfg(windows)]
mod player;

use crate::{map::Project, tools};
use files::Browser;
use ironvoxel_io::project::{Action, Game, TARGETS};
use std::{path::{Path, PathBuf}, thread::JoinHandle};

//世界、模型和源码共用同一工程窗口，切换标签不会销毁场景。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page { Scene, Models, Files }

struct Studio {
    game: Game,
    #[cfg(windows)]
    player: Option<player::Player>,
    files: Browser,
    models: models::Library,
    page: Page,
    target: &'static str,
    task: Option<JoinHandle<Result<PathBuf, String>>>,
    status: String,
    path: String,
    close_pending: bool,
}

//有入口场景的工程直接加载该场景。程序生成地图的游戏单独保留编辑器工作区。
pub fn open(path: &Path) -> Result<(), String> {
    let (scene, studio) = match path.extension().and_then(|s| s.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("ivproject") => {
            let game = Game::open(path)?;
            let scene = scene_path(&game)?;
            let files = Browser::new(&game)?;
            let models = models::Library::new(&files);
            let studio = Studio {
                #[cfg(windows)]
                player: None,
                game, files, models, page: Page::Scene, target: "native", task: None,
                status: String::new(), path: path.display().to_string(), close_pending: false,
            };
            (scene, Some(studio))
        }
        Some(ext) if ext.eq_ignore_ascii_case("ivworld") => (path.to_owned(), None),
        _ => return Err("请指定 .ivproject 游戏工程或 .ivworld 场景文件".into()),
    };
    let project = Project::open(&scene).map_err(|e| format!("无法打开 {}，{e}", scene.display()))?;
    window::run(project, studio)
}

//只允许写入工程内的场景，防止链接把编辑结果重定向到外部文件。
fn scene_path(game: &Game) -> Result<PathBuf, String> {
    let path = if let Some(name) = &game.manifest.scene {
        game.root.join(name)
    } else {
        let dir = game.root.join(".ironvoxel");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{} {e}", dir.display()))?;
        dir.join(format!("{}.ivworld", game.manifest.name))
    };
    if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ivworld")) {
        return Err("入口场景必须为 .ivworld 文件".into());
    }
    let parent = path.parent().unwrap().canonicalize().map_err(|e| format!("{} {e}", path.display()))?;
    if !parent.starts_with(&game.root) || path.is_symlink() { return Err("场景路径越出工程或指向链接".into()); }
    Ok(path)
}

impl Studio {
    //游戏占用视口时不再接受地形操作。
    fn running(&self) -> bool {
        #[cfg(windows)]
        { self.player.is_some() }
        #[cfg(not(windows))]
        { false }
    }

    //构建只在用户点选后执行，并显示 Cargo 诊断或最终产物路径。
    fn build(&mut self, project: &mut Project, action: Action) -> Result<(), String> {
        if self.files.dirty() { return Err("请先保存工程文件中的修改".into()); }
        if matches!(action, Action::Export) && self.game.manifest.scene.is_some() {
            project.save()?;
        }
        let path = self.game.file.clone();
        let target = self.target;
        self.status = format!("正在处理 {target} …");
        self.task = Some(std::thread::spawn(move || Game::open(&path)?.build(action, target, None)));
        Ok(())
    }

    //退出前保留代码修改，运行中的构建不能随窗口一起中止。
    fn can_close(&mut self) -> bool {
        #[cfg(windows)]
        if let Some(player) = &self.player {
            self.status = player.stop().err().unwrap_or_else(|| "请先退出游戏".into());
            return false;
        }
        if self.task.is_some() {
            self.status = "正在构建，请等待构建结束".into();
            return false;
        }
        if self.files.dirty() && !self.close_pending {
            self.page = Page::Files;
            self.close_pending = true;
            self.status = "当前文件尚未保存，再次关闭将放弃文件编辑".into();
            return false;
        }
        true
    }

    //场景页只占用一行导航栏，空闲时收起构建日志，留出三维操作空间。
    fn draw(&mut self, ctx: &egui::Context, project: &mut Project, tools: &mut tools::Tools) {
        if self.task.as_ref().is_some_and(|t| t.is_finished()) {
            self.status = match self.task.take().unwrap().join() {
                Ok(Ok(out)) => format!("完成  {}", out.display()),
                Ok(Err(e)) => e,
                Err(_) => "构建线程异常退出".into(),
            };
        }
        egui::TopBottomPanel::top("workspace").show(ctx, |ui| {
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().button_padding = egui::vec2(10.0, 5.0);
                ui.heading(&self.game.manifest.title).on_hover_text(self.game.file.display().to_string());
                ui.separator();
                #[cfg(windows)]
                if ui.add_enabled(self.task.is_none(), egui::Button::new(egui::RichText::new("播放  F6").color(egui::Color32::WHITE))
                    .fill(egui::Color32::from_rgb(28, 125, 82))).on_hover_text("在编辑器内启动本机游戏客户端").clicked() {
                    if let Err(e) = self.play(project) { self.status = e; }
                    ctx.request_repaint();
                }
                ui.selectable_value(&mut self.page, Page::Scene, "3D 场景");
                if !self.models.is_empty() { ui.selectable_value(&mut self.page, Page::Models, "模型库"); }
                let files = if self.files.dirty() { "工程文件 *" } else { "工程文件" };
                ui.selectable_value(&mut self.page, Page::Files, files);
                ui.separator();
                egui::ComboBox::from_id_salt("target").selected_text(self.target).width(202.0).show_ui(ui, |ui| {
                    for target in std::iter::once("native").chain(TARGETS.iter().copied()) {
                        ui.selectable_value(&mut self.target, target, target);
                    }
                });
                ui.add_enabled_ui(self.task.is_none() && !project.playing(), |ui| {
                    for (name, action) in [("检查", Action::Check), ("构建", Action::Build), ("导出发行包", Action::Export)] {
                        if ui.button(name).clicked() && let Err(e) = self.build(project, action) { self.status = e; }
                    }
                });
            });
            if self.page == Page::Files {
                ui.horizontal(|ui| {
                    ui.label(format!("{}   /   IronVoxel {}", self.game.manifest.version, self.game.manifest.engine));
                    ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(465.0));
                    if ui.button("另开工程").clicked() && let Err(e) = tools::open_document(Path::new(self.path.trim())) {
                        self.status = e;
                    }
                });
            }
            ui.add_space(4.0);
        });
        if !self.status.is_empty() {
            egui::TopBottomPanel::bottom("build_log").resizable(true).default_height(78.0).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("构建与诊断");
                    if self.task.is_some() { ui.spinner(); }
                    else if ui.small_button("收起").clicked() { self.status.clear(); }
                });
                egui::ScrollArea::both().stick_to_bottom(true).show(ui, |ui| { ui.monospace(&self.status); });
            });
        }
        match self.page {
            Page::Scene => {
                if self.game.manifest.scene.is_none() {
                    egui::TopBottomPanel::bottom("scene_note").show(ctx, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.strong("独立地形工作区");
                            ui.label("场景编辑只保存在本地，不改变城镇存档和游戏地图。");
                        });
                    });
                }
            }
            Page::Models => match self.models.draw(ctx, &self.game, project.level_mut()) {
                Ok(true) => {
                    tools.inspect_object();
                    self.page = Page::Scene;
                    ctx.request_discard("切换到场景物体");
                }
                Ok(false) => {}
                Err(e) => self.status = e,
            },
            Page::Files => self.files.draw(ctx, &self.game, &mut self.status),
        }
    }
}
