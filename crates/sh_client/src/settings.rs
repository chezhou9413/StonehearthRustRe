use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use winit::keyboard::KeyCode;
pub(crate) mod hotkeys;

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
}

impl Default for GraphicsSettings {
    //沿用原生分辨率，额外占用阴影贴图和离屏通道的效果由玩家启用。
    fn default() -> Self {
        Self {
            render_height: 0, sharpness: 0.3,
            shadows_enabled: true, high_res_shadows: false,
            ssao: true, bloom: true, smaa: true,
            enhanced_lighting: true, volumetric_fog: false, light_shafts: false,
            water_reflections: false, planar_reflections: true,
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

//保存在项目根目录 settings.json 中的游戏设置。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GameSettings {
    // 音频设置
    pub master_volume: f32,
    pub music_volume: f32,
    pub sfx_volume: f32,
    pub muted: bool,
    //沿用原有的顶层画面选项名称。
    #[serde(flatten)]
    pub graphics: GraphicsSettings,
    pub fullscreen: bool,
    pub show_perf_hud: bool,
    pub zone_visibility: ZoneVisibility,
    pub hud_scale_percent: u16,
    // 游戏与镜头控制设置
    pub camera_pan_speed: f32,
    pub camera_rot_speed: f32,
    pub camera_zoom_speed: f32,
    pub default_colony_scale: usize,
    pub autosave_enabled: bool,
    pub auto_rescue: bool,
    pub reduced_notifications: bool,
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
    //首次启动收起开发工具栏，F12 或系统设置可以随时切换。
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
            muted: false,
            graphics: GraphicsSettings::default(),
            fullscreen: false,
            show_perf_hud: false,
            zone_visibility: ZoneVisibility::default(),
            hud_scale_percent: 100,
            camera_pan_speed: 1.0,
            camera_rot_speed: 1.0,
            camera_zoom_speed: 1.0,
            default_colony_scale: 5,
            autosave_enabled: true,
            auto_rescue: false,
            reduced_notifications: false,
            building_auto_queue_crafters: true,
            building_grid: false,
            mp_player_name: String::new(),
            mp_town_name: String::new(),
            mp_host_name: String::new(),
            mp_host_room_name: String::new(),
            language: "zh-CN".to_string(),
            dev_mode: false,
            hotkeys: Self::default_hotkeys(),
            secondary_hotkeys: HashMap::new(),
        }
    }
}

impl GameSettings {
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
        hotkeys::GLOBAL.iter().map(|&(id, _, key, _)| (id.to_owned(), key.to_owned())).collect()
    }
    //缩放为 100% 时使用逻辑像素，窗口后端统一处理系统 DPI。
    pub fn hud_zoom(&self) -> f32 {
        f32::from(self.hud_scale_percent.clamp(75, 150)) / 100.0
    }

    pub fn settings_path(project_root: &Path) -> PathBuf {
        project_root.join("settings.json")
    }

    pub fn load(project_root: &Path) -> Self {
        let path = Self::settings_path(project_root);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str::<Self>(&text).unwrap_or_default()
    }

    pub fn save(&self, project_root: &Path) {
        let path = Self::settings_path(project_root);
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}

// 统一将常用游戏按键转为简短键名以便持久化于 settings.json 并在快捷键栏显示
pub fn key_name_from_code(code: KeyCode) -> Option<&'static str> {
    use KeyCode::*;
    Some(match code {
        KeyA => "A", KeyB => "B", KeyC => "C", KeyD => "D", KeyE => "E",
        KeyF => "F", KeyG => "G", KeyH => "H", KeyI => "I", KeyJ => "J",
        KeyK => "K", KeyL => "L", KeyM => "M", KeyN => "N", KeyO => "O",
        KeyP => "P", KeyQ => "Q", KeyR => "R", KeyS => "S", KeyT => "T",
        KeyU => "U", KeyV => "V", KeyW => "W", KeyX => "X", KeyY => "Y",
        KeyZ => "Z",
        _ => return None,
    })
}
