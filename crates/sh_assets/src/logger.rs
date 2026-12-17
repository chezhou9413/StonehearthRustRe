use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const MAX_LOG_ENTRIES: usize = 2000;
const MAX_SESSION_FILES: usize = 10;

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

enum DiskLogMsg {
    Line { text: String, flush: bool },
    Flush,
}

struct LoggerState {
    started_at: Instant,
    next_id: u64,
    entries: VecDeque<LogEntry>,
    logs_dir: Option<PathBuf>,
    writer_tx: Option<SyncSender<DiskLogMsg>>,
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
            logs_dir: None,
            writer_tx: None,
        })
    })
}

fn categorize_target(target: &str) -> String {
    if target.contains("native") || target.contains("sh_mods") {
        "native".to_string()
    } else if target.contains("mod") || target.contains("manifest") || target.contains("vfs") {
        "mods".to_string()
    } else if target.contains("sh_net") || target.contains("sh_server") {
        "net".to_string()
    } else if target.contains("render") || target.contains("wgpu") || target.contains("pipeline") {
        "render".to_string()
    } else if target.contains("audio") {
        "audio".to_string()
    } else if target.contains("sh_sim") {
        "sim".to_string()
    } else if target.contains("sh_assets") {
        "assets".to_string()
    } else if target.contains("dev") {
        "dev".to_string()
    } else {
        "core".to_string()
    }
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
        let line = format!("[{ts}] [{}] [{category}] {message}\n", level.tag());

        if let Some(tx) = guard.writer_tx.as_ref() {
            let flush = matches!(level, LogLevel::Error | LogLevel::Warn);
            let _ = tx.try_send(DiskLogMsg::Line { text: line, flush });
        }

        // 与 RimWorld 一致：连续相同日志自动折叠递增 repeat_count
        if let Some(last) = guard.entries.back_mut()
            && last.level == level
            && last.category == category
            && last.message == message
        {
            last.repeat_count = last.repeat_count.saturating_add(1);
            last.timestamp = ts;
            return;
        }

        let id = guard.next_id;
        guard.next_id += 1;
        if guard.entries.len() >= MAX_LOG_ENTRIES {
            guard.entries.pop_front();
        }
        guard.entries.push_back(LogEntry {
            id,
            timestamp: ts,
            level,
            category: category.to_string(),
            target: target.to_string(),
            message,
            repeat_count: 1,
        });
    }
}

impl log::Log for UnifiedLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let level = LogLevel::from_log(record.level());
        let target = record.target();
        let category = categorize_target(target);
        let msg = format!("{}", record.args());
        if matches!(level, LogLevel::Error | LogLevel::Warn) {
            eprintln!("[{}] [{}] {}", level.tag(), category, msg);
        }
        record_internal(level, &category, target, msg);
    }

    fn flush(&self) {
        if let Ok(guard) = state().lock()
            && let Some(tx) = guard.writer_tx.as_ref()
        {
            let _ = tx.try_send(DiskLogMsg::Flush);
        }
    }
}

// 初始化统一日志系统：挂载 log::set_logger 并在后台线程异步落盘
pub fn init_logger(project_root: &Path) {
    let dir = project_root.join("logs");
    let _ = fs::create_dir_all(&dir);
    prune_old_sessions(&dir);

    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut latest_file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(dir.join("latest.log"))
        .ok();
    let mut session_file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(dir.join(format!("session_{unix}.log")))
        .ok();

    let (tx, rx) = mpsc::sync_channel::<DiskLogMsg>(4096);
    let _ = std::thread::Builder::new()
        .name("sh-log-writer".into())
        .spawn(move || {
            while let Ok(msg) = rx.recv() {
                match msg {
                    DiskLogMsg::Line { text, flush } => {
                        if let Some(f) = latest_file.as_mut() {
                            let _ = f.write_all(text.as_bytes());
                            if flush {
                                let _ = f.flush();
                            }
                        }
                        if let Some(f) = session_file.as_mut() {
                            let _ = f.write_all(text.as_bytes());
                            if flush {
                                let _ = f.flush();
                            }
                        }
                    }
                    DiskLogMsg::Flush => {
                        if let Some(f) = latest_file.as_mut() {
                            let _ = f.flush();
                        }
                        if let Some(f) = session_file.as_mut() {
                            let _ = f.flush();
                        }
                    }
                }
            }
        });

    if let Ok(mut guard) = state().lock() {
        guard.logs_dir = Some(dir);
        guard.writer_tx = Some(tx);
    }

    let _ = log::set_logger(&LOGGER_INSTANCE);
    log::set_max_level(log::LevelFilter::Info);
}

fn prune_old_sessions(dir: &Path) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut files: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.starts_with("session_") && n.ends_with(".log"))
        })
        .collect();
    files.sort();
    if files.len() > MAX_SESSION_FILES {
        let drop_n = files.len() - MAX_SESSION_FILES;
        for p in files.into_iter().take(drop_n) {
            let _ = fs::remove_file(p);
        }
    }
}

// 供原生扩展、开发者工具或 panic 钩子直接写入带分类的结构化日志
pub fn push_log(level: LogLevel, category: &str, message: impl Into<String>) {
    record_internal(level, category, category, message.into());
}

pub fn snapshot_logs() -> Vec<LogEntry> {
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

pub fn logs_dir() -> Option<PathBuf> {
    state().lock().ok().and_then(|g| g.logs_dir.clone())
}

pub fn export_all_text() -> String {
    let entries = snapshot_logs();
    let mut out = String::with_capacity(entries.len() * 72);
    for e in entries {
        if e.repeat_count > 1 {
            out.push_str(&format!(
                "[{}] [{}] [{}] {} (x{})\n",
                e.timestamp,
                e.level.tag(),
                e.category,
                e.message,
                e.repeat_count
            ));
        } else {
            out.push_str(&format!(
                "[{}] [{}] [{}] {}\n",
                e.timestamp,
                e.level.tag(),
                e.category,
                e.message
            ));
        }
    }
    out
}
