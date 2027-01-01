use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, atomic::{AtomicUsize, Ordering}};
use std::io::{self, Cursor};
use super::materials::{self, Save, MIB};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde::{Deserialize, Serialize};
use sh_assets::{AssetDatabase, i18n::tr, logger};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use zip::{ZipWriter, write::SimpleFileOptions};

use super::Kind;

//只允许向发布时指定的 HTTPS 接收端发送报告，模组和存档不能覆盖地址。
pub(super) const SITE: &str = "https://110.42.63.59:18443";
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


//关联原反馈和审核版本，回执只随加密上传发送。
#[derive(Serialize, Hash)]
pub(super) struct Target {
    pub id: u64,
    pub revision: u64,
    pub receipt: Option<String>,
}

//结构化联系信息只发给开发者，公开摘要不包含任何诊断字段。
#[derive(Serialize)]
pub(super) struct Report {
    pub nonce: String,
    pub remember_receipt: bool,
    pub supplement: Option<Target>,
    pub kind: Kind,
    pub description: String,
    pub version: &'static str,
    pub contact: String,
    pub environment: String,
    pub previous: bool,
    #[serde(skip)]
    pub log: String,
    #[serde(skip)]
    pub mods: Vec<u8>,
}

impl Report {
    //离线包保留本机复现资料，联系方式单独保存。
    pub fn export(&self, summary: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let dir = logger::log_path().parent().unwrap().join("feedback");
        fs::create_dir_all(&dir)?;
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        let path = dir.join(format!("Stonehearth-Report-{stamp}.zip"));
        let mut zip = ZipWriter::new(File::create_new(&path)?);
        let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("Report.txt", options)?;
        zip.write_all(summary.as_bytes())?;
        zip.start_file("environment.txt", options)?;
        zip.write_all(self.environment.as_bytes())?;
        zip.start_file("mods.json", options)?;
        zip.write_all(&self.mods)?;
        if !self.log.is_empty() {
            zip.start_file(if self.previous { "Player.prev.log" } else { "Player.log" }, options)?;
            zip.write_all(self.log.as_bytes())?;
        }
        zip.finish()?.flush()?;
        Ok(path)
    }
}

//提交和公示共用固定站点，不允许跳转到其他主机。
pub(super) fn agent() -> ureq::Agent {
    let root = ureq::tls::Certificate::from_pem(include_bytes!("../../assets/feedback-ca.crt"))
        .expect("反馈站公钥证书格式错误");
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::new_with_certs(&[root])).build();
    ureq::Agent::config_builder().https_only(true).tls_config(tls)
        .timeout_resolve(Some(Duration::from_secs(6))).timeout_connect(Some(Duration::from_secs(12)))
        .timeout_global(Some(Duration::from_secs(600))).max_redirects(0)
        .http_status_as_error(false).build().new_agent()
}

//固定长度的多段请求按需从已打开的文件读取，避免将视频全部加载到内存。
struct Body {
    chunks: std::collections::VecDeque<Box<dyn Read>>,
    total: u64,
    sent: u64,
    progress: Arc<AtomicUsize>,
}

impl Body {
    //将协议头和数据流加入发送队列。
    fn text(&mut self, text: String) {
        self.total += text.len() as u64;
        self.chunks.push_back(Box::new(Cursor::new(text.into_bytes())));
    }
}

impl Read for Body {
    //送达服务器后还需等待校验与发布，界面进度保留最后一个百分点。
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while let Some(front) = self.chunks.front_mut() {
            let n = front.read(buf)?;
            if n != 0 {
                self.sent += n as u64;
                self.progress.store((self.sent * 99 / self.total) as usize, Ordering::Relaxed);
                return Ok(n);
            }
            self.chunks.pop_front();
        }
        Ok(0)
    }
}

pub(super) struct Upload {
    pub report: Report,
    pub frame: Option<Arc<[u8]>>,
    pub attachments: Vec<materials::Attachment>,
    pub diagnostics: Vec<(&'static str, PathBuf)>,
    pub save: Option<Save>,
    pub progress: Arc<AtomicUsize>,
}

#[derive(Deserialize)]
struct Receipt { number: u64 }

impl Upload {
    //先在工作线程生成临时存档，核对本次总量后再发起唯一一次请求。
    pub fn send(self) -> Result<u64, Box<dyn std::error::Error>> {
        let r = self.report;
        let boundary = format!("sh-{}", r.nonce);
        let mut body = Body { chunks:Default::default(), total:0, sent:0, progress:self.progress };
        //独立字段名让旧服务拒绝补充，避免误发为另一条新反馈。
        let field = if r.supplement.is_some() { "supplement" } else { "report" };
        body.text(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"\r\n\r\n{}", serde_json::to_string(&r)?));
        let mut size = 0;
        let mut add = |key: &str, name: &str, n: u64, stream: Box<dyn Read>| -> Result<(), String> {
            size += n;
            if size > 200*MIB || (key == "image" && n > 15*MIB) { return Err(tr("ui.feedback.large").into()); }
            body.text(format!("\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"{key}\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"));
            body.total += n;
            body.chunks.push_back(Box::new(stream.take(n)));
            Ok(())
        };
        if !r.log.is_empty() { add("log", "log", r.log.len() as u64, Box::new(Cursor::new(r.log.into_bytes())))?; }
        add("mods", "mods", r.mods.len() as u64, Box::new(Cursor::new(r.mods)))?;
        if let Some(frame) = self.frame { add("image", "image", frame.len() as u64, Box::new(Cursor::new(frame)))?; }
        for file in self.attachments {
            if materials::metadata(&file.path)?.len() != file.size { return Err(tr("ui.feedback.changed_file").into()); }
            //私密文件只发送基本文件名，公开媒体保持匿名。
            let name = if file.kind == "file" {
                file.path.file_name().unwrap().to_string_lossy().replace(['\r', '\n', '"', '\\'], "_")
            } else { file.kind.to_owned() };
            add(file.kind, &name, file.size, Box::new(File::open(file.path)?))?;
        }
        for (key,p) in self.diagnostics {
            add(key, key, materials::metadata(&p)?.len(), Box::new(File::open(&p)?))?;
        }
        if let Some(save) = self.save {
            let zip = save.pack()?;
            add("save", "save", zip.metadata()?.len(), Box::new(zip))?;
        }
        body.text(format!("\r\n--{boundary}--\r\n"));
        let mut result = agent().post(format!("{SITE}/api/upload"))
            .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
            .header("Content-Length", body.total.to_string()).send(ureq::SendBody::from_reader(&mut body))?;
        let status = result.status().as_u16();
        let raw = result.body_mut().with_config().limit(4096).read_to_string()?;
        if status != 201 {
            if status == 429 { return Err(tr("ui.feedback.limited").into()); }
            if status == 413 { return Err(tr("ui.feedback.large").into()); }
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw)
                && let Some(msg) = json["error"].as_str() { return Err(msg.into()); }
            return Err(format!("HTTP {status}").into());
        }
        let receipt: Receipt = serde_json::from_str(&raw)?;
        if receipt.number == 0 || r.supplement.is_some_and(|s| s.id != receipt.number) {
            return Err(tr("ui.feedback.invalid").into());
        }
        Ok(receipt.number)
    }
}
