use egui::{Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{Citizen, GameWorld, JobId};

use crate::ui_assets::UiTextures;
use crate::ui_hud::skin;

const TILE_WIDTH: f32 = 62.0;
const TILE_HEIGHT: f32 = 78.0;
const ICON_SIZE: f32 = 56.0;

//曾经获得的等级在转职后仍显示，未从事过的职业按零级预览。
fn level(c: &Citizen, job: JobId) -> u8 {
    if c.job == job { c.job_level } else { c.job_levels_history[job.index()] }
}

//绘制单个专长图标与等级标签，图标缺失或长中文名时自动缩字防截断。
fn draw_perk_tile(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    perk: &sh_assets::vanilla::jobs::JobPerkDef,
    earned: u8,
    abbreviation: &str,
) {
    let unlocked = perk.level <= earned;
    let title = if perk.name.is_empty() { &perk.id } else { &perk.name };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(TILE_WIDTH, TILE_HEIGHT), Sense::hover());
    let icon = Rect::from_min_size(
        pos2(rect.center().x - ICON_SIZE * 0.5, rect.top()),
        Vec2::splat(ICON_SIZE),
    );
    let color = if unlocked { Color32::from_rgb(255, 192, 0) } else { Color32::from_rgb(202, 186, 138) };
    if let Some(image) = perk.icon_path.as_ref().and_then(|p| {
        tex.load_icon_variant(ui.ctx(), assets, p, if unlocked { 0 } else { 75 })
    }) {
        skin::icon(ui, &image, icon, Color32::WHITE);
    } else {
        ui.painter().rect_filled(icon, 3.0, Color32::from_rgba_unmultiplied(36, 31, 24, 210));
        ui.painter().rect_stroke(icon, 3.0, Stroke::new(1.0_f32, Color32::from_rgb(108, 92, 66)), StrokeKind::Inside);
        skin::fitted_caption(ui, icon.shrink(3.0), Align2::CENTER_CENTER, title, 12.5, 10.0, color);
    }
    let badge = Rect::from_min_size(
        pos2(rect.left(), icon.bottom() + 2.0),
        vec2(rect.width(), (rect.bottom() - icon.bottom() - 2.0).max(16.0)),
    );
    let lvl_text = format!("{abbreviation} {}", perk.level);
    skin::fitted_caption(ui, badge, Align2::CENTER_CENTER, &lvl_text, 14.5, 10.5, color);
    response.on_hover_ui(|ui| {
        ui.set_max_width(300.0);
        ui.strong(title);
        if unlocked {
            ui.colored_label(Color32::LIGHT_GREEN, "已学会");
        } else {
            ui.colored_label(Color32::from_rgb(228, 206, 152), format!("等级 {} 解锁", perk.level));
        }
        if !perk.description.is_empty() {
            ui.label(&perk.description);
        }
    });
}

//个人能力页使用自动换行排布专长图标。
pub(crate) fn ability_icons(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    c: &Citizen, job: JobId,
) {
    let earned = level(c, job);
    let Some(def) = world.job_definition(c.owner, job) else { return };
    let abbreviation = sh_assets::i18n::t("stonehearth.ui.game.citizen_character_sheet.level_abbreviation");
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for perk in &def.perks {
            draw_perk_tile(ui, tex, assets, perk, earned, &abbreviation);
        }
    });
}

//转职树详情栏使用单行横向排布，配合横向滚动条避免换行后被裁切。
pub(crate) fn ability_icons_row(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    c: &Citizen, job: JobId,
) {
    let earned = level(c, job);
    let Some(def) = world.job_definition(c.owner, job) else { return };
    if def.perks.is_empty() {
        ui.weak("该职业暂无额外专长");
        return;
    }
    let abbreviation = sh_assets::i18n::t("stonehearth.ui.game.citizen_character_sheet.level_abbreviation");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for perk in &def.perks {
            draw_perk_tile(ui, tex, assets, perk, earned, &abbreviation);
        }
    });
}
