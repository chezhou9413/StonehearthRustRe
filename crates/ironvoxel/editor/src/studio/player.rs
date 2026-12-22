use super::{Game, Studio};
use crate::map::Project;
use ironvoxel_io::project::Action;
use ironvoxel_render::play::Host;
use std::{fs, path::PathBuf, process::{Child, Command}, thread::JoinHandle};
use winit::window::Window;

//构建在工作线程完成，游戏子窗口由编辑器主线程管理。
pub(super) enum Player {
    Building(JoinHandle<Result<Command, String>>),
    Running { host: Host, child: Child },
}

//使用当前工程的本机客户端和同一次构建的原生库，保留游戏自己的资源与存档目录。
fn prepare(path: PathBuf) -> Result<Command, String> {
    use std::os::windows::process::CommandExt;
    let game = Game::open(&path)?;
    let bin = game.build(Action::Build, "native", None)?;
    for (lib, folder) in &game.manifest.libraries {
        let dir = game.root.join(folder);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let dir = dir.canonicalize().map_err(|e| e.to_string())?;
        let file = format!("{lib}.dll");
        let dest = dir.join(&file);
        if !dir.starts_with(&game.root) || dest.is_symlink() { return Err("动态库路径越出工程".into()); }
        let source = bin.join(&file);
        if !dest.try_exists().map_err(|e| e.to_string())?
            || fs::read(&source).map_err(|e| e.to_string())? != fs::read(&dest).map_err(|e| e.to_string())? {
            fs::copy(&source, &dest).map_err(|e| format!("同步 {file} 失败 {e}"))?;
        }
    }
    let mut cmd = Command::new(bin.join(format!("{}.exe", game.manifest.client)));
    cmd.current_dir(&game.root).creation_flags(0x08000000);
    Ok(cmd)
}

impl Studio {
    //播放执行工程入口。编辑器的临时地形不会覆盖客户端世界。
    pub(super) fn play(&mut self, project: &mut Project) -> Result<(), String> {
        if let Some(player) = &mut self.player { return player.stop(); }
        if self.task.is_some() { return Err("请等待构建结束".into()); }
        if self.files.dirty() { return Err("请先保存修改的工程文件".into()); }
        if project.playing() { project.toggle_play()?; }
        if self.game.manifest.scene.is_some() { project.save()?; }
        let path = self.game.file.clone();
        self.status.clear();
        self.player = Some(Player::Building(std::thread::spawn(move || prepare(path))));
        Ok(())
    }

    //运行区域占满工具栏以下的客户区。停止后继续使用同一套编辑器地图与相机。
    pub(super) fn playback(&mut self, ctx: &egui::Context, window: &Window) {
        let Some(player) = &mut self.player else { return };
        let scale = ctx.pixels_per_point();
        let top = (44.0 * scale).round() as i32;
        let size = window.inner_size();
        let rect = [0, top, size.width.max(1) as i32, (size.height as i32 - top).max(1)];
        if matches!(player, Player::Building(task) if task.is_finished()) {
            let Some(Player::Building(task)) = self.player.take() else { unreachable!() };
            let started = task.join().map_err(|_| "构建线程异常退出".to_owned())
                .and_then(|result| result).and_then(|mut cmd| Host::start(window, &mut cmd, rect));
            match started {
                Ok((host, child)) => self.player = Some(Player::Running { host, child }),
                Err(e) => { self.status = e; ctx.request_discard("启动失败"); return; }
            }
        }
        let player = self.player.as_mut().unwrap();
        let label = match player.poll(rect) {
            Ok(Some(message)) => message,
            result => {
                self.player = None;
                self.status = result.err().unwrap_or_default();
                ctx.request_discard("游戏已退出");
                return;
            }
        };
        egui::TopBottomPanel::top("playback").exact_height(44.0).show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                ui.heading(&self.game.manifest.title);
                ui.separator();
                ui.colored_label(egui::Color32::LIGHT_GREEN, "游戏");
                let stop = egui::Button::new(egui::RichText::new("停止  F6").color(egui::Color32::WHITE))
                    .fill(egui::Color32::from_rgb(160, 59, 45));
                if ui.add_enabled(matches!(player, Player::Running { .. }), stop).clicked() {
                    self.status = player.stop().err().unwrap_or_default();
                }
                ui.separator();
                ui.label(&label);
                if !self.status.is_empty() { ui.colored_label(egui::Color32::LIGHT_YELLOW, &self.status); }
            });
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            if matches!(player, Player::Building(_)) {
                ui.centered_and_justified(|ui| { ui.heading("正在构建本机客户端…"); });
            }
        });
    }
}

impl Player {
    //请求正常退出，不终止用户在游戏里进行的读写。
    pub fn stop(&self) -> Result<(), String> {
        match self {
            Self::Building(_) => Err("正在构建本机客户端".into()),
            Self::Running { host, .. } => host.stop(),
        }
    }

    //客户端窗口尚未就绪时仍允许编辑器处理尺寸变化。
    fn poll(&mut self, rect: [i32; 4]) -> Result<Option<String>, String> {
        match self {
            Self::Building(_) => Ok(Some("正在构建…".into())),
            Self::Running { host, child } => {
                if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                    return if status.success() { Ok(None) } else { Err(format!("客户端退出 {status}，请检查工程日志")) };
                }
                Ok(Some(host.layout(rect)?.unwrap_or_else(|| "正在加载游戏…".into())))
            }
        }
    }
}
