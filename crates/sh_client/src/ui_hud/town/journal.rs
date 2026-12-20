use sh_assets::i18n as lang;
use super::skin;
use crate::audio::SfxKind;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use egui::{Align2, Color32, Rect, RichText, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_assets::i18n::t;
use sh_sim::GameWorld;
use sh_sim::town::journal::JournalDay;

const INK: Color32 = Color32::from_rgb(48, 32, 19);
const OCHRE: Color32 = Color32::from_rgb(160, 64, 0);

//左右页各自滚动，落款始终紧跟对应的日志条目。
fn page(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, page: Rect, left: bool, day: &JournalDay) {
    let (side, icon, label, empty) = if left {
        ("left", "gripes", "gripes", "gripe_empty")
    } else {
        ("right", "praises", "praises", "praise_empty")
    };
    let image = format!("stonehearth/ui/root/css/images/book/page_{side}.png");
    if let Some(tex) = tex.get_or_load_icon(ui.ctx(), assets, &image) {
        let uv = Rect::from_min_max(egui::Pos2::ZERO, pos2(if left { 0.5 } else { 1.0 }, 1.0));
        ui.painter().image(tex.id(), page, uv, Color32::WHITE);
    }
    let inset = if left { 41.0 } else { 25.0 };
    let inner = Rect::from_min_max(page.min + vec2(inset, 15.0), page.max - vec2(66.0 - inset, 21.0));
    let header = Rect::from_min_size(inner.min, vec2(inner.width(), 44.0));
    let x = if left { header.right() - 44.0 } else { header.left() };
    skin::picture(ui, tex, assets, &format!("stonehearth/ui/game/town/images/{icon}.png"),
        Rect::from_min_size(pos2(x, header.top()), Vec2::splat(44.0)));
    let align = if left { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
    ui.painter().text(align.pos_in_rect(&header.shrink2(vec2(48.0, 0.0))), align,
        t(&format!("stonehearth.ui.game.town_overview.journal.{label}")), control_font(24.0), INK);
    let text = Rect::from_min_max(header.left_bottom() + vec2(0.0, 3.0), inner.max);
    skin::region(ui, text, |ui| {
        egui::ScrollArea::vertical().id_salt(("entries", day.day, left)).auto_shrink([false, false]).show(ui, |ui| {
            let mut entries = day.entries.iter().filter(|e| e.event.complaint() == left).peekable();
            if entries.peek().is_none() {
                let message = t(&format!("stonehearth.ui.game.town_overview.journal.{empty}"));
                ui.label(RichText::new(message).size(16.0).color(INK));
            }
            for entry in entries {
                let (title, body) = entry.localized();
                if !title.is_empty() { ui.label(RichText::new(title).size(17.0).strong().color(OCHRE)); }
                ui.label(RichText::new(body).size(16.0).color(INK));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(format!("—— {}", entry.author)).size(15.0).color(INK));
                });
                ui.add_space(7.0);
            }
        });
    });
}

//点书页或日期箭头逐日翻阅，始终以实际日期跟踪选择，历史页滚出时切回最新页。
pub(super) fn draw(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, state: &mut UiState,
    owner: u8, actions: &mut UiActions,
) {
    let pages = &world.town(owner).journal;
    let area = ui.available_rect_before_wrap();
    let book = Rect::from_min_max(area.min, area.max - vec2(0.0, 31.0));
    skin::picture(ui, tex, assets, "stonehearth/ui/root/css/images/book/cover.png", book);
    if pages.is_empty() {
        let empty = t("stonehearth.ui.game.town_overview.journal.default_message");
        ui.painter().text(book.center(), Align2::CENTER_CENTER, empty, control_font(22.0), INK);
        return;
    }
    let idx = pages.iter().position(|p| Some(p.day) == state.journal_day).unwrap_or(pages.len() - 1);
    let day = &pages[idx];
    let date = Rect::from_center_size(pos2(area.center().x, area.bottom() - 17.0), vec2(207.0, 34.0));
    skin::picture(ui, tex, assets, "stonehearth/ui/game/town/images/date_bg.png", date);
    skin::caption(ui, date, Align2::CENTER_CENTER, &day.date, 15.0, Color32::WHITE);
    for left in [true, false] {
        let dest = if left { idx.checked_sub(1) } else { (idx + 1 < pages.len()).then_some(idx + 1) };
        let paper = if left { Rect::from_min_max(book.min, book.center_bottom()) }
            else { Rect::from_min_max(book.center_top(), book.max) };
        let (arrow, x, tip) = if left { ("prev", date.left() - 35.0, lang::tr("ui.hud.day_before")) } else { ("next", date.right(), lang::tr("ui.hud.day_after")) };
        let button = Rect::from_min_size(pos2(x, date.top()), vec2(35.0, 31.0));
        let path = format!("stonehearth/ui/game/town/images/date_{arrow}.png");
        if let Some(img) = tex.get_or_load_icon(ui.ctx(), assets, &path) {
            skin::icon(ui, &img, button, if dest.is_some() { Color32::WHITE } else { Color32::from_gray(95) });
        }
        if let Some(dest) = dest {
            let turn = ui.interact(paper, ui.id().with(("page", left)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let arrow = ui.interact(button, ui.id().with(("arrow", left)), Sense::click()).on_hover_text(tip);
            if turn.clicked() || arrow.clicked() {
                state.journal_day = (dest + 1 < pages.len()).then_some(pages[dest].day);
                actions.extra_sfx.push(if left { SfxKind::BulletinPageUp } else { SfxKind::BulletinPageDown });
            }
        }
        page(ui, tex, assets, paper, left, day);
    }
}
