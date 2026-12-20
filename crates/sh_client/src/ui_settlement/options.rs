use egui::{Color32, Context, RichText, ScrollArea, Ui, vec2};
use sh_assets::{AssetDatabase, i18n::{resolve_text, t}, map_options::{MapOption, MapSettings}};
use sh_sim::EmbarkConfig;
use crate::{ui_assets::UiTextures, ui_game_skin::{WindowPosition, checkbox, game_modal, skin_button, slider}};

//选项名称和分组由模组词典提供，切换语言无需重新加载生成规则。
fn control(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, def: &MapOption, value: &mut u16) {
    let label = resolve_text(&def.label);
    if !def.choices.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(label).color(Color32::WHITE));
            for (i, choice) in def.choices.iter().enumerate() {
                let text = resolve_text(choice);
                let width = (text.chars().count() as f32 * 9.0 + 27.0).max(84.0);
                if skin_button(ui, tex, assets, &text, vec2(width, 36.0), *value == i as u16).clicked() {
                    *value = i as u16;
                }
            }
        });
    } else if def.max == 1 {
        let mut on = *value != 0;
        checkbox(ui, tex, assets, &label, &mut on);
        *value = u16::from(on);
    } else {
        let mut n = f32::from(*value);
        slider(ui, &label, &mut n, 0.0..=f32::from(def.max), 1.0, |v| format!("{v:.0}"));
        *value = n as u16;
    }
}

//弹窗关闭或取消时丢弃草稿，应用后由选址页统一更新预览。
pub(super) fn show(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, cfg: &mut EmbarkConfig,
    draft: &mut Option<MapSettings>) {
    let Some(values) = draft.as_mut() else { return };
    let biome = &assets.resources.biomes[usize::from(cfg.biome.slot)];
    let title = format!("{} · {}", t("ui.map_options.title"), assets.resources.biome_label(cfg.biome));
    let mut open = true;
    let (mut apply, mut cancel) = (false, false);
    game_modal(ctx, tex, assets, "map_options", title, vec2(615.0, 650.0), WindowPosition::CenteredDrag,
        &mut open, |ui, tex| {
            let height = (ui.available_height() - 56.0).max(1.0);
            ScrollArea::vertical().max_height(height).auto_shrink([false, false]).show(ui, |ui| {
                let mut group = "";
                for def in &assets.resources.map_options {
                    if group != def.group {
                        group = &def.group;
                        ui.add_space(6.0);
                        ui.label(RichText::new(resolve_text(group)).size(18.0).color(Color32::from_rgb(255, 202, 91)));
                        ui.separator();
                    }
                    let initial = def.initial(&biome.id);
                    let mut value = values.get(&def.id).copied().unwrap_or(initial);
                    ui.push_id(&def.id, |ui| control(ui, tex, assets, def, &mut value));
                    if value == initial { values.remove(&def.id); } else { values.insert(def.id.clone(), value); }
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if skin_button(ui, tex, assets, &t("ui.map_options.defaults"), vec2(170.0, 40.0), false).clicked() {
                    values.clear();
                }
                ui.add_space((ui.available_width() - 253.0).max(0.0));
                cancel = skin_button(ui, tex, assets, &t("ui.settings.cancel"), vec2(112.0, 40.0), false).clicked();
                apply = skin_button(ui, tex, assets, &t("ui.settings.apply"), vec2(112.0, 40.0), true).clicked();
            });
        });
    if apply { cfg.map_options = std::mem::take(values); }
    if apply || cancel || !open { *draft = None; }
}
