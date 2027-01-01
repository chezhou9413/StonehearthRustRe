use sh_assets::i18n as lang;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use egui::{ColorImage, Context, TextureHandle, TextureOptions, TextureWrapMode};
use sh_assets::AssetDatabase;
use sh_assets::defs::{CropId, ResourceId};
use sh_sim::JobId;

use crate::portrait_renderer::PortraitRenderer;

mod icons;
mod status;

type PortraitCacheKey = (sh_sim::CitizenRace, sh_sim::OutfitStyle, usize, bool);

//常驻 GPU 的肖像纹理上限，连续重掷时自动淘汰最久条目避免显存膨胀。
const MAX_PORTRAIT_TEXTURES: usize = 96;

//界面常驻贴图与按路径共享的图标缓存。
pub struct UiTextures {
    pub(crate) sleep: status::StatusEffect,
    pub(crate) whistle: status::StatusEffect,
    pub(crate) alert: status::StatusEffect,
    pub build_menu: TextureHandle,
    pub(crate) building_icons: [TextureHandle; 7],
    pub(crate) tool_icons: TextureHandle,
    pub(crate) extra_workshops: Arc<[(JobId, Option<String>)]>,
    crop_fallow: TextureHandle,
    berry: TextureHandle,
    //当前王国的界面主题。
    active_kingdom: sh_sim::KingdomKind,
    //物品、作物、家具和建筑预览共用，缺图也只查询一次。
    dynamic_icons: icons::IconCache,
    //按种族、装束与外观编号缓存人物肖像（支持三大派系服饰与全部精细外观组合）。
    citizen_portraits: HashMap<PortraitCacheKey, Option<TextureHandle>>,
    portrait_order: VecDeque<PortraitCacheKey>,
    portrait_renderer: PortraitRenderer,
}

//按当前派系替换界面贴图。
fn kingdom_ui_override(kingdom: sh_sim::KingdomKind, vfs_path: &str) -> &str {
    match (kingdom, vfs_path) {
        (sh_sim::KingdomKind::RayyasChildren, "stonehearth/ui/game/start_menu/images/dock.png") => "rayyas_children/ui/start_menu/dock.png",
        (sh_sim::KingdomKind::RayyasChildren, "stonehearth/ui/game/start_menu/images/town.png") => "rayyas_children/ui/start_menu/town.png",
        (sh_sim::KingdomKind::RayyasChildren, "stonehearth/ui/game/unit_frame/images/bg_border.png") => "rayyas_children/ui/unit_frame/bg_border.png",
        (sh_sim::KingdomKind::RayyasChildren, "stonehearth/ui/game/unit_frame/images/command_button_bg.png") => "rayyas_children/ui/unit_frame/command_button_bg.png",
        (sh_sim::KingdomKind::RayyasChildren, "stonehearth/ui/root/css/images/input/checkbox.png") => "rayyas_children/ui/input/checkbox.png",
        (sh_sim::KingdomKind::RayyasChildren, "stonehearth/ui/root/css/images/gui/button.png") => "rayyas_children/ui/gui/button.png",
        (sh_sim::KingdomKind::RayyasChildren, "stonehearth/ui/root/css/images/gui/panel.png") => "rayyas_children/ui/gui/panel.png",
        (sh_sim::KingdomKind::RayyasChildren, "stonehearth/ui/root/css/images/gui/title.png") => "rayyas_children/ui/gui/title.png",
        (sh_sim::KingdomKind::RayyasChildren, "stonehearth/ui/root/css/images/gui/well.png") => "rayyas_children/ui/gui/well.png",
        (sh_sim::KingdomKind::RayyasChildren, "stonehearth/ui/root/css/images/gui/well2.png") => "rayyas_children/ui/gui/well2.png",
        (sh_sim::KingdomKind::RayyasChildren, "stonehearth/ui/root/css/images/gui/tab.png") => "rayyas_children/ui/gui/tab.png",
        (sh_sim::KingdomKind::RayyasChildren, "stonehearth/ui/root/css/images/gui/tab_active.png") => "rayyas_children/ui/gui/tab_active.png",
        (sh_sim::KingdomKind::NorthernAlliance, "stonehearth/ui/game/start_menu/images/dock.png") => "northern_alliance/ui/start_menu/dock.png",
        (sh_sim::KingdomKind::NorthernAlliance, "stonehearth/ui/game/start_menu/images/town.png") => "northern_alliance/ui/start_menu/town.png",
        (sh_sim::KingdomKind::NorthernAlliance, "stonehearth/ui/game/unit_frame/images/bg_border.png") => "northern_alliance/ui/unit_frame/bg_border.png",
        (sh_sim::KingdomKind::NorthernAlliance, "stonehearth/ui/game/unit_frame/images/command_button_bg.png") => "northern_alliance/ui/unit_frame/command_button_bg.png",
        (sh_sim::KingdomKind::NorthernAlliance, "stonehearth/ui/root/css/images/input/checkbox.png") => "northern_alliance/ui/input/checkbox.png",
        (sh_sim::KingdomKind::NorthernAlliance, "stonehearth/ui/root/css/images/gui/button.png") => "northern_alliance/ui/gui/button.png",
        (sh_sim::KingdomKind::NorthernAlliance, "stonehearth/ui/root/css/images/gui/panel.png") => "northern_alliance/ui/gui/panel.png",
        (sh_sim::KingdomKind::NorthernAlliance, "stonehearth/ui/root/css/images/gui/title.png") => "northern_alliance/ui/gui/title.png",
        (sh_sim::KingdomKind::NorthernAlliance, "stonehearth/ui/root/css/images/gui/well.png") => "northern_alliance/ui/gui/well.png",
        (sh_sim::KingdomKind::NorthernAlliance, "stonehearth/ui/root/css/images/gui/well2.png") => "northern_alliance/ui/gui/well2.png",
        (sh_sim::KingdomKind::NorthernAlliance, "stonehearth/ui/root/css/images/gui/tab.png") => "northern_alliance/ui/gui/tab.png",
        (sh_sim::KingdomKind::NorthernAlliance, "stonehearth/ui/root/css/images/gui/tab_active.png") => "northern_alliance/ui/gui/tab_active.png",
        _ => vfs_path,
    }
}

impl UiTextures {
    //从虚拟文件系统加载常驻界面贴图。
    pub fn load(ctx: &Context, assets: &AssetDatabase) -> Result<Self, String> {
        let read_image = |path: &str| -> Result<image::RgbaImage, String> {
            let bytes = assets.read_media(path)
                .map_err(|e| lang::trf("ui.assets.read_original_ui_stickers_failed", &[format_args!("{path}"), format_args!("{e}")]))?;
            image::load_from_memory(&bytes)
                .map(|img| img.into_rgba8())
                .map_err(|e| lang::trf("ui.assets.decoding_png_paste_failed", &[format_args!("{path}"), format_args!("{e}")]))
        };
        let load = |name: &str, path: &str| -> Result<TextureHandle, String> {
            let img = read_image(path)?;
            let size = [img.width() as usize, img.height() as usize];
            let color_image = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
            Ok(ctx.load_texture(name, color_image, TextureOptions::LINEAR))
        };

        let berry_path = "stonehearth/entities/food/berries/berry_basket/berry_basket.png";
        let berry = load("res_berry", berry_path)?;
        let mut dynamic_icons = icons::IconCache::default();
        dynamic_icons.insert(berry_path.to_owned(), Some(berry.clone()));
        //建造栏已有的图标由原版挂载提供，其他操作共用随客户端分发的图集。
        let building_icon = |name: &str| load(name, &format!("{}/{name}.png", crate::ui_build_designer::BD3));
        let tools = image::load_from_memory(include_bytes!("../assets/tool_icons.png"))
            .map_err(|e| format!("无法读取工具图标 tool_icons.png，{e}"))?.into_rgba8();
        let tools = ColorImage::from_rgba_unmultiplied([tools.width() as usize, tools.height() as usize], tools.as_raw());
        Ok(Self {
            sleep: status::StatusEffect::load(assets, "stonehearth/data/rigs/entities/humans/effects/sleep.json", &load)?,
            whistle: status::StatusEffect::load(assets, "stonehearth/data/rigs/entities/humans/effects/whistle.json", &load)?,
            alert: status::StatusEffect::load(assets, &assets.vanilla.constants.melee.taunt_effect, &load)?,
            build_menu: load("ui_build", "stonehearth/ui/game/start_menu/images/build.png")?,
            building_icons: [
                building_icon("system_menu/images/new_icon")?,
                building_icon("system_menu/images/save_icon")?,
                building_icon("system_menu/images/template_icon")?,
                building_icon("system_menu/images/delete_icon")?,
                building_icon("tool_status/images/clear")?,
                building_icon("tool_status/images/undo")?,
                building_icon("tool_status/images/redo")?,
            ],
            tool_icons: ctx.load_texture("tool_icons", tools, TextureOptions::LINEAR),
            extra_workshops: extra_workshops(assets)?,
            crop_fallow: load("ui_crop_fallow", "stonehearth/services/server/farming/data/fallow.png")?,
            active_kingdom: sh_sim::KingdomKind::Ascendancy,
            dynamic_icons,
            berry,
            citizen_portraits: HashMap::new(),
            portrait_order: VecDeque::with_capacity(MAX_PORTRAIT_TEXTURES),
            portrait_renderer: PortraitRenderer::new(),
        })
    }

    //切换当前局内 UI 主题派系（主菜单与开局页面保持默认主题）。
    pub fn set_ui_kingdom(&mut self, kingdom: sh_sim::KingdomKind) {
        self.active_kingdom = kingdom;
    }

    //首次查看反馈群时，只上传分享卡中的方形二维码和四周留白。
    pub fn feedback_qr(&mut self, ctx: &Context) -> Option<TextureHandle> {
        const KEY: &str = "embedded:qq_feedback";
        if let Some(icon) = self.dynamic_icons.get(KEY) {
            return icon.clone();
        }
        let icon = image::load_from_memory(include_bytes!("../assets/qq_feedback.jpg"))
            .inspect_err(|err| log::error!("{}", lang::trf("ui.assets.decoding_feedback_group_d_code", &[format_args!("{err}")])))
            .ok()
            .map(|card| {
                let qr = card.crop_imm(160, 705, 960, 960).into_rgb8();
                let size = [qr.width() as usize, qr.height() as usize];
                ctx.load_texture(KEY, ColorImage::from_rgb(size, qr.as_raw()), TextureOptions::LINEAR)
            });
        self.dynamic_icons.insert(KEY.to_owned(), icon.clone());
        icon
    }

    //休耕时直接用常驻图，作物图标在窗口首次显示时读取。
    pub fn crop_icon(&mut self, ctx: &Context, assets: &AssetDatabase, crop: Option<CropId>) -> TextureHandle {
        crop.and_then(|id| assets.crops.get(id).icon_path.as_deref())
            .and_then(|path| self.get_or_load_icon(ctx, assets, path))
            .unwrap_or_else(|| self.crop_fallow.clone())
    }

    //只为可见的物品加载贴图，避免启动时解压整个物品目录。
    pub fn resource_icon(&mut self, ctx: &Context, assets: &AssetDatabase, res: ResourceId) -> TextureHandle {
        let def = assets.resources.get(res);
        def.icon_path.as_deref().and_then(|path| self.subject_icon(ctx, assets, path))
            .or_else(|| self.subject_icon(ctx, assets, &def.qb_path))
            .unwrap_or_else(|| self.berry.clone())
    }

    //首次使用时解码并上传图标，切换模组时随界面纹理统一重建。
    pub fn get_or_load_icon(
        &mut self,
        ctx: &Context,
        assets: &AssetDatabase,
        vfs_path: &str,
    ) -> Option<TextureHandle> {
        self.load_icon_variant(ctx, assets, vfs_path, 0)
    }

    //锁定菜单完全去色，未学专长去色四分之三，分别缓存并保留透明通道。
    pub fn load_icon_variant(
        &mut self,
        ctx: &Context,
        assets: &AssetDatabase,
        vfs_path: &str,
        grayscale: u8,
    ) -> Option<TextureHandle> {
        let resolved = kingdom_ui_override(self.active_kingdom, vfs_path);
        let gray_key;
        let key = if grayscale > 0 {
            gray_key = format!("{resolved}#gray{grayscale}");
            &gray_key
        } else {
            resolved
        };
        if let Some(entry) = self.dynamic_icons.get(key) {
            return entry.clone();
        }
        let _timing = sh_assets::profile::subsystem("ui.assets.interface_icon_first_loaded", concat!(module_path!(), "::load_icon_variant"));
        let loaded = assets.read_media(resolved)
            .or_else(|_| if resolved != vfs_path { assets.read_media(vfs_path) } else { Err(sh_assets::error::AssetError::NotFound(resolved.to_owned())) })
            .inspect_err(|e| log::warn!("{}", lang::trf("ui.assets.read_icon_failed", &[format_args!("{resolved}"), format_args!("{e}")]))).ok()
            .and_then(|bytes| {
                //对话前景也使用没有魔数的 TGA 图标。
                if resolved.ends_with(".tga") {
                    image::load_from_memory_with_format(&bytes, image::ImageFormat::Tga)
                } else {
                    image::load_from_memory(&bytes)
                }.inspect_err(|e| log::warn!("{}", lang::trf("ui.assets.decoding_icon_failed", &[format_args!("{vfs_path}"), format_args!("{e}")]))).ok()
            })
            .map(|image| {
                let mut img = image.into_rgba8();
                if grayscale > 0 {
                    let gray = grayscale as f32 / 100.0;
                    for pixel in img.pixels_mut() {
                        let [r, g, b, a] = pixel.0;
                        let luminance = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
                        let channel = |v: u8| (v as f32 * (1.0 - gray) + luminance * gray).round() as u8;
                        pixel.0 = [channel(r), channel(g), channel(b), a];
                    }
                }
                let size = [img.width() as usize, img.height() as usize];
                let color_image = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                ctx.load_texture(format!("dyn_{key}"), color_image, TextureOptions::LINEAR)
            });
        self.dynamic_icons.insert(key.to_owned(), loaded.clone());
        loaded
    }

    //缓存 CSS 的悬停亮度，保留 PNG 的透明度和原色层次。
    pub fn bright_icon(&mut self, ctx: &Context, assets: &AssetDatabase, path: &str) -> Option<TextureHandle> {
        let resolved = kingdom_ui_override(self.active_kingdom, path);
        let key = format!("brightness(1.4):{resolved}");
        if let Some(icon) = self.dynamic_icons.get(&key) { return icon.clone(); }
        let loaded = assets.read_media(resolved).or_else(|_| assets.read_media(path)).ok().and_then(|data| {
            let mut img = image::load_from_memory(&data).ok()?.to_rgba8();
            for pixel in img.pixels_mut() {
                for c in &mut pixel.0[..3] {
                    *c = (f32::from(*c) * 1.4).round().min(255.0) as u8;
                }
            }
            let size = [img.width() as usize,img.height() as usize];
            Some(ctx.load_texture(&key,ColorImage::from_rgba_unmultiplied(size,img.as_raw()),TextureOptions::LINEAR))
        });
        self.dynamic_icons.insert(key, loaded.clone());
        loaded
    }

    //加载按原图尺寸平铺的背景纹理。
    pub fn get_or_load_repeat_icon(
        &mut self,
        ctx: &Context,
        assets: &AssetDatabase,
        vfs_path: &str,
    ) -> Option<TextureHandle> {
        let key = format!("repeat/{vfs_path}");
        if let Some(entry) = self.dynamic_icons.get(&key) {
            return entry.clone();
        }
        let opts = TextureOptions {
            wrap_mode: TextureWrapMode::Repeat,
            ..TextureOptions::LINEAR
        };
        let loaded = assets.read_media(vfs_path).ok().and_then(|bytes| {
            let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            let color_image = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
            Some(ctx.load_texture(format!("rep_{vfs_path}"), color_image, opts))
        });
        self.dynamic_icons.insert(key, loaded.clone());
        loaded
    }

    //预设使用原图，自定义建筑首次滚动到可见区时才渲染。
    pub fn template_icon(&mut self, ctx: &Context, assets: &AssetDatabase,
                         bp: &sh_assets::building_template::CompiledBlueprint) -> Option<TextureHandle> {
        if let Some(path) = &bp.preview_png { return self.get_or_load_icon(ctx, assets, path); }
        let key = crate::ui_build_templates::template_key(bp);
        if let Some(icon) = self.dynamic_icons.get(&key) { return icon.clone(); }
        let icon = self.portrait_renderer.render_blueprint(ctx, assets, bp);
        self.dynamic_icons.insert(key, icon.clone());
        icon
    }

    //删除后释放对应的缩略图。
    pub fn forget_template(&mut self, id: &str) {
        self.dynamic_icons.remove(&crate::ui_build_templates::custom_key(id));
    }

    //地标由多块体素组成，按刷子定义缓存缩略图。
    pub fn landmark_icon(&mut self, ctx: &Context, assets: &AssetDatabase, path: &str) -> Option<TextureHandle> {
        let key = format!("landmark/{path}");
        if let Some(cached) = self.dynamic_icons.get(&key) { return cached.clone(); }
        let image = self.portrait_renderer.render_landmark(ctx, assets, path);
        self.dynamic_icons.insert(key, image.clone());
        image
    }

    //话题模型只在首次出现时绘制，天气贴图和物品图标沿用原有缓存。
    pub fn subject_icon(&mut self, ctx: &Context, assets: &AssetDatabase, path: &str) -> Option<TextureHandle> {
        self.unit_icon(ctx, assets, path, None)
    }

    //模型、独立矩阵和装束组合分别缓存，不与图片解码缓存混用。
    pub fn unit_icon(&mut self, ctx: &Context, assets: &AssetDatabase, path: &str, outfit: Option<&str>) -> Option<TextureHandle> {
        let file = path.split_once('#').map_or(path, |(file, _)| file);
        if !file.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("qb")) {
            return self.get_or_load_icon(ctx, assets, path);
        }
        let key = format!("model/{path}/{}", outfit.unwrap_or_default());
        if let Some(cached) = self.dynamic_icons.get(&key) { return cached.clone(); }
        let image = self.portrait_renderer.render_subject(ctx, assets, path, outfit);
        self.dynamic_icons.insert(key, image.clone());
        image
    }

    //旅客和行商用本人脸型、帽饰及随身服装，空衣物列表沿用旅商服。
    pub fn traveler_portrait(&mut self, ctx: &Context, assets: &AssetDatabase, appearance: usize,
        hat: Option<u8>, layers: &[String]) -> Option<TextureHandle> {
        let key = format!("traveler/{appearance}/{hat:?}/{layers:?}");
        if let Some(cached) = self.dynamic_icons.get(&key) { return cached.clone(); }
        let female = sh_sim::HumanAppearanceSpec::decode(appearance).is_female;
        let model = hat.and_then(|id| assets.resources.encounters.traveler_hats.get(usize::from(id)))
            .and_then(|h| h.models.as_ref()).map(|m| m[usize::from(female)].as_str());
        let image = self.portrait_renderer.render(ctx, assets, sh_sim::CitizenRace::Human,
            sh_sim::OutfitStyle::JobDefault, appearance, false, Some(layers), model);
        self.dynamic_icons.insert(key, image.clone());
        image
    }

    //缓存包含种族、派系服饰、具体外观与特质胡须的四分之三正面肖像。
    pub fn get_or_render_member_portrait(
        &mut self,
        ctx: &Context,
        assets: &AssetDatabase,
        race: sh_sim::CitizenRace,
        outfit_style: sh_sim::OutfitStyle,
        appearance_id: usize,
        epic_beard: bool,
    ) -> Option<TextureHandle> {
        let key = (race, outfit_style, appearance_id, epic_beard);
        if let Some(entry) = self.citizen_portraits.get(&key) {
            return entry.clone();
        }
        let rendered = self.portrait_renderer.render(
            ctx,
            assets,
            race,
            outfit_style,
            appearance_id,
            epic_beard,
            None,
            None,
        );
        if self.citizen_portraits.len() >= MAX_PORTRAIT_TEXTURES
            && let Some(evicted) = self.portrait_order.pop_front()
        {
            self.citizen_portraits.remove(&evicted);
        }
        self.portrait_order.push_back(key);
        self.citizen_portraits.insert(key, rendered.clone());
        rendered
    }
}

//按加载顺序读取各包的工坊按钮，职业目录决定哪些职业需要追加到原有底栏。
fn extra_workshops(assets: &AssetDatabase) -> Result<Arc<[(JobId, Option<String>)]>, String> {
    let resources = &assets.resources;
    if !JobId::has_extra_workshops(resources) {
        return Ok(Arc::from([]));
    }
    let mut icons = HashMap::new();
    for package in assets.mod_summaries() {
        let path = format!("{}/data/ui/start_menu.json", package.namespace);
        if !assets.vfs.contains_file(&path) { continue; }
        let menu = assets.registry.load_merged_json(&assets.vfs, &path).map_err(|e| e.to_string())?;
        let Some(items) = menu["crafter_menu"]["items"].as_object() else { continue };
        for item in items.values() {
            let (Some(alias), Some(icon)) = (item["required_job"].as_str(), item["icon"].as_str()) else { continue };
            let Some(job) = JobId::by_alias(resources, alias) else { continue };
            let image = assets.registry.resolve_uri(icon, &path).map_err(|e| e.to_string())?;
            icons.insert(job, image);
        }
    }
    Ok(JobId::crafters(resources).skip(JobId::CRAFTERS.len())
        .map(|job| (job, icons.remove(&job))).collect())
}
