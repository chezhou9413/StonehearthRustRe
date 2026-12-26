use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde::{Deserialize, Serialize};
use sh_assets::{AssetDatabase, i18n::tr, logger};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use zip::{ZipWriter, write::SimpleFileOptions};

use super::Kind;

//只允许向发布时指定的 HTTPS 接收端发送报告，模组和存档不能覆盖地址。
const ENDPOINT: &str = "https://stonehearth-rust-feedback.tonehearth-ust-e.workers.dev/feedback";
pub(super) const ISSUES: &str = "https://github.com/chezhou9413/StonehearthRustRe/issues";
const LOG_BYTES: usize = 96 * 1024;

//截取最后一段完整日志，不将从中间截断的路径或凭据带入报告。
pub(super) fn tail(previous: bool) -> std::io::Result<String> {
    let path = logger::log_path();
    let mut file = if previous {
        File::open(path.with_extension("prev.log"))?
    } else {
        logger::flush();
        File::open(path)?
    };
    let truncated = file.metadata()?.len() > LOG_BYTES as u64;
    if truncated { file.seek(SeekFrom::End(-(LOG_BYTES as i64)))?; }
    let mut bytes = Vec::new();
    file.take(LOG_BYTES as u64).read_to_end(&mut bytes)?;
    let start = if truncated {
        bytes.iter().position(|&b| b == b'\n').map_or(bytes.len(), |i| i + 1)
    } else { 0 };
    Ok(String::from_utf8_lossy(&bytes[start..]).into_owned())
}

//整行移除可能含凭据或聊天的记录，其余内容遮盖路径、网络地址和邮箱。
pub(super) fn redact(raw: &str) -> String {
    static PRIVATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(
        r"(?im)^.*(?:password|passwd|token|bearer |authorization|cookie|secret|api[_-]?key|private key|invite[_-]?code|密码|口令|令牌|邀请码|\[chat\]|聊天).*$"
    ).unwrap());
    static IDENTIFIER: LazyLock<Regex> = LazyLock::new(|| Regex::new(concat!(
        r"(?i)(?:[a-z]:[\\/]|\\\\|/(?:home|users|mnt|media|var|tmp|opt)/)[^\r\n]*",
        r"|(?:https?|wss?|steam)://\S+|[\w.+-]+@[\w.-]+",
        r"|(?:\d{1,3}\.){3}\d{1,3}(?::\d+)?",
        r"|\[?(?:(?:[\da-f]{0,4}:){3,7}[\da-f]{0,4}|::1\b)\]?(?::\d+)?",
        r"|(?:[\w-]+\.)+[a-z]{2,}:\d{1,5}|(?:gh[pousr]_|github_pat_)[\w]+"
    )).unwrap());
    IDENTIFIER.replace_all(&PRIVATE.replace_all(raw, "[…]"), "[…]").into_owned()
}

//只提取白名单字段，房间地址、玩家名、存档和资源目录均不进入环境摘要。
pub(crate) fn environment(
    assets: &AssetDatabase, gpu: &str, size: winit::dpi::PhysicalSize<u32>,
    mode: &str, fps: f32, population: usize,
) -> String {
    let mods = assets.resources.active_mods.iter().map(|m| format!("{} {}", m.namespace, m.version))
        .collect::<Vec<_>>().join(" → ");
    let (errors, warnings, _) = logger::counts();
    let mut info = format!("{} {} · {mode} · {}×{}\n{gpu}\nMods: {mods}",
        std::env::consts::OS, std::env::consts::ARCH, size.width, size.height);
    if mode != "Menu" {
        info.push_str(&format!("\nFPS: {fps:.1} · Residents: {population} · Protocol: {}", sh_net::NET_PROTOCOL_VERSION));
    }
    info.push_str(&format!("\nErrors: {errors} · Warnings: {warnings}"));
    redact(&info)
}

//预览、导出和提交共用一份勾选后的快照，日志永不拼接进公开正文。
#[derive(Serialize)]
pub(super) struct Report {
    pub kind: Kind,
    pub description: String,
    pub version: &'static str,
    pub environment: String,
    pub log: String,
    pub previous: bool,
}

//提交成功后客户端只接受编号，浏览器地址固定为项目仓库。
#[derive(Deserialize)]
struct Receipt {
    number: u64,
}

//连接阶段还没发送报告，等待回执超时则可能已经创建了问题。
fn request_error(error: ureq::Error) -> String {
    use std::io::ErrorKind;
    match error {
        ureq::Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve)
        | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed
        | ureq::Error::InvalidProxyUrl | ureq::Error::ConnectProxyFailed(_) => tr("ui.feedback.unreachable").into(),
        ureq::Error::Io(e) if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::HostUnreachable
            | ErrorKind::NetworkUnreachable | ErrorKind::NetworkDown) => tr("ui.feedback.unreachable").into(),
        ureq::Error::Timeout(_) => tr("ui.feedback.no_receipt").into(),
        _ => error.to_string(),
    }
}

impl Report {
    //复制报告只包含可公开的摘要。
    pub fn summary(&self) -> String {
        format!("[{}] v{}\n\n{}\n\n{}", self.kind.label(), self.version, self.description, self.environment)
    }

    //离线反馈包和游戏日志放在同一目录下，文件名不使用玩家输入。
    pub fn export(&self) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let dir = logger::log_path().parent().unwrap().join("feedback");
        fs::create_dir_all(&dir)?;
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        let path = dir.join(format!("Stonehearth-Report-{stamp}.zip"));
        let mut zip = ZipWriter::new(File::create_new(&path)?);
        let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("Report.txt", options)?;
        zip.write_all(self.summary().as_bytes())?;
        if !self.log.is_empty() {
            zip.start_file(if self.previous { "Player.prev.log" } else { "Player.log" }, options)?;
            zip.write_all(self.log.as_bytes())?;
        }
        zip.finish()?.flush()?;
        Ok(path)
    }

    //后台线程只做一次提交，不跟随跳转，也不因超时自动重复发帖。
    pub fn send(&self) -> Result<u64, String> {
        let tls = TlsConfig::builder().provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier).build();
        let agent = ureq::Agent::config_builder().https_only(true).tls_config(tls)
            .timeout_resolve(Some(Duration::from_secs(5))).timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(25))).max_redirects(0)
            .http_status_as_error(false).build().new_agent();
        let data = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        let mut response = agent.post(ENDPOINT).header("Content-Type", "application/json")
            .send(data.as_slice()).map_err(request_error)?;
        match response.status().as_u16() {
            201 => {
                let body = response.body_mut().with_config().limit(1024).read_to_string().map_err(request_error)?;
                let receipt: Receipt = serde_json::from_str(&body).map_err(|e| e.to_string())?;
                if receipt.number == 0 { return Err(tr("ui.feedback.invalid").into()); }
                Ok(receipt.number)
            }
            429 => Err(tr("ui.feedback.limited").into()),
            413 => Err(tr("ui.feedback.large").into()),
            status => Err(format!("HTTP {status}")),
        }
    }
}
