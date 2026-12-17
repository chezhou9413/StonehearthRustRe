use egui::{Align, Align2, Color32, Context, Frame, Layout, Pos2, Rect, RichText, ScrollArea, Sense, UiBuilder};
use serde::Deserialize;
use serde_json::Value;
use sh_assets::AssetDatabase;
use std::sync::Arc;

use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{border_image, skin_tab};
use crate::ui_shell_kit::{Stage1080, sh_clipped_child};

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

//展开制作人员名单里的本地化键。
fn credit_text(value: &str, locale: &Value) -> String {
    let Some(key) = value
        .strip_prefix("i18n(stonehearth:")
        .and_then(|key| key.strip_suffix(')'))
    else {
        return value.into();
    };
    let path = format!("/{}", key.replace('.', "/"));
    locale
        .pointer(&path)
        .and_then(Value::as_str)
        .unwrap_or(value)
        .to_owned()
}

//保留原始分组顺序，让滚动列表只绘制眼下可见的行。
fn load_credits(assets: &AssetDatabase) -> Result<Vec<(bool, String)>, String> {
    let load = |path| assets.read_media(path).map_err(|err| err.to_string());
    let credits: Credits =
        serde_json::from_slice(&load("stonehearth/ui/shell/about/credits.json")?).map_err(|err| err.to_string())?;
    let locale: Value =
        serde_json::from_slice(&load("stonehearth/locales/en.json")?).map_err(|err| err.to_string())?;
    let mut rows = vec![(true, format!("Stonehearth · Rust {}", env!("CARGO_PKG_VERSION")))];
    for section in credits.sections {
        rows.push((true, credit_text(&section.title, &locale)));
        for entry in section.entries {
            let parts: Vec<_> = entry
                .iter()
                .filter(|part| !part.is_empty())
                .map(|part| credit_text(part, &locale))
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
    let mut text = String::from("Stonehearth 使用了以下开源软件。\n\n");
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

//绘制原版关于窗口、制作名单与开源声明页签。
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
                if state.about_tab == 0 {
                    let id = egui::Id::new("stonehearth_credits");
                    let rows = ctx.data_mut(|data| {
                        data.get_temp_mut_or_insert_with(id, || {
                            Arc::new(
                                load_credits(assets)
                                    .unwrap_or_else(|err| vec![(false, format!("无法读取制作名单：{err}"))]),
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
                    let id = egui::Id::new("stonehearth_attributions");
                    let text = ctx.data_mut(|data| {
                        data.get_temp_mut_or_insert_with(id, || {
                            Arc::new(
                                load_attributions(assets).unwrap_or_else(|err| format!("无法读取开源声明：{err}")),
                            )
                        })
                        .clone()
                    });
                    ScrollArea::vertical()
                        .id_salt("attributions")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.label(RichText::new(text.as_str()).size(15.0 * s).color(Color32::WHITE));
                        });
                }
            });
            let mut tabs = ui.new_child(
                UiBuilder::new()
                    .max_rect(stage.rect(745.0, 944.0, 370.0, 62.0))
                    .layout(Layout::left_to_right(Align::TOP)),
            );
            for (i, name) in ["制作名单", "开源声明"].iter().enumerate() {
                if skin_tab(
                    &mut tabs,
                    tex,
                    assets,
                    name,
                    egui::vec2(174.0, 53.0) * s,
                    state.about_tab == i as u8,
                )
                .clicked()
                {
                    state.about_tab = i as u8;
                    actions.small_click = true;
                }
            }
            close_resp.on_hover_text("关闭").clicked()
        });
    if response.inner || (response.is_top_modal && response.should_close()) {
        state.show_about_panel = false;
        actions.closed_menu = true;
    }
}
