use sh_assets::i18n as lang;
use egui::{Align2, Color32, Context, CursorIcon, Pos2, Rect, RichText, Sense, Ui, Vec2, vec2};
use sh_assets::vanilla::LoadoutPackDef;
use sh_assets::{AssetDatabase, i18n::t};
use sh_sim::EmbarkConfig;
use super::preparation;

use crate::audio::SfxKind;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use crate::ui_shell_kit::{
    Stage1080, paint_highlight_corners, paint_icon_contain, paint_outlined_text,
    sh_flat_button, sh_green_button, sh_scrolling_child,
};

const GOLD: Color32 = Color32::from_rgb(255, 192, 0);
const INK: Color32 = Color32::from_rgb(36, 28, 16);
const LINE: f32 = 112.0;

//两页共用原包的物品顺序，金币沿用自己的数量和图标。
fn contents(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, pack: &LoadoutPackDef,
    area: Rect, columns: usize, centered: bool) {
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    let stride = area.width() / columns as f32;
    for (line, entries) in pack.items.chunks(columns).enumerate() {
        let width = stride * entries.len() as f32;
        let pad = if centered { (area.width() - width) * 0.5 } else { 0.0 };
        let start = area.left_top() + vec2(pad, line as f32 * LINE);
        for (column, entry) in entries.iter().enumerate() {
            let at = start + vec2(column as f32 * stride, 0.0);
            let bounds = Rect::from_min_size(at, vec2(stride, LINE));
            if !ui.is_rect_visible(bounds) { continue; }
            let rect = Rect::from_min_size(at + vec2((stride - 60.0) * 0.5, 0.0), Vec2::splat(60.0));
            painter.rect_filled(rect, 0.0, Color32::from_rgb(117, 108, 84));
            if let Some(path) = &entry.icon_path && let Some(icon) = tex.get_or_load_icon(ui.ctx(), assets, path) {
                paint_icon_contain(&painter, rect, &icon, Color32::WHITE);
            }
            let amount = if entry.gold > 0 { entry.gold as usize } else { entry.amount };
            paint_outlined_text(&painter, rect.right_bottom() + vec2(-6.0, 8.0), Align2::RIGHT_BOTTOM,
                &amount.to_string(), control_font(20.0), Color32::WHITE, 1.5);
            let longest = entry.display_name.split_whitespace().map(|word|
                painter.layout_no_wrap(word.to_owned(), control_font(16.0), INK).size().x).fold(1.0, f32::max);
            let size = (16.0 * (stride - 6.0) / longest).clamp(12.0, 16.0);
            let mut job = egui::text::LayoutJob::simple(entry.display_name.clone(), control_font(size), INK, stride - 4.0);
            job.halign = egui::Align::Center;
            job.wrap.max_rows = 2;
            let text = painter.layout_job(job);
            painter.galley(at + vec2(stride * 0.5, 68.0), text, INK);
            if centered {
                ui.interact(bounds, ui.id().with((line, column)), Sense::hover()).on_hover_text(&entry.display_name);
            }
        }
    }
}

//在画布内单独滚动物资列表，行高随物品行数增长，选择标识与物资包键绑定。
fn list(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, packs: &[LoadoutPackDef],
    embark: &mut EmbarkConfig, actions: &mut UiActions) {
    ui.spacing_mut().item_spacing.y = 0.0;
    for pack in packs {
        let h = 18.0 + LINE * pack.items.len().div_ceil(9) as f32;
        let (_, slot) = ui.allocate_space(vec2(940.0, h + 15.0));
        if !ui.is_rect_visible(slot) { continue; }
        let row = Rect::from_min_size(slot.min + vec2(20.0, 15.0), vec2(920.0, h));
        let response = ui.interact(row, ui.id().with(&pack.key), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if response.clicked() {
            embark.set_loadout(&pack.key);
            actions.extra_sfx.push(SfxKind::UiFocus);
        }
        let painter = ui.painter();
        painter.rect_filled(row, 0.0, Color32::from_rgb(170, 156, 122));
        if pack.key == embark.loadout_key {
            paint_highlight_corners(painter, ui.ctx(), tex, assets, row.expand(1.0), 1.0);
        }
        paint_outlined_text(painter, row.min + vec2(30.0, 0.0), Align2::LEFT_CENTER,
            &pack.display_name, control_font(23.0), GOLD, 1.5);
        let area = Rect::from_min_max(row.min + vec2(20.0, 16.0), row.max);
        contents(ui, tex, assets, pack, area, 9, false);
    }
    ui.add_space(6.0);
}

//右页居中显示选中包。王国随行信物和基础材料另列在印章提示中。
fn details(ui: &mut Ui, stage: &Stage1080, tex: &mut UiTextures, assets: &AssetDatabase,
    embark: &EmbarkConfig, pack: &LoadoutPackDef) {
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    if let Some(path) = &pack.splash_image && let Some(image) = tex.get_or_load_icon(ui.ctx(), assets, path) {
        paint_icon_contain(ui.painter(), stage.rect(1180.0, 286.0, 655.0, 322.0), &image, Color32::WHITE);
    }
    if let Some(path) = &pack.seal_image && let Some(seal) = tex.get_or_load_icon(ui.ctx(), assets, path) {
        let rect = Rect::from_min_size(stage.pos(1180.0, 120.0), seal.size_vec2());
        ui.painter().image(seal.id(), rect, uv, Color32::WHITE);
        let gifts = if embark.profile(&assets.vanilla).is_some_and(|p| p.loadouts.is_some()) {
            embark.kingdom_name(&assets.vanilla).to_owned()
        } else {
            let kingdom = &assets.vanilla.ecology.kingdoms[embark.kingdom as usize];
            let mut gifts = lang::trf("ui.roster.supplies_n", &[format_args!("{}", kingdom.display_name),
                format_args!("{}", kingdom.starting_talisman_name)]);
            let count = assets.vanilla.embark.starting_resource_count;
            if count > 0 { gifts.push_str(&format!("\n{} × {count}", kingdom.starting_resource_name)); }
            gifts
        };
        ui.interact(rect, ui.id().with("camp_supplies"), Sense::hover()).on_hover_text(gifts);
    }
    let title = stage.rect(1340.0, 130.0, 470.0, 40.0);
    let w = ui.painter().layout_no_wrap(pack.display_name.clone(), control_font(26.0), GOLD).size().x;
    paint_outlined_text(ui.painter(), title.center(), Align2::CENTER_CENTER, &pack.display_name,
        control_font(26.0 * (title.width() / w).min(1.0)), GOLD, 1.5);
    sh_scrolling_child(ui, stage.rect(1340.0, 180.0, 470.0, 98.0), |ui| {
        ui.label(RichText::new(&pack.description).size(16.0).color(INK));
    });
    ui.push_id(&pack.key, |ui| {
        let area = stage.rect(1200.0, 620.0, 610.0, 232.0);
        if let Some(supplies) = &embark.supplies {
            preparation::supplies::summary(ui, tex, assets, area, supplies);
        } else if pack.items.len() <= 12 {
            contents(ui, tex, assets, pack, area, 6, true);
        } else {
            sh_scrolling_child(ui, area, |ui| {
                let h = LINE * pack.items.len().div_ceil(6) as f32;
                let (_, space) = ui.allocate_space(vec2(ui.available_width(), h));
                contents(ui, tex, assets, pack, space, 6, true);
            });
        }
        sh_scrolling_child(ui, stage.rect(1230.0, 865.0, 552.0, 68.0), |ui| {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(&pack.tooltip).size(16.0).color(Color32::from_rgb(76, 66, 46)));
            });
        });
    });
}

//物资页按原始画布坐标绘制，选中后图文和数量同时切换。
pub fn draw_loadout_screen(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
    state: &mut UiState, embark: &mut EmbarkConfig, actions: &mut UiActions) {
    Stage1080::show_page(ctx, "embark_loadout", |ui, stage| {
        stage.paint_backdrop(ui.painter());
        if let Some(bg) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/loadout_screen/images/bg.png") {
            stage.paint_canvas(ui.painter(), &bg);
        }
        paint_outlined_text(ui.painter(), stage.pos(20.0, 20.0), Align2::LEFT_TOP,
            &t("stonehearth.ui.shell.loadout.title"), control_font(32.0), GOLD, 2.0);
        if sh_green_button(ui, ctx, tex, assets, stage.rect(1686.0, 14.0, 206.0, 48.0), lang::tr("ui.roster.return_title"), 19.0, 1.0).clicked() {
            state.quit_request = Some(crate::ui_settings::QuitTarget::Menu);
            actions.small_click = true;
        }
        let packs = assets.vanilla.loadouts(embark.kingdom as u8, embark.kingdom_profile);
        if !packs.iter().any(|p| p.key == embark.loadout_key) { embark.set_loadout(&packs[0].key); }
        ui.push_id(embark.kingdom_slot(), |ui| {
            sh_scrolling_child(ui, stage.rect(90.0, 188.0, 980.0, 720.0), |ui| {
                list(ui, tex, assets, packs, embark, actions);
            });
        });
        let selected = packs.iter().find(|p| p.key == embark.loadout_key).unwrap();
        details(ui, &stage, tex, assets, embark, selected);
        if preparation::button(ui, tex, assets, stage.rect(1220.0, 960.0, 410.0, 66.0), "prepare_carefully.goods") {
            let draft = embark.supplies.clone().unwrap_or_else(|| sh_sim::embark::Supplies::from_pack(selected, &assets.resources));
            state.preparation = Some(preparation::Editor::Supplies { draft, search: String::new() });
            actions.small_click = true;
        }
        if let Some(coins) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/loadout_screen/images/coins.png") {
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            ui.painter().image(coins.id(), stage.rect(10.0, 803.0, 281.0, 228.0), uv, Color32::WHITE);
        }
        if sh_green_button(ui, ctx, tex, assets, stage.rect(306.0, 990.0, 196.0, 60.0),
            lang::tr("ui.roster.back_party"), 21.0, 1.0).clicked() {
            actions.goto_roster = true;
            actions.closed_menu = true;
        }
        if sh_flat_button(ui, ctx, tex, assets, stage.rect(1725.0, 955.0, 150.0, 78.0),
            &t("stonehearth.ui.shell.loadout.start"), 30.0, 1.0, true).clicked() {
            actions.goto_settlement = true;
            actions.extra_sfx.push(SfxKind::UiEmbark);
        }
    });
    preparation::draw(ctx, tex, assets, state, embark, actions);
}
