use sh_assets::i18n as lang;
use egui::{Align2, Color32, Context, FontId, Pos2, Rect, Ui, Vec2, vec2};
use sh_assets::AssetDatabase;
use sh_assets::i18n::{resolve_text, t};
use sh_assets::vanilla::proclamation::Achievement;
use sh_sim::{BulletinKind, GameWorld, PlayerCommand};

use crate::audio::SfxKind;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_bulletins::pulse;
use crate::ui_game_skin::{WindowPosition, control_font, fitted_area, script_font, skin_button};
use crate::ui_hud::skin;
use crate::ui_shell_kit::{paint_gui_title, paint_gui_window, paint_outlined_text, sh_clipped_child, sh_close_button};

const INK: Color32 = Color32::from_rgb(52, 47, 39);
const GOLD: Color32 = Color32::from_rgb(255, 192, 0);
const PAPER: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/city_tier_success_dialog/images/town_upgrade_parchment.png";

//城镇名称和诏书正文必须留在羊皮纸内，较长的译文按实际换行高度缩小。
fn paragraph(ui: &Ui, text: String, area: Rect, mut font: FontId, centered: bool) {
    let mut layout = ui.painter().layout(text.clone(), font.clone(), INK, area.width());
    while layout.size().y > area.height() && font.size > 12.0 {
        font.size -= 1.0;
        layout = ui.painter().layout(text.clone(), font.clone(), INK, area.width());
    }
    let left = if centered { area.center().x - layout.size().x * 0.5 } else { area.left() };
    let pos = egui::pos2(left, area.center().y - layout.size().y * 0.5);
    ui.painter().with_clip_rect(area).galley(pos, layout, INK);
}

//每枚勋带使用原包里的图标和名称，名称按同一列的宽度居中换行。
fn achievement(ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, award: &Achievement, pos: Pos2, w: f32, age: f32) {
    let zoom = pulse(age);
    let icon = Rect::from_center_size(pos, Vec2::splat(80.0 * zoom));
    skin::picture(ui, tex, assets, award.icon.trim_start_matches('/'), icon);
    let name = resolve_text(&award.name);
    let mut size = 16.0;
    let mut layout = ui.painter().layout(name.clone(), control_font(size), GOLD, w - 6.0);
    while layout.size().y > 64.0 && size > 11.0 {
        size -= 1.0;
        layout = ui.painter().layout(name.clone(), control_font(size), GOLD, w - 6.0);
    }
    for row in &layout.rows {
        let text = row.glyphs.iter().map(|glyph| glyph.chr).collect::<String>();
        paint_outlined_text(ui.painter(), pos + vec2(0.0, 43.0 * zoom + row.rect.min.y), Align2::CENTER_TOP,
            &text, control_font(size), GOLD, 1.0);
    }
}

//提前确认和计时到达共用结尾音，后续勋带仍按各自的时间揭晓。
fn jingle(state: &mut UiState, actions: &mut UiActions) {
    if !state.tier_jingle_played {
        state.tier_jingle_played = true;
        actions.sfx.push(SfxKind::CityTierSuccess);
    }
}

//晋升诏书可暂时收起，只有确认后才撤下公告并切换常规背景音乐。
pub(super) fn draw(
    ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    state: &mut UiState, owner: u8, tier: u8, actions: &mut UiActions,
) {
    let Some(notice) = world.bulletins.iter().find(|b| {
        b.kind == (BulletinKind::CityTierAchieved { tier }) && b.visible_for(owner)
    }) else {
        state.town_tier_success_tier = None;
        return;
    };
    let doc = world.proclamation(owner, tier);
    let name = &world.players.iter().find(|p| p.player_id == owner).unwrap().town_name;
    let now = ctx.input(|i| i.time);
    let age = (now - *state.tier_reveal_started.get_or_insert(now)) as f32;
    let awards = doc.map_or(&[][..], |d| d.achievements.as_slice());
    let shown = ((age + 0.5).floor() as usize).min(awards.len());
    for index in usize::from(state.tier_revealed)..shown {
        actions.sfx.push(SfxKind::CityTierAchievement(index as u8));
    }
    state.tier_revealed = shown as u8;
    if age >= 3.5 { jingle(state, actions); }

    let size = vec2(683.0, 862.0);
    fitted_area(ctx, "sh_city_tier_success", size, WindowPosition::Centered, |ui, window| {
        let origin = window.min;
        paint_gui_window(ui.painter(), ctx, tex, assets, window, 1.0);
        let heading = doc.map_or_else(|| lang::resolve_text(&notice.title), |d| resolve_text(&d.dialog_title));
        let rect = Rect::from_min_size(origin + vec2(14.0, 8.0), vec2(655.0, 46.0));
        paint_gui_title(ui.painter(), ctx, tex, assets, rect, &heading, 26.0, 1.0);
        let close = Rect::from_min_size(origin + vec2(636.0, 13.0), Vec2::splat(30.0));
        if sh_close_button(ui, ctx, tex, assets, close) {
            state.town_tier_success_tier = None;
            actions.extra_sfx.push(SfxKind::BulletinPageUp);
            return;
        }
        let paper = Rect::from_min_size(origin + vec2(20.0, 63.0), vec2(643.0, 690.0));
        skin::picture(ui, tex, assets, PAPER, paper);
        let at = |x, y| paper.min + vec2(x, y);
        let area = |y, height| Rect::from_min_size(at(43.0, y), vec2(557.0, height));
        let title = t("stonehearth.ui.game.bulletin.city_dialog.proclamation");
        paragraph(ui, title, Rect::from_min_size(at(184.0, 77.0), vec2(412.0, 58.0)), control_font(36.0), true);
        if let Some(doc) = doc {
            paint_outlined_text(ui.painter(), at(390.0, 165.0), Align2::CENTER_CENTER, &resolve_text(&doc.tier_title),
                control_font(40.0), GOLD, 1.5);
            paragraph(ui, resolve_text(&doc.reward_message), area(215.0, 74.0), control_font(24.0), false);
            paragraph(ui, resolve_text(&doc.reward_message_ctd), area(374.0, 92.0), control_font(24.0), false);
        } else {
            paragraph(ui, lang::resolve_text(&notice.message), area(374.0, 92.0), control_font(24.0), false);
        }
        paragraph(ui, name.clone(), area(292.0, 78.0), script_font(50.0), true);
        for (index, award) in awards.iter().take(shown).enumerate() {
            let column = 564.0 / awards.len() as f32;
            let pos = at(40.0 + (index as f32 + 0.5) * column, 511.0);
            achievement(ui, tex, assets, award, pos, column, age - index as f32 - 0.5);
        }
        let button = Rect::from_center_size(origin + vec2(341.5, 792.0), vec2(200.0, 50.0));
        sh_clipped_child(ui, button, |ui| {
            if skin_button(ui, tex, assets, &t("stonehearth.ui.game.common.ok"), button.size(), false).clicked() {
                jingle(state, actions);
                actions.player_commands.push(PlayerCommand::HandleBulletin { bulletin_id: notice.id });
                state.town_tier_success_tier = None;
                actions.clicked_ui = true;
            }
        });
    });
}
