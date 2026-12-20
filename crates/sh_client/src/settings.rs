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

//保存在项目根目录 settings.json 中的游戏设置。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GameSettings {
    // 音频设置
    pub master_volume: f32,
    pub music_volume: f32,
    pub sfx_volume: f32,
    pub muted: bool,
    // 画面设置
    pub shadows_enabled: bool,
    pub ssao: bool,
    pub bloom: bool,
    pub smaa: bool,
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
            shadows_enabled: true,
            ssao: true,
            bloom: true,
            smaa: true,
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
            language: "zh-CN".to_string(),
            dev_mode: false,
            hotkeys: Self::default_hotkeys(),
            secondary_hotkeys: HashMap::new(),
        }
    }
}

impl GameSettings {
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
