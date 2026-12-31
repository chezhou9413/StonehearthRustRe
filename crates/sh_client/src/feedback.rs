pub(crate) mod announcements;
mod board;
mod form;
mod materials;
mod report;
mod window;

use std::{fs, hash::{DefaultHasher, Hash, Hasher}, path::{Path,PathBuf}, sync::{Arc,atomic::AtomicUsize}, thread::{self,JoinHandle}};
use egui::{Context,TextureHandle};
use serde::{Deserialize,Serialize};
use sh_assets::{AssetDatabase, i18n::tr, logger};
use sh_sim::GameWorld;
use materials::{Attachment, Material, Save};
use report::{Report, Upload, redact, tail};
pub(crate) use report::environment;
pub(crate) use materials::save_stress;

pub(crate) const GROUP: &str = "386067624";
pub(crate) const ICON: &str = "stonehearth/ui/game/bulletin/bulletin_list/images/row_quest.png";

//上传、公示和本机预设共用分类标识。
#[derive(Clone,Copy,Default,PartialEq,Eq,Hash,Serialize,Deserialize)]
#[serde(rename_all="lowercase")]
enum Kind {
    #[default]
    Bug, Suggestion, Mod, Api, Feature, Performance,
}

impl Kind {
    const ALL: [Kind;6] = [Self::Bug, Self::Mod, Self::Performance, Self::Suggestion, Self::Feature, Self::Api];
    //筛选使用固定标识。
    fn key(self) -> &'static str {
        match self {
            Self::Bug=>"bug",Self::Suggestion=>"suggestion",Self::Mod=>"mod",
            Self::Api=>"api",Self::Feature=>"feature",Self::Performance=>"performance",
        }
    }
    //显示名称跟随游戏语言。
    fn label(self) -> &'static str {
        tr(match self {
            Self::Bug=>"ui.feedback.bug",Self::Suggestion=>"ui.feedback.suggestion",Self::Mod=>"ui.feedback.mods",
            Self::Api=>"ui.feedback.api",Self::Feature=>"ui.feedback.feature",Self::Performance=>"ui.feedback.performance",
        })
    }
}

//普通联机玩家拿不到本机世界快照。
pub(crate) struct Source<'a> {
    pub root: &'a Path,
    pub playing: bool,
    pub saving: bool,
    pub world: Option<&'a GameWorld>,
}

#[derive(Clone,Default,Serialize,Deserialize)]
struct Preset {
    contact: String,
    kind: Kind,
    related: String,
    ids: Vec<u64>,
}

//反馈预设和公告阅读记录按系统用户分别存放，不写进存档。
fn user_file(name: &str) -> Result<PathBuf,String> {
    let root = std::env::var_os(if cfg!(windows) {"LOCALAPPDATA"} else {"HOME"}).ok_or("找不到用户配置目录")?;
    Ok(PathBuf::from(root).join("StonehearthRustRe").join(name))
}

impl Preset {
    //没有提交记录时使用空白表单。
    fn read() -> Result<Self,String> {
        let path = user_file("feedback.json")?;
        if !path.try_exists().map_err(|e|e.to_string())? { return Ok(Self::default()); }
        let file = fs::File::open(path).map_err(|e|e.to_string())?;
        serde_json::from_reader(file).map_err(|e|e.to_string())
    }

    //落盘只保存成功提交过的预设，报告和附件不持久化。
    fn write(&self) -> Result<(),Box<dyn std::error::Error>> {
        let path = user_file("feedback.json")?;
        let parent = path.parent().unwrap();
        fs::create_dir_all(parent)?;
        let file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(file.as_file(), self)?;
        file.persist(path)?;
        Ok(())
    }
}

#[derive(Default,PartialEq,Eq,Clone,Copy)]
enum Tab { #[default] Form, Public, Mine }

struct Frame {
    data: Arc<[u8]>,
    preview: TextureHandle,
}

type Worker<T> = Option<JoinHandle<Result<T,String>>>;

//表单关闭只隐藏草稿，成功收到编号才清空本次材料。
#[derive(Default)]
pub(crate) struct Feedback {
    pub open: bool,
    pub capture: bool,
    preset: Preset,
    tab: Tab,
    board: board::Board,
    description: String,
    previous: bool,
    log: String,
    environment: Option<String>,
    preview: bool,
    frame: Option<Frame>,
    encode: Worker<(Vec<u8>,egui::ColorImage)>,
    attachments: Vec<Attachment>,
    picker: Worker<(Vec<PathBuf>, bool)>,
    slots: Vec<String>,
    slot: String,
    live: bool,
    available: Vec<Result<Material,String>>,
    checked: [bool;2],
    notice: String,
    nonce: Option<(u64,String)>,
    progress: Arc<AtomicUsize>,
    upload: Worker<(u64, Preset, Option<String>)>,
    issue: Option<u64>,
}

impl Feedback {
    //首次进入主菜单时恢复预设并检查上次的程序异常。
    pub fn check_crash(&mut self) {
        match Preset::read() {
            Ok(saved) => self.preset = saved,
            Err(e) => self.notice = e,
        }
        if logger::file_error().is_some() { return; }
        match tail(true) {
            Ok(log) if log.contains("[ERROR] [panic] [panic]") || log.contains("[ERROR] [render] [gpu]") => {
                self.preset.kind = Kind::Bug;
                self.previous = true;
                self.open = true;
                self.notice = tr("ui.feedback.detected").into();
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => log::warn!("{} {e}", tr("ui.feedback.read_failed")),
        }
    }

    //快捷键只请求本次场景，尚未确认的草稿保持不变。
    pub fn quick(&mut self, playing: bool) {
        self.open = true;
        self.tab = Tab::Form;
        self.preview = false;
        if self.upload.is_none() && self.encode.is_none() && self.picker.is_none() && self.attachments.len() < 12 {
            self.capture = playing;
        }
    }

    //后台完成显卡回读、编码和预览缩放。
    pub fn capture_frame(&mut self, read: Result<impl FnOnce()->Result<Vec<u8>,String>+Send+'static, String>) {
        self.capture = false;
        self.frame = None;
        self.nonce = None;
        match read {
            Err(e) => self.notice = e,
            Ok(read) => self.encode = Some(thread::spawn(move || {
                let data = read()?;
                let img = image::load_from_memory(&data).map_err(|e|e.to_string())?.thumbnail(700,390).into_rgb8();
                Ok((data,egui::ColorImage::from_rgb([img.width() as usize,img.height() as usize],&img)))
            })),
        }
    }

    //切换上次日志时不混入本次会话内容。
    fn load_log(&mut self) {
        let result = match logger::file_error() {
            Some(e) => Err(e.to_owned()),
            None => tail(self.previous).map_err(|e| e.to_string()),
        };
        self.log = match result {
            Ok(text) => redact(&text),
            Err(e) => { self.notice = format!("{} {e}",tr("ui.feedback.read_failed")); String::new() }
        };
    }

    //只在首次展开时读取磁盘目录和当前模组。
    fn prepare(&mut self, source: &Source, assets: &AssetDatabase, snapshot: impl FnOnce()->String) {
        self.environment = Some(snapshot());
        self.load_log();
        if !assets.resources.active_mods.iter().any(|m|m.namespace == self.preset.related) { self.preset.related.clear(); }
        match materials::slots(source.root) {
            Ok(slots) => self.slots = slots,
            Err(e) => self.notice = e.to_string(),
        }
        self.available = vec![materials::latest(false), materials::latest(true)];
        for (value, item) in self.checked.iter_mut().zip(&self.available) { *value &= item.is_ok(); }
        if source.world.is_none() { self.live = false; }
        if !source.playing { self.capture = false; }
    }

    //从所有入口统一检查附件数量与大小。
    fn attach(&mut self, paths: Vec<PathBuf>, private: bool) {
        for path in paths {
            if let Some(existing) = self.attachments.iter_mut().find(|a| a.path == path) {
                if private { existing.kind = "file"; }
                continue;
            }
            if self.attachments.len() + usize::from(self.frame.is_some()) >= 12 {
                self.notice = tr("ui.feedback.formats").into();
                return;
            }
            match Attachment::new(path, private) {
                Ok(file) => self.attachments.push(file),
                Err(e) => self.notice = e,
            }
        }
    }

    //异步操作成功后再替换表单状态。
    fn receive(&mut self, ctx:&Context) {
        if let Some(result) = completed(&mut self.upload) {
            match result {
                Ok((number,preset,warning)) => {
                    *self = Self { open:self.open, issue:Some(number), preset, notice:warning.unwrap_or_default(), ..Default::default() };
                }
                Err(e) => self.notice = format!("{} {e}",tr("ui.feedback.failed")),
            }
        }
        if let Some(result) = completed(&mut self.encode) {
            match result {
                Ok((data,preview)) => self.frame = Some(Frame {data:data.into(),preview:ctx.load_texture("feedback_scene",preview,Default::default())}),
                Err(e) => self.notice = e,
            }
        }
        if let Some(result) = completed(&mut self.picker) {
            match result { Ok((paths, private)) => self.attach(paths, private), Err(e) => self.notice = e }
        }
    }

    //预览和提交使用相同的公开描述。
    fn public_text(&self) -> String {
        let p = &self.preset;
        let mut description = self.description.trim().to_owned();
        if p.kind == Kind::Mod && !p.related.is_empty() { description = format!("[{}] {description}",p.related); }
        description
    }

    //只生成公示文本，预览时不重复编码模组或复制日志。
    fn summary(&self) -> String {
        format!("[{}] v{}\n\n{}",self.preset.kind.label(),env!("CARGO_PKG_VERSION"),self.public_text())
    }

    //版本和模组清单仅取自已加载内容，排除信任配置和本机路径。
    fn report(&self, assets:&AssetDatabase) -> Report {
        let p = &self.preset;
        Report {
            nonce:String::new(), kind:p.kind, version:env!("CARGO_PKG_VERSION"), description:self.public_text(),
            contact:p.contact.trim().to_owned(), environment:self.environment.clone().unwrap_or_default(),
            previous:self.previous, log:self.log.clone(),
            mods:serde_json::to_vec_pretty(&assets.resources.active_mods).unwrap(),
        }
    }

    //同一草稿超时后沿用提交标识，编辑过的内容作为新请求。
    fn submit(&mut self, assets:&AssetDatabase, source:&Source) -> Result<(),String> {
        let mut report = self.report(assets);
        if self.description.trim().is_empty() { return Err(tr("ui.feedback.required").into()); }
        let c = &report.contact;
        let qq = (5..=12).contains(&c.len()) && c.bytes().all(|b|b.is_ascii_digit()) && !c.starts_with('0');
        let mail = c.split_once('@').is_some_and(|(a,b)| !a.is_empty() && b.contains('.') && !b.starts_with('.') && !b.ends_with('.') && !b.contains('@'));
        if !(qq || mail) || c.len()>254 || c.chars().any(char::is_whitespace) || report.description.to_lowercase().contains(&c.to_lowercase()) {
            return Err(tr("ui.feedback.invalid_contact").into());
        }
        if !self.slot.is_empty() && source.saving { return Err(tr("ui.feedback.busy_save").into()); }
        let mut h = DefaultHasher::new();
        (&report.description,c,report.kind,self.previous,&self.attachments,&self.slot,self.live,self.checked).hash(&mut h);
        let signature = h.finish();
        if self.nonce.as_ref().is_none_or(|n|n.0!=signature) {
            let mut bytes = [0u8; 16];
            getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
            let n = u128::from_le_bytes(bytes);
            self.nonce = Some((signature,format!("{n:032x}")));
        }
        report.nonce.clone_from(&self.nonce.as_ref().unwrap().1);
        let save = if self.live {
            let world = source.world.ok_or(tr("ui.feedback.no_live"))?;
            Some(Save::Live(Box::new(sh_sim::save::prepare_save_payload(world, "feedback", false))))
        } else if self.slot.is_empty() { None } else { Some(Save::Slot(source.root.to_owned(),self.slot.clone())) };
        let diagnostics = self.available.iter().zip(self.checked).filter(|(_,on)|*on)
            .flat_map(|(m,_)|m.as_ref().unwrap().paths.clone()).collect();
        self.progress = Arc::default();
        let work = Upload { report, attachments:self.attachments.clone(), frame:self.frame.as_ref().map(|f|f.data.clone()),
            save, diagnostics, progress:self.progress.clone() };
        let mut preset = self.preset.clone();
        self.notice.clear();
        self.upload = Some(thread::spawn(move || {
            let number = work.send().map_err(|e|e.to_string())?;
            preset.contact = preset.contact.trim().to_owned();
            preset.ids.insert(0,number);
            preset.ids.truncate(100);
            let warning = preset.write().err().map(|e|e.to_string());
            Ok((number,preset,warning))
        }));
        Ok(())
    }
}

//只回收已结束的任务，渲染线程无需等候网络或磁盘。
fn completed<T>(job:&mut Worker<T>) -> Option<Result<T,String>> {
    if !job.as_ref().is_some_and(JoinHandle::is_finished) { return None; }
    Some(job.take().unwrap().join().unwrap_or_else(|_|Err("反馈后台任务异常结束".into())))
}
