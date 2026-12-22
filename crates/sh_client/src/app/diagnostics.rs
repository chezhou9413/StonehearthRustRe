use sh_assets::i18n as lang;
use sh_assets::logger;
use crate::ui::UiState;

//使用系统默认的文件和目录查看器。
fn opener(file: bool) -> &'static str {
    match std::env::consts::OS {
        "macos" => "open",
        "windows" if file => "notepad.exe",
        "windows" => "explorer.exe",
        _ => "xdg-open",
    }
}

//启动失败时玩家仍可从画卷打开日志。
pub(super) fn open_file() -> Result<(), String> {
    logger::flush();
    if let Some(err) = logger::file_error() { return Err(err.to_owned()); }
    std::process::Command::new(opener(true)).arg(logger::log_path()).spawn()
        .map(|_| ()).map_err(|e| e.to_string())
}

//由玩家主动打开日志，磁盘失败时仍可在控制台查看。
pub(super) fn open_log(file: bool, ui: &mut UiState) {
    let result = if file {
        open_file()
    } else {
        std::process::Command::new(opener(false)).arg(logger::log_path().parent().unwrap()).spawn()
            .map(|_| ()).map_err(|e| e.to_string())
    };
    if let Err(err) = result {
        log::error!("{}", lang::trf("client.app.could_open_log", &[format_args!("{err}")]));
        ui.show_dev_log = true;
    }
}
