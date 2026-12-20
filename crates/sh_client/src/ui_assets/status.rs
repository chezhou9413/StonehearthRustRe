use sh_assets::i18n as lang;
use egui::{TextureHandle, Vec2};
use sh_assets::AssetDatabase;

//睡眠、吹哨和警戒共用状态效果，启动时解析并上传连续帧。
pub(crate) struct StatusEffect {
    pub bone: String,
    pub size: Vec2,
    pub offset: Vec2,
    rate: f32,
    duration: Option<f32>,
    frames: Vec<TextureHandle>,
}

impl StatusEffect {
    //材质指定的帧数从零开始计数，贴图路径保留资源包覆盖。
    pub fn load(assets: &AssetDatabase, uri: &str,
        load: &impl Fn(&str, &str) -> Result<TextureHandle, String>) -> Result<Self, String> {
        let doc = assets.registry.load_merged_json(&assets.vfs, uri).map_err(|e| lang::trf("ui.assets.loading_failed", &[format_args!("{uri}"), format_args!("{e}")]))?;
        let status = &doc["tracks"]["unit_status_effect"];
        let sampler = &status["material"]["samplers"][0];
        let field = |name: &str| lang::trf("ui.assets.state_effects_effective", &[format_args!("{uri}"), format_args!("{name}")]);
        let number = |key: &str| status[key].as_f64().map(|x| x as f32).ok_or_else(|| field(key));
        let bone = status["bone"].as_str().ok_or_else(|| field("bone"))?.to_owned();
        let size = Vec2::new(number("width")?, number("height")?);
        let offset = Vec2::new(number("xOffset")?, number("yOffset")?);
        let duration = status.get("duration").map(|_| number("duration").map(|v| v / 1000.0)).transpose()?;
        let rate = sampler["frameRate"].as_f64().filter(|r| *r > 0.0).ok_or_else(|| field("frameRate"))? as f32;
        let count = sampler["numAnimationFrames"].as_u64().filter(|n| *n > 0).ok_or_else(|| field("numAnimationFrames"))?;
        let stem = sampler["map"].as_str().and_then(|s| s.strip_suffix(".png")).ok_or_else(|| field("map"))?;
        let mut frames = Vec::new();
        for frame in 0..count {
            let path = format!("stonehearth/data/horde/{stem}{frame:02}.png");
            frames.push(load(&path, &path)?);
        }
        Ok(Self { bone, size, offset, rate, duration, frames })
    }

    //动画时间由模拟步进提供，暂停和变速时图标随动作同步。
    pub fn frame(&self, seconds: f32) -> Option<&TextureHandle> {
        if self.duration.is_some_and(|end| seconds >= end) { return None; }
        Some(self.looping_frame(seconds))
    }

    //持续气泡由居民的行为决定结束时间，画面按材质帧率循环。
    pub fn looping_frame(&self, seconds: f32) -> &TextureHandle {
        &self.frames[(seconds * self.rate) as usize % self.frames.len()]
    }
}
