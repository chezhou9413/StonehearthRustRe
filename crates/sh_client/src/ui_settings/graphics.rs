use crate::settings::{FRAME_LIMITS, GameSettings, GraphicsSettings};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{checkbox, skin_button, slider};
use sh_assets::{AssetDatabase, i18n as lang};

//按窗口物理像素预览各档实际尺寸，选项由设置窗口统一应用或取消。
pub(super) fn draw(ui: &mut egui::Ui, tex: &mut UiTextures, assets: &AssetDatabase, settings: &mut GameSettings) {
    #[cfg(windows)]
    ui.horizontal_wrapped(|ui| {
        use crate::settings::GraphicsBackend;
        ui.label(lang::tr("ui.settings.graphics_backend"));
        for (backend, name) in [(GraphicsBackend::Vulkan, "Vulkan"), (GraphicsBackend::Dx12, "DirectX 12")] {
            if skin_button(ui, tex, assets, name, egui::vec2(144.0, 36.0), settings.graphics_backend == backend).clicked() {
                settings.graphics_backend = backend;
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(lang::tr("ui.settings.frame_limit"));
        for fps in FRAME_LIMITS {
            let label = if fps == 0 { lang::tr("ui.settings.uncapped").to_owned() } else { fps.to_string() };
            let width = if fps == 0 { 128.0 } else { 68.0 };
            if skin_button(ui, tex, assets, &label, egui::vec2(width, 36.0), settings.frame_limit == fps).clicked() {
                settings.frame_limit = fps;
            }
        }
    });
    ui.small(lang::tr("ui.settings.vsync_hint"));
    let draft = &mut settings.graphics;
    let size = ui.ctx().screen_rect().size() * ui.ctx().pixels_per_point();
    let (w, h) = (size.x.round().max(1.0) as u32, size.y.round().max(1.0) as u32);
    let [width, height] = draft.scene_size(w, h);
    ui.label(lang::trf("ui.settings.scene_resolution", &[format_args!("{width}"), format_args!("{height}")]));
    ui.horizontal_wrapped(|ui| {
        for render_height in [0, 720, 900, 1080, 1440, 2160] {
            let label = if render_height == 0 {
                lang::tr("ui.settings.native_resolution").to_owned()
            } else {
                let [x, y] = GraphicsSettings { render_height, ..*draft }.scene_size(w, h);
                format!("{x}×{y}")
            };
            if skin_button(ui, tex, assets, &label, egui::vec2(146.0, 36.0), draft.render_height == render_height).clicked() {
                draft.render_height = render_height;
            }
        }
    });
    ui.small(lang::tr("ui.settings.resolution_hint"));
    slider(ui, lang::tr("ui.settings.sharpness"), &mut draft.sharpness, 0.0..=1.0, 0.05, |v| format!("{:.0}%", v * 100.0));
    ui.columns(2, |cols| {
        for (column, key, enabled) in [
            (0, "ui.settings.real_time_shadows", &mut draft.shadows_enabled),
            (0, "ui.settings.ambient_occlusion", &mut draft.ssao),
            (0, "ui.settings.bloom", &mut draft.bloom),
            (0, "ui.settings.anti_aliasing", &mut draft.smaa),
            (0, "ui.settings.enhanced_lighting", &mut draft.enhanced_lighting),
            (1, "ui.settings.high_res_shadows", &mut draft.high_res_shadows),
            (1, "ui.settings.volumetric_fog", &mut draft.volumetric_fog),
            (1, "ui.settings.light_shafts", &mut draft.light_shafts),
            (1, "ui.settings.water_reflections", &mut draft.water_reflections),
        ] {
            checkbox(&mut cols[column], tex, assets, lang::tr(key), enabled);
        }
        if draft.water_reflections {
            checkbox(&mut cols[1], tex, assets, lang::tr("ui.settings.planar_reflections"), &mut draft.planar_reflections);
        }
    });
    ui.small(lang::tr("ui.settings.effects_hint"));
}
