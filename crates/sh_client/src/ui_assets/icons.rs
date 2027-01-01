use egui::{Context, Id, TextureHandle};
use sh_sim::SaveSlotMeta;
use std::collections::HashMap;

use super::UiTextures;

//DX12 的 2048 个采样器槽还要容纳场景、人物、在途帧和本帧新上传的贴图。
const MAX_ICONS: usize = 1024;

//按使用顺序批量释放冷门图标，避免浏览过的配方、商人与蓝图常驻显存。
#[derive(Default)]
pub(super) struct IconCache {
    entries: HashMap<String, (u64, Option<TextureHandle>)>,
    clock: u64,
}

impl IconCache {
    //缺图也记录访问，避免每帧重新读盘。
    pub fn get(&mut self, key: &str) -> Option<&Option<TextureHandle>> {
        let (used, texture) = self.entries.get_mut(key)?;
        self.clock += 1;
        *used = self.clock;
        Some(texture)
    }

    //达到上限才选出最久未使用的四分之一，热路径只更新计数。
    pub fn insert(&mut self, key: String, texture: Option<TextureHandle>) {
        if self.entries.len() >= MAX_ICONS {
            let mut ages: Vec<_> = self.entries.values().map(|(used, _)| *used).collect();
            let cutoff = *ages.select_nth_unstable(MAX_ICONS / 4).1;
            self.entries.retain(|_, (used, _)| *used >= cutoff);
        }
        self.clock += 1;
        self.entries.insert(key, (self.clock, texture));
    }

    //蓝图删除时立即失效。
    pub fn remove(&mut self, key: &str) {
        self.entries.remove(key);
    }
}

impl UiTextures {
    //同一张截图在标题页和列表间共享，覆盖存档后按图片内容刷新。
    pub fn save_thumbnail(&mut self, ctx: &Context, meta: &SaveSlotMeta) -> Option<TextureHandle> {
        if meta.thumbnail.is_empty() { return None; }
        let key = format!("save/{}", Id::new(&meta.thumbnail).value());
        if let Some(cached) = self.dynamic_icons.get(&key) { return cached.clone(); }
        let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&meta.thumbnail), image::ImageFormat::Jpeg);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(192);
        limits.max_image_height = Some(192);
        reader.limits(limits);
        let texture = reader.decode().inspect_err(|e| log::warn!("无法读取存档 {} 的缩略图。{e}", meta.slot_id))
            .ok().map(|img| {
                let rgb = img.into_rgb8();
                let size = [rgb.width() as usize, rgb.height() as usize];
                ctx.load_texture("save_thumbnail", egui::ColorImage::from_rgb(size, &rgb), egui::TextureOptions::LINEAR)
            });
        self.dynamic_icons.insert(key, texture.clone());
        texture
    }
}
