use image::RgbaImage;
use sh_assets::AssetDatabase;
use sh_sim::PLAYER_COLORS;

use super::{IMAGES, Notice};

//普通指令保留单人原色，联机使用同一前景和发令玩家的底色。
pub(super) fn order_layer(image: u32, owner: Option<u8>) -> u32 {
    image * (PLAYER_COLORS.len() as u32 + 1) + owner.map_or(0, |id| 1 + u32::from(id))
}

//工地警示自带底色，紧接在普通指令图层之后。
pub(super) fn layer(kind: Notice, owner: u8) -> u32 {
    let group = match kind { Notice::Material => 0, Notice::Blocked => 1 };
    order_layer(IMAGES.len() as u32, None) + (group * PLAYER_COLORS.len() + usize::from(owner)) as u32
}

//图集与普通界面共用资源覆盖，解码失败时指出原始路径。
fn read(assets: &AssetDatabase, path: &str) -> Result<RgbaImage, String> {
    let bytes = assets.read_media(path).map_err(|err| format!("读取活动标记 {path} 失败，{err}"))?;
    image::load_from_memory(&bytes).map(|img| img.to_rgba8())
        .map_err(|err| format!("解码活动标记 {path} 失败，{err}"))
}

//取效果中状态图标的两个采样器，材质相对路径以场景资源目录为根。
fn maps(assets: &AssetDatabase, uri: &str) -> Result<(RgbaImage, RgbaImage), String> {
    let effect = assets.registry.load_merged_json(&assets.vfs, uri).map_err(|e| format!("{uri} 加载失败，{e}"))?;
    let samplers = effect["tracks"].as_object().and_then(|tracks| tracks.values()
        .find(|t| t["type"] == "unit_status_effect"))
        .and_then(|t| t["material"]["samplers"].as_array())
        .ok_or_else(|| format!("{uri} 缺少工地警示材质"))?;
    let load = |key: &str| {
        let map = samplers.iter().find(|s| s["name"] == key).and_then(|s| s["map"].as_str())
            .ok_or_else(|| format!("{uri} 缺少 {key} 贴图"))?;
        let path = if map.starts_with("materials/") {
            format!("stonehearth/data/horde/{map}")
        } else {
            assets.registry.resolve_uri(map, "").map_err(|e| format!("{uri} 的 {key} 无效，{e}"))?
        };
        read(assets, &path)
    };
    Ok((load("backgroundMap")?, load("albedoMap")?))
}

//只给底图染色，前景按自身透明度混合，最终轮廓沿用底图透明度。
fn append(pixels: &mut Vec<u8>, bg: &RgbaImage, fg: &RgbaImage, color: [u8; 3]) {
    for (bg, fg) in bg.pixels().zip(fg.pixels()) {
        let a = u32::from(fg[3]);
        for c in 0..3 {
            let base = (u32::from(bg[c]) * u32::from(color[c]) + 127) / 255;
            pixels.push(((base * (255 - a) + u32::from(fg[c]) * a + 127) / 255) as u8);
        }
        pixels.push(bg[3]);
    }
}

//普通活动标记共用底图，工地缺料和断路分别读取各自的效果定义。
pub(super) fn load(assets: &AssetDatabase) -> Result<(wgpu::Extent3d, Vec<u8>), String> {
    let background = read(assets, "stonehearth/data/horde/materials/thoughts/default_overlay.png")?;
    let (width, height) = background.dimensions();
    let layers = IMAGES.len() * (1 + PLAYER_COLORS.len()) + 2 * PLAYER_COLORS.len();
    let mut pixels = Vec::with_capacity((width * height * 4) as usize * layers);
    for name in IMAGES {
        let foreground = read(assets, &format!("stonehearth/data/horde/materials/{name}.png"))?;
        if foreground.dimensions() != (width, height) {
            return Err(format!("活动标记 {name} 与底图尺寸不匹配"));
        }
        append(&mut pixels, &background, &foreground, [255; 3]);
        for color in PLAYER_COLORS { append(&mut pixels, &background, &foreground, color); }
    }
    let rules = &assets.building_monitor;
    for uri in [&rules.material_effect, &rules.blocked_effect] {
        let (bg, fg) = maps(assets, uri)?;
        if bg.dimensions() != (width, height) || fg.dimensions() != (width, height) {
            return Err(format!("工地警示 {uri} 的底图和前景尺寸须为 {width} × {height}"));
        }
        for color in PLAYER_COLORS { append(&mut pixels, &bg, &fg, color); }
    }
    Ok((wgpu::Extent3d { width, height, depth_or_array_layers: layers as u32 }, pixels))
}
