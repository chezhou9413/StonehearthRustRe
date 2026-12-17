mod app;
mod activity_overlays;
mod build_editor;
mod map_marks;
mod audio;
mod camera;
mod citizen_models;
mod clouds;
mod creature_models;
mod mesh;
mod model_cache;
mod motion;
mod combat_vfx;
mod combat_pose;
mod combat_sound;
mod pipeline;
mod portrait_renderer;
mod renderer;
mod settings;
mod stress_bench;
mod terrain_vision;
mod ui;
mod ui_assets;
mod ui_build;
mod ui_build_designer;
mod ui_build_templates;
mod ui_bulletins;
mod ui_quest_dialogs;
mod ui_character_sheet;
mod ui_combat;
mod ui_commands;
mod ui_dev_log;
mod ui_dev_tools;
mod ui_farm;
mod ui_animal_zones;
mod ui_game_skin;
mod ui_hud;
mod ui_jobs;
mod ui_menu;
mod ui_mods;
mod ui_multiplayer;
mod ui_roster;
mod ui_reembark;
mod ui_shop;
mod ui_save;
mod ui_settings;
mod ui_settlement;
mod ui_shell;
mod ui_shell_kit;
mod ui_status;
mod ui_stress;
mod ui_tutorial;
mod ui_workshop;
mod vfx;
mod world_overlays;

use std::path::{Path, PathBuf};

use sh_assets::AssetPaths;
use winit::event_loop::{ControlFlow, EventLoop};

use crate::app::GameApp;

//先去掉资源选项，保留旧版启动方式中的项目根目录位置参数。
fn resolve_project_root(args: &[String]) -> PathBuf {
    if let Some(arg) = args.first() {
        return PathBuf::from(arg);
    }
    if let Some(env_dir) = std::env::var_os("STONEHEARTH_ROOT") {
        return PathBuf::from(env_dir);
    }

    if let Ok(exe_path) = std::env::current_exe()
        && let Some(exe_dir) = exe_path.parent()
    {
        for ancestor in exe_dir.ancestors().take(4) {
            if has_core_assets(ancestor) {
                return ancestor.to_path_buf();
            }
        }
    }

    if let Ok(cwd) = std::env::current_dir()
        && has_core_assets(&cwd)
    {
        return cwd;
    }

    PathBuf::from(".")
}

//以核心玩法清单定位项目根目录，原版资源包可放在其他磁盘。
fn has_core_assets(dir: &Path) -> bool {
    dir.join("assets/core/manifest.json").is_file()
}

// 将致命启动错误或 panic 写入同级日志文件，避免双击运行时闪退无记录
pub fn write_crash_log(msg: &str) {
    let log_path = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("StonehearthRustRe.log")))
        .unwrap_or_else(|| PathBuf::from("StonehearthRustRe.log"));
    let _ = std::fs::write(&log_path, msg);
}

//启动失败时显示可定位到配置项的具体错误。
fn main() -> Result<(), String> {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let cli = AssetPaths::take_game_assets_arg(&mut args).map_err(|e| {
        write_crash_log(&e.to_string());
        e.to_string()
    })?;
    let project_root = resolve_project_root(&args);
    sh_assets::logger::init_logger(&project_root);

    std::panic::set_hook(Box::new(|info| {
        let msg = format!("StonehearthRustRe 运行异常(panic):\n{info}\n");
        sh_assets::logger::push_log(sh_assets::logger::LogLevel::Error, "panic", msg.clone());
        eprintln!("{msg}");
        write_crash_log(&msg);
    }));

    log::info!("项目根目录 {}", project_root.display());
    let paths = AssetPaths::resolve(project_root, cli).map_err(|e| {
        log::error!("{e}");
        write_crash_log(&e.to_string());
        e.to_string()
    })?;

    let event_loop = EventLoop::new().expect("创建事件循环失败");
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut app = GameApp::new(paths);
    event_loop.run_app(&mut app).expect("主循环运行异常");
    Ok(())
}
