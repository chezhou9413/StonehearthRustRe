use egui::{Align, Align2, Color32, Context, Frame, Layout, Pos2, Rect, ScrollArea, Sense, Ui, UiBuilder, vec2};
use serde::Deserialize;
use sh_assets::AssetDatabase;
use sh_assets::i18n::{current_language, resolve_text, t};
use std::sync::Arc;

use crate::ui::{AboutTab, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{border_image, skin_button, skin_tab};
use crate::ui_shell_kit::{Stage1080, paint_icon_contain, sh_clipped_child};

mod notices;

//保存原版名单各节标题、赞助者及制作人员姓名。
#[derive(Deserialize)]
struct Credits {
    sections: Vec<Section>,
}

//原版每个条目依次给出姓名和可选职务。
#[derive(Deserialize)]
struct Section {
    title: String,
    entries: Vec<Vec<String>>,
}

//只翻译原版名单的本地化键，保留姓名和众筹署名的原始拼写。
fn load_credits(assets: &AssetDatabase) -> Result<Vec<(bool, String)>, String> {
    let bytes = assets.read_media("stonehearth/ui/shell/about/credits.json").map_err(|err| err.to_string())?;
    let credits: Credits = serde_json::from_slice(&bytes).map_err(|err| err.to_string())?;
    let mut rows = vec![(true, t("ui.about.original_credits"))];
    for section in credits.sections {
        rows.push((true, resolve_text(&section.title)));
        for entry in section.entries {
            let parts: Vec<_> = entry
                .into_iter()
                .map(|part| if part.starts_with("i18n(") { resolve_text(&part) } else { part })
                .filter(|part| !part.is_empty())
                .collect();
            rows.push((false, parts.join(" - ")));
        }
    }
    Ok(rows)
}

//按声明文件中的换行、段落与列表标签呈现许可正文。
fn load_attributions(assets: &AssetDatabase) -> Result<String, String> {
    let html = assets
        .vfs
        .read_string("stonehearth/ui/shell/about/attributions.html")
        .map_err(|err| err.to_string())?;
    let mut text = String::new();
    for segment in html.split('<') {
        let Some((tag, body)) = segment.split_once('>') else {
            text.push_str(segment);
            continue;
        };
        match tag.trim() {
            "h2" | "/h2" | "u" | "/ol" | "/ul" => text.push_str("\n\n"),
            "br" | "br/" | "br /" => text.push('\n'),
            "li" => text.push_str("\n• "),
            _ => {}
        }
        let body = body.split_whitespace().collect::<Vec<_>>().join(" ");
        if !body.is_empty() {
            text.push_str(&body);
            text.push(' ');
        }
    }
    Ok(text
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " "))
}

//二维码和群号同屏显示，复制时只写入数字。
fn draw_feedback(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    stage: Stage1080,
    actions: &mut UiActions,
) {
    const GROUP: &str = "386067624";
    let top = ui.max_rect().center_top();
    let center = |y| top + vec2(0.0, y * stage.scale);
    let label = |y, size, text: &str, color| {
        ui.painter().text(center(y), Align2::CENTER_CENTER, text, stage.font(size), color);
    };
    label(34.0, 36.0, &t("ui.about.feedback_title"), Color32::from_rgb(255, 229, 87));
    label(84.0, 24.0, &t("ui.about.feedback_join"), Color32::WHITE);
    if let Some(qr) = tex.feedback_qr(ui.ctx()) {
        let rect = Rect::from_center_size(center(358.0), vec2(480.0, 480.0) * stage.scale);
        paint_icon_contain(ui.painter(), rect, &qr, Color32::WHITE);
    } else {
        label(358.0, 24.0, &t("ui.about.feedback_qr_error"), Color32::WHITE);
    }
    label(646.0, 38.0, &format!("{}  {GROUP}", t("ui.about.qq_group")), Color32::WHITE);

    let id = ui.id().with("qq_group_copied_until");
    let now = ui.input(|input| input.time);
    let copied = ui.data(|data| data.get_temp::<f64>(id).is_some_and(|until| now < until));
    let text = t(if copied { "ui.about.group_copied" } else { "ui.about.copy_group" });
    let size = vec2(280.0, 60.0) * stage.scale;
    sh_clipped_child(ui, Rect::from_center_size(center(722.0), size), |ui| {
        if skin_button(ui, tex, assets, &text, size, copied).clicked() {
            ui.ctx().copy_text(GROUP.to_owned());
            ui.data_mut(|data| data.insert_temp(id, now + 2.0));
            actions.small_click = true;
        }
    });
}

//复用原版窗口和页签，分别记录各页滚动位置。
pub(super) fn draw_about(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    stage: Stage1080,
    state: &mut UiState,
    actions: &mut UiActions,
) {
    let s = stage.scale;
    let frame = stage.rect(384.0, 50.0, 1092.0, 905.0);
    let response = egui::Modal::new("title_about".into())
        .frame(Frame::NONE)
        .show(ctx, |ui| {
            ui.set_min_size(stage.screen.size());
            ui.painter().rect_filled(frame, 0.0, Color32::from_black_alpha(229));
            if let Some(border) =
                tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/title/images/blog_border.png")
            {
                let cuts = [66.0, 24.0, 66.0, 66.0];
                border_image(
                    ui.painter(),
                    frame,
                    &border,
                    cuts,
                    cuts.map(|n| n * s),
                    10.0,
                    Color32::WHITE,
                );
            }
            let close = stage.rect(1417.0, 79.0, 33.0, 33.0);
            let close_resp = ui
                .allocate_rect(close, Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if let Some(icon) =
                tex.get_or_load_icon(ctx, assets, "stonehearth/ui/root/css/images/gui/close_button.png")
            {
                ui.painter().image(
                    icon.id(),
                    close,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            let body = stage.rect(450.0, 111.0, 960.0, 780.0);
            sh_clipped_child(ui, body, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if state.about_tab == AboutTab::Feedback {
                    draw_feedback(ui, tex, assets, stage, actions);
                } else if state.about_tab == AboutTab::Credits {
                    let id = egui::Id::new(("stonehearth_credits", current_language()));
                    let rows = ctx.data_mut(|data| {
                        data.get_temp_mut_or_insert_with(id, || {
                            Arc::new(
                                load_credits(assets)
                                    .unwrap_or_else(|err| vec![(false, format!("{} · {err}", t("ui.about.credits_error")))]),
                            )
                        })
                        .clone()
                    });
                    ScrollArea::vertical()
                        .id_salt("credits")
                        .auto_shrink([false, false])
                        .show_rows(ui, 22.0 * s, rows.len(), |ui, visible| {
                            for i in visible {
                                let (heading, text) = &rows[i];
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), 22.0 * s),
                                    Sense::hover(),
                                );
                                ui.painter().text(
                                    rect.center(),
                                    Align2::CENTER_CENTER,
                                    text,
                                    stage.font(if *heading { 20.0 } else { 18.0 }),
                                    if *heading {
                                        Color32::from_rgb(255, 229, 87)
                                    } else {
                                        Color32::WHITE
                                    },
                                );
                            }
                        });
                } else {
                    ScrollArea::vertical()
                        .id_salt(state.about_tab)
                        .auto_shrink([false, false])
                        .show(ui, |ui| notices::draw(ui, assets, state.about_tab, s));
                }
            });
            let mut tabs = ui.new_child(
                UiBuilder::new()
                    .max_rect(stage.rect(408.0, 944.0, 1044.0, 62.0))
                    .layout(Layout::left_to_right(Align::TOP)),
            );
            tabs.spacing_mut().item_spacing.x = 12.0 * s;
            for (tab, key) in [
                (AboutTab::Version, "ui.about.version"),
                (AboutTab::Permissions, "ui.about.permissions"),
                (AboutTab::License, "ui.about.open_source"),
                (AboutTab::Original, "ui.about.original"),
                (AboutTab::Credits, "ui.about.credits"),
                (AboutTab::Feedback, "ui.about.feedback"),
            ] {
                if skin_tab(
                    &mut tabs,
                    tex,
                    assets,
                    &t(key),
                    vec2(164.0, 53.0) * s,
                    state.about_tab == tab,
                )
                .clicked()
                {
                    state.about_tab = tab;
                    actions.small_click = true;
                }
            }
            close_resp.on_hover_text(t("ui.about.close")).clicked()
        });
    if response.inner || (response.is_top_modal && response.should_close()) {
        state.show_about_panel = false;
        actions.closed_menu = true;
    }
}
