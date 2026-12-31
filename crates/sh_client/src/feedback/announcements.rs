use super::{Worker, completed, report::{SITE, agent}, user_file};
use serde::{Deserialize, Serialize};
use std::{fs, sync::LazyLock, thread, time::{Duration, Instant}};

mod window;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const HISTORY: &str = "announcements.json";
static CLIENT: LazyLock<ureq::Agent> = LazyLock::new(agent);

//在线消息只在有效期内展示，开屏公告由作者决定是否每次启动提醒。
#[derive(Deserialize, Serialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
enum Mode {
    Startup { repeat: bool },
    Popup { remaining: u32 },
}

//来自发布服务的文本不解析成游戏指令、富文本或资源引用。
#[derive(Deserialize, Serialize)]
struct Article {
    id: u64,
    title: String,
    date: String,
    body: String,
    #[serde(flatten)]
    mode: Mode,
}

//游标只标识当前版本可见的文章，内容没有变化时服务器返回空响应。
#[derive(Deserialize)]
struct Feed {
    cursor: String,
    items: Vec<Article>,
}

//仅缓存更新公告供离线翻阅。已读编号和联网选择由本机所有城镇共享。
#[derive(Default, Deserialize, Serialize)]
struct History {
    version: String,
    offline: bool,
    seen: Vec<u64>,
    updates: Vec<Article>,
}

impl History {
    //升级后重新取得适用的文章，保留跨版本通用的已读记录。
    fn read() -> Result<Self, Box<dyn std::error::Error>> {
        let path = user_file(HISTORY)?;
        let mut saved: Self = if path.try_exists()? {
            serde_json::from_reader(fs::File::open(path)?)?
        } else {
            Self::default()
        };
        if saved.version != VERSION {
            saved.updates.clear();
            saved.version = VERSION.into();
        }
        Ok(saved)
    }

    //同目录原子替换，避免中途退出损坏已读记录。
    fn write(&self) -> Result<(), Box<dyn std::error::Error>> {
        let path = user_file(HISTORY)?;
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let temp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(temp.as_file(), self)?;
        temp.persist(path)?;
        Ok(())
    }
}

//请求仅携带版本和公告编号，复用反馈站的专用证书与连接池。
fn fetch(cursor: Option<String>) -> Result<Option<(Feed, Instant)>, Box<dyn std::error::Error>> {
    let mut req = CLIENT.get(format!("{SITE}/api/announcements")).query("version", VERSION);
    if let Some(after) = cursor { req = req.query("after", after); }
    let mut res = req.config().timeout_global(Some(Duration::from_secs(50))).build().call()?;
    match res.status().as_u16() {
        204 => Ok(None),
        200 => {
            let raw = res.body_mut().with_config().limit(1024 * 1024).read_to_string()?;
            Ok(Some((serde_json::from_str(&raw)?, Instant::now())))
        }
        code => Err(format!("HTTP {code}").into()),
    }
}

//每个客户端至多有一个等待中的请求。开局、切换存档和返回标题时保留状态。
#[derive(Default)]
pub(crate) struct Announcements {
    pub open: bool,
    selected: Option<u64>,
    automatic: bool,
    history: History,
    live: Vec<(Article, Instant)>,
    startup: Option<u64>,
    cursor: Option<String>,
    request: Worker<Option<(Feed, Instant)>>,
    unavailable_until: Option<Instant>,
    save_failed: bool,
}

impl Announcements {
    //仅在首次创建客户端时读取本地记录并启动后台同步。
    pub fn start(&mut self) {
        match History::read() {
            Ok(history) => self.history = history,
            Err(err) => {
                log::warn!("读取公告记录失败：{err}");
                self.history.version = VERSION.into();
            }
        }
        self.poll();
    }

    //只在内容、已读状态或联网选择改变时落盘。
    fn persist(&mut self) {
        self.save_failed = self.history.write().inspect_err(|e| log::warn!("保存公告记录失败：{e}")).is_err();
    }

    //固定以收到响应的时刻计算有效期，切到后台也不延长弹窗寿命。
    fn receive(&mut self, feed: Feed, received: Instant) {
        let first = self.cursor.is_none();
        self.cursor = Some(feed.cursor);
        self.live.clear();
        self.history.updates.clear();
        for item in feed.items {
            match item.mode {
                Mode::Startup { .. } => self.history.updates.push(item),
                Mode::Popup { remaining } => {
                    self.live.push((item, received + Duration::from_secs(remaining.into())));
                }
            }
        }
        if first {
            self.startup = self.history.updates.first().filter(|item| {
                matches!(item.mode, Mode::Startup { repeat: true }) || !self.history.seen.contains(&item.id)
            }).map(|item| item.id);
        } else if self.startup != self.history.updates.first().map(|item| item.id) {
            self.startup = None;
        }
        self.persist();
    }

    //只回收已完成的网络任务。连接失败时保留离线记录并降低同步频率。
    pub fn poll(&mut self) {
        if self.history.offline { return; }
        let now = Instant::now();
        if let Some(result) = completed(&mut self.request) {
            match result {
                Ok(result) => {
                    self.unavailable_until = None;
                    if let Some((feed, at)) = result { self.receive(feed, at); }
                }
                Err(error) => {
                    if self.unavailable_until.is_none() { log::warn!("获取游戏公告失败：{error}"); }
                    self.unavailable_until = Some(now + Duration::from_secs(60));
                }
            }
        }
        self.live.retain(|(_, until)| now < *until);
        if self.open && !self.items().any(|a| Some(a.id) == self.selected) {
            if self.automatic { self.open = false; }
            let first = self.items().next().map(|item| item.id);
            self.selected = first;
        }
        if self.request.is_none() && self.unavailable_until.is_none_or(|until| now >= until) {
            let cursor = self.cursor.clone();
            self.request = Some(thread::spawn(move || fetch(cursor).map_err(|e| e.to_string())));
        }
    }

    //在线消息排在更新记录前面，窗口和翻页共用顺序。
    fn items(&self) -> impl Iterator<Item=&Article> {
        self.live.iter().map(|(item, _)| item).chain(self.history.updates.iter())
    }

    //优先显示有时限的消息，更新说明只在标题界面自动打开。
    pub fn pending(&self, title: bool) -> Option<u64> {
        if self.open || self.history.offline { return None; }
        let popup = self.live.iter().find(|(a, _)| !self.history.seen.contains(&a.id)).map(|(a, _)| a.id);
        popup.or(self.startup.filter(|_| title))
    }

    //自动打开的消息撤回或到期后直接关闭，不把玩家切换到其他文章。
    pub fn prompt(&mut self, id: u64) {
        self.selected = Some(id);
        self.open = true;
        self.automatic = true;
    }

    //玩家可以从标题或系统菜单随时重新打开公告。
    pub fn browse(&mut self) {
        let first = self.items().next().map(|item| item.id);
        self.selected = first;
        self.automatic = false;
        self.open = true;
        if self.request.is_none() { self.unavailable_until = None; }
    }

    //真正翻过或关闭文章时才确认阅读，避免在加载、失焦时直接标成已读。
    fn acknowledge(&mut self) {
        let Some(id) = self.selected else { return };
        if self.startup == Some(id) { self.startup = None; }
        if self.history.seen.contains(&id) { return; }
        if self.history.seen.len() == 128 { self.history.seen.remove(0); }
        self.history.seen.push(id);
        self.persist();
    }

    //关闭联网时移除临时消息，重新启用时向服务器取得完整列表。
    fn set_online(&mut self, online: bool) {
        self.history.offline = !online;
        self.request = None;
        self.unavailable_until = None;
        self.cursor = None;
        self.startup = None;
        self.live.clear();
        self.selected = self.history.updates.first().map(|item| item.id);
        self.automatic = false;
        self.persist();
    }
}
