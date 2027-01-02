use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
pub(crate) mod hotkeys;

//零值只取消应用层限帧，交换链仍使用垂直同步。
pub const FRAME_LIMITS: [u16; 8] = [30, 60, 90, 120, 144, 165, 240, 0];
pub(crate) const UI_SCALE: std::ops::RangeInclusive<u16> = 60..=200;
pub(crate) const TOWN_POPULATION: std::ops::RangeInclusive<usize> = 5..=1000;
const DEFAULT_FRAME_LIMIT: u16 = 120;

//Windows 支持在下次启动时选择图形接口。
#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GraphicsBackend { Vulkan, Dx12 }

//分别保存各类区域在普通视图中的常显偏好。
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ZoneVisibility {
    pub mining: bool,
    pub farms: bool,
    pub stockpiles: bool,
    pub pastures: bool,
    pub trapping: bool,
}

//仅覆盖王国的日夜曲目，战斗、庆典和剧情有自己的选曲规则。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Soundtrack {
    #[default]
    Kingdom,
    Candledark,
    Frostfeast,
}

//三维场景独立选择像素数，界面和拾取始终使用窗口的物理尺寸。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphicsSettings {
    pub render_height: u32,
    pub sharpness: f32,
    pub shadows_enabled: bool,
    pub high_res_shadows: bool,
    pub ssao: bool,
    pub bloom: bool,
    pub smaa: bool,
    pub enhanced_lighting: bool,
    pub volumetric_fog: bool,
    pub light_shafts: bool,
    pub water_reflections: bool,
    pub planar_reflections: bool,
    pub disable_weather_effect_rendering: bool,
    pub enable_building_filter: bool,
    pub terrain_slice_buildings: bool,
    pub highlight_entire_vine_on_select: bool,
}

impl Default for GraphicsSettings {
    //沿用原生分辨率，额外占用阴影贴图和离屏通道的效果由玩家启用。
    fn default() -> Self {
        Self {
            render_height: 0, sharpness: 0.3,
            shadows_enabled: true, high_res_shadows: false,
            ssao: true, bloom: true, smaa: true,
            enhanced_lighting: true, volumetric_fog: false, light_shafts: false,
            water_reflections: false, planar_reflections: true, disable_weather_effect_rendering: false,
            enable_building_filter: true,
            terrain_slice_buildings: false, highlight_entire_vine_on_select: false,
        }
    }
}

impl From<GraphicsSettings> for ironvoxel_render::Effects {
    //将游戏选项转换成场景实际需要的渲染通道。
    fn from(g: GraphicsSettings) -> Self {
        Self {
            ssao: g.ssao, bloom: g.bloom, smaa: g.smaa, sharpness: g.sharpness,
            volume: g.volumetric_fog || g.light_shafts,
            reflections: g.water_reflections, mirror: g.mirror_enabled(),
        }
    }
}

impl GraphicsSettings {
    //水反总开关关闭后不再分配镜像缓冲。
    pub fn mirror_enabled(&self) -> bool {
        self.water_reflections && self.planar_reflections
    }

    //档位按高度保存，拖动窗口或换到超宽屏时保持相机宽高比。
    pub fn scene_size(&self, width: u32, height: u32) -> [u32; 2] {
        if self.render_height == 0 { return [width, height]; }
        let limit = wgpu::Limits::default().max_texture_dimension_2d;
        let scale = (self.render_height.min(2160) as f32 / height as f32).min(limit as f32 / width as f32);
        [width, height].map(|v| (v as f32 * scale).round().max(1.0) as u32)
    }

    //投影对齐和阴影贴图使用相同的纹素大小。
    pub fn shadow_size(&self) -> u32 {
        if self.high_res_shadows { 4096 } else { 2048 }
    }
}

//属性方案沿用原来的数组格式，完整方案还记录特性的稳定标识。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RosterPresetMember {
    Stats([u8; 3]),
    Full { stats: [u8; 3], traits: Vec<String> },
}

//保存在项目根目录 settings.json 中的游戏设置。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GameSettings {
    //界面与地图音量都受音效总控约束。
    pub master_volume: f32,
    pub music_volume: f32,
    pub sfx_volume: f32,
    pub ui_volume: f32,
    pub world_volume: f32,
    pub muted: bool,
    //沿用原有的顶层画面选项名称。
    #[serde(flatten)]
    pub graphics: GraphicsSettings,
    pub frame_limit: u16,
    #[cfg(windows)]
    pub graphics_backend: GraphicsBackend,
    #[cfg(windows)]
    #[serde(skip)]
    pub launch_backend: Option<GraphicsBackend>,
    pub fullscreen: bool,
    pub show_perf_hud: bool,
    pub show_citizen_paths: bool,
    pub fence_presets: Vec<Vec<String>>,
    pub placement_favorites: std::collections::BTreeSet<String>,
    pub inventory_favorites: std::collections::BTreeSet<String>,
    pub classic_farm: bool,
    pub classic_planter: bool,
    pub zone_visibility: ZoneVisibility,
    pub hud_scale_percent: u16,
    // 游戏与镜头控制设置
    pub camera_pan_speed: f32,
    pub camera_rot_speed: f32,
    pub camera_zoom_speed: f32,
    pub default_colony_scale: usize,
    pub autosave_enabled: bool,
    pub auto_rescue: bool,
    pub roster_presets: [Vec<RosterPresetMember>; 4],
    pub population_limit: Option<usize>,
    pub ace: sh_sim::quests::TownPreferences,
    pub load_paused: bool,
    pub show_farm_water_regions: bool,
    pub show_connector_regions: bool,
    pub show_job_toggle_button: bool,
    pub show_component_info: bool,
    pub show_selected_workshop_crafting: bool,
    pub show_processing_meter: bool,
    pub show_debugtools_on_load: bool,
    pub ignore_building_template_fixture_quality: bool,
    pub recipe_search: [bool; 3],
    pub soundtrack_override: Soundtrack,
    pub english_backup: bool,
    pub building_grid_size: u8,
    pub auto_save_unique_files: bool,
    pub auto_save_max_files: u8,
    pub auto_save_interval: u8,
    pub reduced_notifications: bool,
    pub notification_categories: [bool; 5],
    //仅对之后确认开工的蓝图生效。
    pub building_auto_queue_crafters: bool,
    pub building_grid: bool,
    //开房和加入时分别记住上次填写的名称。
    pub mp_player_name: String,
    pub mp_town_name: String,
    pub mp_host_name: String,
    pub mp_host_room_name: String,
    // 当前界面语言代码（对应 locales/<code >.json，支持热切换与自定义语言包）
    pub language: String,
    //首次启动收起开发工具栏，快捷键或系统设置可以随时切换。
    pub dev_mode: bool,
    //主键和备用键分别保存，未指定的动作沿用默认值。
    pub hotkeys: HashMap<String, String>,
    pub secondary_hotkeys: HashMap<String, String>,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            master_volume: 0.85,
            music_volume: 0.72,
            sfx_volume: 0.85,
            ui_volume: 1.0,
            world_volume: 0.55,
            muted: false,
            graphics: GraphicsSettings::default(),
            frame_limit: DEFAULT_FRAME_LIMIT,
            #[cfg(windows)]
            graphics_backend: GraphicsBackend::Vulkan,
            #[cfg(windows)]
            launch_backend: None,
            fullscreen: false,
            show_perf_hud: false,
            show_citizen_paths: false,
            fence_presets: Vec::new(),
            placement_favorites: Default::default(),
            inventory_favorites: Default::default(),
            classic_farm: false,
            classic_planter: false,
            zone_visibility: ZoneVisibility::default(),
            hud_scale_percent: 100,
            camera_pan_speed: 1.0,
            camera_rot_speed: 1.0,
            camera_zoom_speed: 1.0,
            default_colony_scale: 5,
            autosave_enabled: true,
            auto_rescue: true,
            roster_presets: Default::default(),
            population_limit: None,
            ace: Default::default(),
            show_farm_water_regions: true, show_connector_regions: true,
            show_job_toggle_button: true, building_grid_size: 16,
            show_component_info: true, show_selected_workshop_crafting: false,
            show_processing_meter: true, show_debugtools_on_load: true,
            ignore_building_template_fixture_quality: true, recipe_search: [true, false, false],
            soundtrack_override: Soundtrack::Kingdom, english_backup: true,
            load_paused: true, auto_save_unique_files: false, auto_save_max_files: 3, auto_save_interval: 5,
            reduced_notifications: false,
            notification_categories: [true; 5],
            building_auto_queue_crafters: true,
            building_grid: true,
            mp_player_name: String::new(),
            mp_town_name: String::new(),
            mp_host_name: String::new(),
            mp_host_room_name: String::new(),
            language: "zh-CN".to_string(),
            dev_mode: false,
            hotkeys: Self::default_hotkeys(),
            secondary_hotkeys: Self::default_secondary_hotkeys(),
        }
    }
}

impl GameSettings {
    //命令行只在本次启动生效，保存其他设置时保留玩家选定的后端。
    pub fn backend(&self) -> wgpu::Backend {
        #[cfg(windows)]
        match self.launch_backend.unwrap_or(self.graphics_backend) {
            GraphicsBackend::Vulkan => wgpu::Backend::Vulkan,
            GraphicsBackend::Dx12 => wgpu::Backend::Dx12,
        }
        #[cfg(not(windows))]
        ironvoxel_render::display::Display::DEFAULT_BACKEND
    }

    //语言资源就绪后只填写还没有保存过的名称。
    pub fn init_multiplayer_names(&mut self) {
        for (name, key) in [
            (&mut self.mp_player_name, "client.ui.settler"),
            (&mut self.mp_town_name, "client.ui.dawn_fireplace"),
            (&mut self.mp_host_name, "client.ui.host"),
            (&mut self.mp_host_room_name, "client.ui.stonehearth_opens_room"),
        ] {
            if name.trim().is_empty() { *name = sh_assets::i18n::tr(key).to_owned(); }
        }
    }

    //全局默认键和按键设置页共用一组指令。
    pub fn default_hotkeys() -> HashMap<String, String> {
        hotkeys::bindings().map(|(id, _, key, _)| (id.to_owned(), key.to_owned())).collect()
    }

    //备用键单独保存，允许玩家清空原有的小键盘和方向键。
    pub fn default_secondary_hotkeys() -> HashMap<String, String> {
        hotkeys::bindings().map(|(id, ..)| (id.to_owned(), hotkeys::default_secondary(id).to_owned())).collect()
    }
    //缩放为 100% 时使用逻辑像素，窗口后端统一处理系统 DPI。
    pub fn hud_zoom(&self) -> f32 {
        f32::from(self.hud_scale_percent) / 100.0
    }

    pub fn settings_path(project_root: &Path) -> PathBuf {
        project_root.join("settings.json")
    }

    //只补齐未配置的动作，已经明确清空的键位保留空值。
    pub fn load(project_root: &Path) -> Self {
        let path = Self::settings_path(project_root);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) => {
                if err.kind() != std::io::ErrorKind::NotFound { log::error!("读取设置失败 {} · {err}", path.display()); }
                return Self::default();
            }
        };
        let mut settings = match serde_json::from_str::<Self>(&text) {
            Ok(settings) => settings,
            Err(err) => {
                log::error!("解析设置失败 {} · {err}", path.display());
                return Self::default();
            }
        };
        settings.hud_scale_percent = settings.hud_scale_percent.clamp(*UI_SCALE.start(), *UI_SCALE.end());
        if !FRAME_LIMITS.contains(&settings.frame_limit) {
            log::warn!("不支持的帧率上限 {}，使用 {DEFAULT_FRAME_LIMIT} FPS", settings.frame_limit);
            settings.frame_limit = DEFAULT_FRAME_LIMIT;
        }
        for (id, _, key, _) in hotkeys::bindings() {
            settings.hotkeys.entry(id.to_owned()).or_insert_with(|| key.to_owned());
            settings.secondary_hotkeys.entry(id.to_owned()).or_insert_with(|| hotkeys::default_secondary(id).to_owned());
        }
        settings
    }

    //确认设置时将两组键位一并写入游戏目录。
    pub fn save(&self, project_root: &Path) {
        let path = Self::settings_path(project_root);
        match serde_json::to_string_pretty(self) {
            Ok(json) => if let Err(err) = std::fs::write(&path, json) {
                log::error!("写入设置失败 {} · {err}", path.display());
            },
            Err(err) => log::error!("序列化设置失败 · {err}"),
        }
    }
}
