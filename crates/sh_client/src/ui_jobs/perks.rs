use sh_assets::i18n as lang;
use egui::{Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_assets::i18n::t;
use sh_sim::{Citizen, GameWorld, JobId};

use crate::ui_assets::UiTextures;
use crate::ui_hud::skin;

const TILE_WIDTH: f32 = 62.0;
const TILE_HEIGHT: f32 = 78.0;
const ICON_SIZE: f32 = 56.0;

//绘制单个专长图标与等级标签，图标缺失或长中文名时自动缩字防截断。
fn draw_perk_tile(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    perk: &sh_assets::vanilla::jobs::JobPerkDef,
    earned: Option<u8>,
    retired: bool,
    abbreviation: &str,
) {
    let unlocked = earned.is_some_and(|level| perk.level <= level);
    let title = if perk.name.is_empty() { &perk.id } else { &perk.name };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(TILE_WIDTH, TILE_HEIGHT), Sense::hover());
    let icon = Rect::from_min_size(
        pos2(rect.center().x - ICON_SIZE * 0.5, rect.top()),
        Vec2::splat(ICON_SIZE),
    );
    let color = if retired { Color32::from_gray(if unlocked { 196 } else { 144 }) }
        else if unlocked { Color32::from_rgb(255, 192, 0) } else { Color32::from_rgb(202, 186, 138) };
    if let Some(image) = perk.icon_path.as_ref().and_then(|p| {
        tex.load_icon_variant(ui.ctx(), assets, p, if unlocked && !retired { 0 } else { 75 })
    }) {
        skin::icon(ui, &image, icon, if retired && !unlocked { Color32::from_white_alpha(145) } else { Color32::WHITE });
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
            ui.colored_label(Color32::LIGHT_GREEN, lang::tr("ui.jobs.learned"));
        } else {
            ui.colored_label(Color32::from_rgb(228, 206, 152), lang::trf("ui.jobs.level_unlock", &[format_args!("{}", perk.level)]));
        }
        if !perk.description.is_empty() {
            ui.label(&perk.description);
        }
    });
}

//先展示现职，再列出曾任职业的等级和保留经验。工人没有职业专长。
pub(crate) fn abilities(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    c: &Citizen,
) {
    let abbreviation = t("stonehearth.ui.game.citizen_character_sheet.level_abbreviation");
    let history = JobId::all(&world.resources).filter(|&job| job != c.job && c.highest_level_for(job) > 0);
    let mut shown = false;
    for job in std::iter::once(c.job).chain(history) {
        if job == JobId::Worker { continue; }
        let Some(def) = world.job_definition(c.owner, job) else { continue };
        let retired = job != c.job;
        let level = c.highest_level_for(job);
        let mut title = def.display_name.clone();
        if !def.no_levels {
            let rank = match level {
                0..=2 => t("stonehearth.ui.game.citizen_character_sheet.apprentice"),
                3..=4 => t("stonehearth.ui.game.citizen_character_sheet.journeyman"),
                _ => t("stonehearth.ui.game.citizen_character_sheet.master"),
            };
            let prefix = if retired {
                format!("{} ", t("stonehearth.ui.game.citizen_character_sheet.retired"))
            } else { String::new() };
            title.push_str(&format!("  ({prefix}{level}, {rank})"));
            if retired && let Some(xp) = c.job_xp_history.get(&job.index()) {
                title.push_str("  ");
                title.push_str(&lang::trf("ui.jobs.saved_xp", &[format_args!("{xp:.1}")]));
            }
        }
        if shown { ui.separator(); }
        shown = true;
        let (size, color) = if retired { (16.0, Color32::from_gray(172)) }
            else { (22.0, Color32::from_rgb(255, 232, 80)) };
        ui.label(egui::RichText::new(title).strong().size(size).color(color));
        if !def.perks.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for perk in &def.perks {
                    draw_perk_tile(ui, tex, assets, perk, Some(level), retired, &abbreviation);
                }
            });
        }
    }
    if !shown { ui.weak(lang::tr("ui.jobs.professional_expertise_yet_acquired")); }
}

//转职树详情栏使用单行横向排布，配合横向滚动条避免换行后被裁切。
pub(crate) fn ability_icons_row(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    c: &Citizen, job: JobId,
) {
    let level = c.highest_level_for(job);
    let earned = (job == c.job || level > 0).then_some(level);
    let Some(def) = world.job_definition(c.owner, job) else { return };
    if def.perks.is_empty() {
        ui.weak(lang::tr("ui.jobs.additional_expertise_profession"));
        return;
    }
    let abbreviation = t("stonehearth.ui.game.citizen_character_sheet.level_abbreviation");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for perk in &def.perks {
            draw_perk_tile(ui, tex, assets, perk, earned, false, &abbreviation);
        }
    });
}
