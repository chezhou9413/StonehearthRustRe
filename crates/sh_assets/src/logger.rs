use crate::i18n::{self as lang, ExpectText as _};
use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const MAX_LOG_ENTRIES: usize = 2000;
static DISK_ERROR: OnceLock<String> = OnceLock::new();

// 日志级别（与 RimWorld 开发者日志窗口红/黄/白/灰四级对应）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
}

impl LogLevel {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
        }
    }

    pub fn from_log(level: log::Level) -> Self {
        match level {
            log::Level::Error => Self::Error,
            log::Level::Warn => Self::Warn,
            log::Level::Info => Self::Info,
            log::Level::Debug | log::Level::Trace => Self::Debug,
        }
    }
}

// 单条结构化日志记录（支持连续重复折叠计数）
#[derive(Debug, Clone)]
pub struct LogEntry {
    pub id: u64,
    pub timestamp: String,
    pub level: LogLevel,
    pub category: String,
    pub target: String,
    pub message: String,
    pub repeat_count: u32,
}

//写入和刷新共用有界队列，刷新完成后才通知调用者。
enum DiskLogMsg {
    Line(String),
    Flush(mpsc::Sender<()>),
}

static WRITER: OnceLock<SyncSender<DiskLogMsg>> = OnceLock::new();
static FILE: OnceLock<PathBuf> = OnceLock::new();
static SERVER: OnceLock<bool> = OnceLock::new();

struct LoggerState {
    started_at: Instant,
    next_id: u64,
    entries: VecDeque<Arc<LogEntry>>,
}

struct UnifiedLogger;

static STATE: OnceLock<Mutex<LoggerState>> = OnceLock::new();
static LOGGER_INSTANCE: UnifiedLogger = UnifiedLogger;
static ERROR_COUNT: AtomicU64 = AtomicU64::new(0);
static WARN_COUNT: AtomicU64 = AtomicU64::new(0);
static TOTAL_COUNT: AtomicU64 = AtomicU64::new(0);

fn state() -> &'static Mutex<LoggerState> {
    STATE.get_or_init(|| {
        Mutex::new(LoggerState {
            started_at: Instant::now(),
            next_id: 1,
            entries: VecDeque::with_capacity(256),
        })
    })
}

//用模块路径区分消息来源，避免把模型模块误归为模组。
fn categorize_target(target: &str) -> &'static str {
    if target.contains("native") || target.starts_with("sh_mods") { "native" }
    else if target.contains("::mod_") || target.contains("manifest") || target.contains("vfs") || target == "mods" { "mods" }
    else if target.starts_with("sh_net") || target.starts_with("sh_server") { "net" }
    else if target == "gpu" || target.contains("render") || target.contains("wgpu") || target.contains("pipeline") { "render" }
    else if target.contains("audio") { "audio" }
    else if target.starts_with("sh_sim") { "sim" }
    else if target.starts_with("sh_assets") { "assets" }
    else if target.contains("dev") { "dev" }
    else { "core" }
}

fn format_elapsed(started_at: Instant) -> String {
    let ms = started_at.elapsed().as_millis();
    let secs = ms / 1000;
    let mins = (secs / 60) % 60;
    let hours = secs / 3600;
    format!("{hours:02}:{mins:02}:{:02}.{:03}", secs % 60, ms % 1000)
}

fn record_internal(level: LogLevel, category: &str, target: &str, message: String) {
    // 过滤第三方底层渲染与音频解码高频冗余信息，避免淹没游戏日志并拖垮磁盘写入
    if matches!(level, LogLevel::Info | LogLevel::Debug)
        && (target.starts_with("wgpu_core")
            || target.starts_with("wgpu_hal")
            || target.starts_with("naga")
            || target.starts_with("symphonia"))
    {
        return;
    }

    match level {
        LogLevel::Error => {
            ERROR_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        LogLevel::Warn => {
            WARN_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        _ => {}
    }
    TOTAL_COUNT.fetch_add(1, Ordering::Relaxed);

    if let Ok(mut guard) = state().lock() {
        let ts = format_elapsed(guard.started_at);
        let line = format!("[{ts}] [{}] [{category}] [{target}] {message}\n", level.tag());
        if SERVER.get() == Some(&true) || matches!(level, LogLevel::Error | LogLevel::Warn) {
            eprint!("{line}");
        }
        if let Some(tx) = WRITER.get() && tx.send(DiskLogMsg::Line(line)).is_err() {
            disk_error(lang::tr("assets.logger.log_thread_exited"));
        }
        if level == LogLevel::Error { flush(); }

        //只合并同一来源的连续重复记录，文件仍保留每一条。
        if let Some(last) = guard.entries.back_mut()
            && last.level == level
            && last.category == category
            && last.target == target
            && last.message == message
        {
            let last = Arc::make_mut(last);
            last.repeat_count = last.repeat_count.saturating_add(1);
            last.timestamp = ts;
            return;
        }

        let id = guard.next_id;
        guard.next_id += 1;
        if guard.entries.len() >= MAX_LOG_ENTRIES {
            guard.entries.pop_front();
        }
        guard.entries.push_back(Arc::new(LogEntry {
            id,
            timestamp: ts,
            level,
            category: category.to_string(),
            target: target.to_string(),
            message,
            repeat_count: 1,
        }));
    }
}

impl log::Log for UnifiedLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Info || metadata.target().starts_with("sh_")
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let level = LogLevel::from_log(record.level());
        let target = record.target();
        let category = categorize_target(target);
        let message = record.args().to_string();
        //枚举驱动能力时 wgpu 会跳过额外的 FIFO Latest Ready，客户端使用标准 FIFO。
        if level == LogLevel::Warn && target == "wgpu_hal::vulkan::conv"
            && message == "Unrecognized present mode 1000361000"
        {
            static NOTICE: std::sync::Once = std::sync::Once::new();
            NOTICE.call_once(|| record_internal(LogLevel::Info, category, "vulkan",
                lang::tr("assets.logger.driver_provides_fifo_latex_ready").into()));
            return;
        }
        record_internal(level, category, target, message);
    }

    fn flush(&self) { flush(); }
}

//日志自身的错误不能递归进入记录队列。
fn disk_error(err: impl std::fmt::Display) {
    let message = lang::trf("assets.logger.log_writing_failed", &[format_args!("{err}")]);
    if DISK_ERROR.set(message.clone()).is_ok() { eprintln!("{message}"); }
}

//界面可以直接报告目录不可写或磁盘已满。
pub fn file_error() -> Option<&'static str> { DISK_ERROR.get().map(String::as_str) }

//错误、退出和外部打开文件前都等待之前的消息写完。
pub fn flush() {
    if let Some(writer) = WRITER.get() {
        let (tx, rx) = mpsc::channel();
        if writer.send(DiskLogMsg::Flush(tx)).is_err() || rx.recv().is_err() {
            disk_error(lang::tr("assets.logger.could_confirm_log_writing"));
        }
    }
}

//只轮换同一程序的上次日志，客户端与独立服可以同时运行。
fn writer(path: &Path) -> std::io::Result<SyncSender<DiskLogMsg>> {
    fs::create_dir_all(path.parent().unwrap())?;
    if path.try_exists()? { fs::rename(path, path.with_extension("prev.log"))?; }
    let mut file = fs::File::create(path)?;
    let (tx, rx) = mpsc::sync_channel(4096);
    std::thread::Builder::new().name("sh-log-writer".into()).spawn(move || {
        while let Ok(msg) = rx.recv() {
            let result = match msg {
                DiskLogMsg::Line(line) => file.write_all(line.as_bytes()),
                DiskLogMsg::Flush(done) => {
                    if let Err(err) = file.flush() { disk_error(err); }
                    let _ = done.send(());
                    continue;
                }
            };
            if let Err(err) = result { disk_error(err); break; }
        }
    })?;
    Ok(tx)
}

//在入口函数退出前排空队列，包括启动失败和正常退出。
pub struct LogSession;
impl Drop for LogSession {
    fn drop(&mut self) { flush(); }
}

//挂载统一日志和崩溃记录，文件不可写时保留控制台诊断。
pub fn init_logger(project_root: &Path, server: bool) -> LogSession {
    let path = project_root.join("logs").join(if server { "Server.log" } else { "Player.log" });
    SERVER.set(server).expect_text("assets.logger.logs_only_initialized_once");
    match writer(&path) {
        Ok(tx) => { WRITER.set(tx).expect_text("assets.logger.log_write_thread_initialization"); }
        Err(err) => disk_error(format!("{}，{err}", path.display())),
    }
    FILE.set(path).expect_text("assets.logger.log_path_initialization_repeated");
    log::set_logger(&LOGGER_INSTANCE).expect_text("assets.logger.cannot_register_game_logs");
    log::set_max_level(log::LevelFilter::Debug);
    std::panic::set_hook(Box::new(|info| {
        let trace = std::backtrace::Backtrace::force_capture();
        push_log(LogLevel::Error, "panic", lang::trf("assets.logger.thread_unusual", &[format_args!("{:?}", std::thread::current().name()),
            format_args!("{info}"),
            format_args!("{trace}")]));
    }));
    let unix = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    log::info!("{}", lang::trf("assets.logger.stonehearth_rust_start_timeunix_pid", &[format_args!("{}", env!("CARGO_PKG_VERSION")),
                format_args!("{unix}"),
                format_args!("{}", std::process::id())]));
    LogSession
}

//外部查看器使用与写入线程相同的路径。
pub fn log_path() -> &'static Path { FILE.get().expect_text("assets.logger.log_path_set_yet") }

//原生模组由宿主填写来源，禁止借用其他包的身份。
pub(crate) fn native(level: LogLevel, id: &str, message: &str) {
    record_internal(level, "native", id, message.to_owned());
}

//开发工具生成的消息也进入文件和实时控制台。
pub fn push_log(level: LogLevel, category: &str, message: impl Into<String>) {
    record_internal(level, category, category, message.into());
}

//窗口按引用读取日志，避免逐帧复制消息和异常堆栈。
pub fn snapshot_logs() -> Vec<Arc<LogEntry>> {
    state()
        .lock()
        .map(|g| g.entries.iter().cloned().collect())
        .unwrap_or_default()
}

pub fn counts() -> (u64, u64, u64) {
    (
        ERROR_COUNT.load(Ordering::Relaxed),
        WARN_COUNT.load(Ordering::Relaxed),
        TOTAL_COUNT.load(Ordering::Relaxed),
    )
}

pub fn clear_logs() {
    if let Ok(mut guard) = state().lock() {
        guard.entries.clear();
    }
    ERROR_COUNT.store(0, Ordering::Relaxed);
    WARN_COUNT.store(0, Ordering::Relaxed);
    TOTAL_COUNT.store(0, Ordering::Relaxed);
}

//复制内容与磁盘日志使用相同的来源标识。
pub fn export_all_text() -> String {
    let entries = snapshot_logs();
    let mut out = String::with_capacity(entries.len() * 72);
    for e in entries {
        if e.repeat_count > 1 {
            out.push_str(&format!(
                "[{}] [{}] [{}] [{}] {} (x{})\n",
                e.timestamp, e.level.tag(), e.category, e.target, e.message,
                e.repeat_count
            ));
        } else {
            out.push_str(&format!(
                "[{}] [{}] [{}] [{}] {}\n",
                e.timestamp, e.level.tag(), e.category, e.target, e.message
            ));
        }
    }
    out
}
