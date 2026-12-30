use std::{fs::{self, File}, io::{self, Read, Seek, Write}, path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}};
use sh_assets::{i18n::tr, logger};
use sh_sim::save::{self, SavedWorldBlob};
use zip::{ZipWriter, write::SimpleFileOptions};

pub(super) const MIB: u64 = 1024 * 1024;

//两种结束方式共用一个最近报告，避免下次打开反馈时丢失本次测试。
pub(crate) fn save_stress(text: &str) {
    let path = logger::log_path().with_file_name("stress-latest.txt");
    if let Err(e) = fs::write(path, text) { log::error!("场景压测报告保存失败：{e}"); }
}

//本机显示生成日期和时分。
pub(super) fn stamp(time: SystemTime) -> String {
    let secs = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    #[cfg(windows)]
    {
        use windows_sys::Win32::{Foundation::{FILETIME, SYSTEMTIME}, System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime}};
        let tick = (secs + 11644473600) * 10000000;
        let ft = FILETIME { dwLowDateTime: tick as u32, dwHighDateTime: (tick >> 32) as u32 };
        //传入完整的时间结构，空时区指针表示玩家当前时区。
        unsafe {
            let mut utc: SYSTEMTIME = std::mem::zeroed();
            let mut t: SYSTEMTIME = std::mem::zeroed();
            if FileTimeToSystemTime(&ft, &mut utc) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut t) != 0 {
                return format!("{}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute);
            }
        }
    }
    format!("{secs} UTC")
}

//只把玩家选中的普通文件纳入材料，拒绝链接和目录。
pub(super) fn metadata(path: &Path) -> io::Result<fs::Metadata> {
    let info = fs::symlink_metadata(path)?;
    if !info.is_file() { return Err(io::Error::other(format!("{} 不是普通文件", path.display()))); }
    Ok(info)
}

#[derive(Clone)]
pub(super) struct Material {
    pub paths: Vec<(&'static str, PathBuf)>,
    pub label: String,
}

//沿用报告记录的时间线，拒绝含目录的外部引用。
pub(super) fn latest(profile: bool) -> Result<Material, String> {
    let dir = logger::log_path().parent().unwrap();
    let find = || -> io::Result<Option<Material>> {
        let mut paths = Vec::new();
        let path = if profile {
            let mut newest = None;
            for entry in fs::read_dir(dir)? {
                let path = entry?.path();
                if !path.file_name().and_then(|f| f.to_str()).is_some_and(|n| n.starts_with("profile-") && n.ends_with(".json")) { continue; }
                let time = metadata(&path)?.modified()?;
                if newest.as_ref().is_none_or(|(t, _)| time > *t) { newest = Some((time, path)); }
            }
            let Some((_, path)) = newest else { return Ok(None) };
            #[derive(serde::Deserialize)]
            struct Link { timeline: String }
            let link: Link = serde_json::from_reader(io::BufReader::new(File::open(&path)?.take(32*MIB)))?;
            if !link.timeline.starts_with("profile-") || !link.timeline.ends_with(".jsonl")
                || !link.timeline.bytes().all(|b| b.is_ascii_digit() || b == b'-' || b.is_ascii_lowercase() || b == b'.') {
                return Err(io::Error::other("时间线文件名无效"));
            }
            paths.push(("profile", path.clone()));
            paths.push(("timeline", dir.join(link.timeline)));
            path
        } else {
            let path = dir.join("stress-latest.txt");
            if !path.try_exists()? { return Ok(None); }
            paths.push(("stress", path.clone()));
            path
        };
        let mut bytes = 0;
        for (_, p) in &paths {
            let len = metadata(p).map_err(|e| io::Error::other(format!("{} · {e}", p.file_name().unwrap().to_string_lossy())))?.len();
            if len == 0 { return Err(io::Error::other(format!("{} · 0 B", p.file_name().unwrap().to_string_lossy()))); }
            bytes += len;
        }
        Ok(Some(Material { label: format!("{} · {:.1} KiB", stamp(metadata(&path)?.modified()?), bytes as f64/1024.), paths }))
    };
    find().map_err(|e| e.to_string())?.ok_or_else(|| tr("ui.feedback.none").into())
}

//从真实文件名列出槽位，即便主记录损坏也允许玩家反馈。
pub(super) fn slots(root: &Path) -> io::Result<Vec<String>> {
    let dir = save::saves_dir(root);
    let mut entries = vec![];
    if dir.try_exists()? {
        for entry in fs::read_dir(dir)? {
            let e = entry?;
            if !e.file_type()?.is_file() { continue; }
            if let Some(name) = e.file_name().to_str().and_then(|s| s.strip_suffix(".shsave")) {
                entries.push((e.metadata()?.modified()?, name.to_owned()));
            }
        }
    }
    entries.sort_unstable_by(|a,b| b.cmp(a));
    Ok(entries.into_iter().map(|(_, name)| name).collect())
}

pub(super) enum Save {
    Slot(PathBuf, String),
    Live(Box<SavedWorldBlob>),
}

impl Save {
    //现场快照写入独立临时根目录，只压缩目标槽位和当前引用，正常存档不受影响。
    pub fn pack(self) -> Result<File, Box<dyn std::error::Error>> {
        let temp;
        let (root, slot) = match self {
            Save::Slot(root, slot) => (root, slot),
            Save::Live(blob) => {
                temp = tempfile::tempdir()?;
                save::write_save_files_atomic(temp.path(), &blob, Vec::new())?;
                (temp.path().to_owned(), "feedback".to_owned())
            }
        };
        let dir = save::saves_dir(&root);
        let main = format!("{slot}.shsave");
        let path = dir.join(&main);
        let before = metadata(&path)?.modified()?;
        let mut zip = ZipWriter::new(tempfile::tempfile()?);
        let opt = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let mut bytes = 0;
        let mut append = |name: &str| -> io::Result<()> {
            let path = dir.join(name);
            bytes += metadata(&path)?.len();
            if bytes > 200*MIB { return Err(io::Error::other(tr("ui.feedback.large"))); }
            zip.start_file(name, opt)?;
            io::copy(&mut File::open(path)?, &mut zip)?;
            Ok(())
        };
        append(&main)?;
        let base = dir.canonicalize()?;
        let mut missing = Vec::new();
        match save::feedback_regions(&path) {
            Ok(parts) => for part in parts {
                let name = format!("{slot}.regions/{part}");
                if !dir.join(&name).try_exists()? { missing.push(name); continue; }
                let mut expected = base.clone();
                expected.extend(name.split('/'));
                if dir.join(&name).canonicalize()? != expected { return Err("区域文件路径与存档不符".into()); }
                append(&name)?;
            },
            Err(e) => missing.push(e),
        }
        if !missing.is_empty() {
            zip.start_file("diagnostic.txt", opt)?;
            zip.write_all(missing.join("\n").as_bytes())?;
        }
        if metadata(&path)?.modified()? != before { return Err("存档正在写入，请稍后重新提交".into()); }
        let mut file = zip.finish()?;
        file.rewind()?;
        Ok(file)
    }
}

//选择时确定可见范围，发送时不再根据扩展名改变玩家的选择。
#[derive(Clone, Hash)]
pub(super) struct Attachment {
    pub path: PathBuf,
    pub kind: &'static str,
    pub size: u64,
}

impl Attachment {
    //只公示支持预览的媒体，私密栏接收任意普通文件。
    pub fn new(path: PathBuf, private: bool) -> Result<Self, String> {
        let size = metadata(&path).map_err(|e|e.to_string())?.len();
        let ext = path.extension().and_then(|s|s.to_str()).unwrap_or_default().to_ascii_lowercase();
        let (kind, limit) = match ext.as_str() {
            "jpeg"|"jpg"|"png"|"webp" if !private => ("image", 15),
            "mp4"|"webm" if !private => ("video", 100),
            _ => ("file", 200),
        };
        if size > limit*MIB || size == 0 && kind != "file" { return Err(tr("ui.feedback.formats").into()); }
        Ok(Self { path, kind, size })
    }
}

//原生多选对话框只返回绝对路径，按取消时不改动草稿。
#[cfg(windows)]
pub(super) fn choose(private: bool) -> Result<Vec<PathBuf>, String> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut buffer = vec![0u16; 32768];
    let filter: Vec<_> = if private {
        format!("{}\0*.*\0\0", tr("ui.feedback.all_files"))
    } else {
        "PNG, JPEG, WebP, MP4, WebM\0*.png;*.jpg;*.jpeg;*.webp;*.mp4;*.webm\0\0".into()
    }.encode_utf16().collect();
    //文件名缓冲区和过滤条件在整个模态调用期间保持有效。
    let mut d: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    d.lStructSize = std::mem::size_of_val(&d) as u32;
    d.lpstrFilter = filter.as_ptr();
    d.lpstrFile = buffer.as_mut_ptr();
    d.nMaxFile = buffer.len() as u32;
    d.Flags = OFN_EXPLORER | OFN_ALLOWMULTISELECT | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR;
    if unsafe { GetOpenFileNameW(&mut d) } == 0 {
        let e = unsafe { CommDlgExtendedError() };
        return if e == 0 { Ok(vec![]) } else { Err(format!("文件选择器错误 {e}")) };
    }
    let mut names = buffer.split(|n|*n==0).take_while(|s| !s.is_empty()).map(OsString::from_wide);
    let base = PathBuf::from(names.next().unwrap());
    let files: Vec<_> = names.map(|name|base.join(name)).collect();
    Ok(if files.is_empty() { vec![base] } else { files })
}
