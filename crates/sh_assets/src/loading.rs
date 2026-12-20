use crate::i18n::ExpectText as _;
use crate::{AssetPaths, error::Result, mod_manager::{DiscoveredMod, discover_base}, vfs::MountedPack};
use std::time::Instant;

//窗口先读取原版加载画卷，随后将同一个只读挂载交给加载线程。
pub struct BasePack {
    pub(crate) manifest: DiscoveredMod,
    pub(crate) pack: MountedPack,
}

impl BasePack {
    //客户端和无头服务端只打开一次主包索引。
    pub fn open(paths: &AssetPaths) -> Result<Self> {
        let manifest = discover_base(paths)?;
        let pack = MountedPack::open(&manifest)?;
        Ok(Self { manifest, pack })
    }

    //启动阶段只允许从主包读取画卷和字体。
    pub fn media(&self, path: &str) -> Result<Vec<u8>> {
        self.pack.read_rel_bytes(path.strip_prefix("stonehearth/").expect_text("assets.loading.start_up_resources_should_come"))
    }
}

//各阶段使用同一份文字更新日志、播放器画面和失败上下文。
pub struct Progress<'a> {
    notify: &'a mut dyn FnMut(u8, &str),
    start: Instant,
    pub stage: String,
}

impl<'a> Progress<'a> {
    //百分比表示阶段进度，耗时取自实际加载时钟。
    pub fn new(notify: &'a mut dyn FnMut(u8, &str)) -> Self {
        Self { notify, start: Instant::now(), stage: String::new() }
    }

    //保留每一个已执行的阶段，即使同一帧加载多个小包也能回查。
    pub fn stage(&mut self, percent: u8, label: impl Into<String>) {
        self.stage = label.into();
        log::info!(target: "mods", "[{percent:3}% +{}ms] {}", self.start.elapsed().as_millis(), self.stage);
        (self.notify)(percent, &self.stage);
    }
}
