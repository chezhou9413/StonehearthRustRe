use sh_assets::i18n as lang;
use egui::{
    Align, Align2, Color32, CursorIcon, FontId, Rect, Sense, Shape, Stroke, StrokeKind, TextFormat,
    Ui, Vec2, pos2, vec2,
};
use sh_assets::i18n::t;

use crate::ui_game_skin::{control_font, selection_frame};
use crate::ui_hud::skin;

//单行选择项的排版与交互参数。
pub(super) struct ChoiceRow<'a> {
    pub id: egui::Id,
    pub scrolled: bool,
    pub classic: bool,
    pub name: &'a str,
    pub desc: &'a str,
    pub lock_reason: Option<&'a str>,
    pub detail: &'a str,
    pub seasons_preferred: Option<bool>,
    pub enabled: bool,
    pub selected: bool,
    pub scroll_align: Option<Align>,
}

//绘制农田作物、牧场畜种或猎场目标行，支持长名/锁定原因自动换行、选中高亮和一次性定位。
pub(super) fn draw_choice_row(
    ui: &mut Ui,
    texture: impl FnOnce() -> Option<egui::TextureHandle>,
    row: ChoiceRow<'_>,
    hover_ui: impl FnOnce(&mut Ui),
) -> bool {
    let width = ui.available_width().max(1.0);
    let left_pad = 6.0_f32.min(width * 0.05);
    let right_pad = 8.0_f32.min(width * 0.06);
    let icon_size = (width * 0.27).min(if row.classic { 38.0 } else { 68.0 });
    let icon_space = left_pad + icon_size + right_pad;
    let text_w = (width - icon_space - right_pad).max(1.0);
    let badge_inline = row.selected && text_w >= 102.0;
    let title_w = if badge_inline { text_w - 46.0 } else { text_w };

    let name_color = if row.enabled {
        Color32::WHITE
    } else {
        Color32::from_gray(196)
    };
    let desc_color = if row.enabled {
        Color32::from_gray(236)
    } else {
        Color32::from_gray(172)
    };
    let lock_color = Color32::from_rgb(242, 154, 118);

    //短名称保持 19px 单行描边；超宽时自动换行，不再硬切后半截。
    let single_w = ui
        .painter()
        .layout_no_wrap(row.name.to_owned(), control_font(19.0), name_color)
        .size()
        .x;
    let wrapped_name = (single_w > title_w).then(|| {
        ui.painter()
            .layout(row.name.to_owned(), control_font(17.0), name_color, title_w)
    });
    let name_h = wrapped_name
        .as_ref()
        .map_or(24.0, |galley| galley.size().y.max(22.0));

    let lock_galley = row
        .lock_reason
        .filter(|reason| !reason.is_empty())
        .map(|reason| {
            ui.painter()
                .layout(reason.to_owned(), FontId::proportional(14.5), lock_color, text_w)
        });
    let desc_galley = (!row.classic && !row.desc.is_empty()).then(|| {
        ui.painter()
            .layout(row.desc.to_owned(), FontId::proportional(14.5), desc_color, text_w)
    });
    let seasons_galley = (!row.classic && !row.detail.is_empty()).then(|| {
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = text_w;
        let font = control_font(13.5);
        if row.seasons_preferred.is_some() {
            let tag = format!("{} ", t("stonehearth.ui.game.zones_mode.farm.preferred_seasons").trim());
            job.append(&tag, 0.0, TextFormat::simple(font.clone(), Color32::from_rgb(198, 170, 96)));
        }
        let season_color = if !row.enabled {
            Color32::from_gray(170)
        } else if row.seasons_preferred != Some(false) {
            Color32::from_rgb(228, 240, 200)
        } else {
            Color32::from_rgb(236, 204, 146)
        };
        job.append(
            row.detail,
            0.0,
            TextFormat {
                font_id: font,
                color: season_color,
                ..Default::default()
            },
        );
        ui.painter().layout_job(job)
    });

    let badge_below = row.selected && !badge_inline && text_w >= 40.0;
    let mut content_h = name_h + if badge_below { 24.0 } else { 0.0 };
    if let Some(galley) = &lock_galley {
        content_h += 3.0 + galley.size().y;
    }
    if let Some(galley) = &desc_galley {
        content_h += 3.0 + galley.size().y;
    }
    if let Some(galley) = &seasons_galley {
        content_h += 4.0 + galley.size().y;
    }

    let pad_y = 7.0;
    let total_h = (content_h + pad_y * 2.0).max(if row.classic { 46.0 } else { 80.0 });
    let sense = if row.enabled { Sense::click() } else { Sense::hover() };
    let (_, rect) = ui.allocate_space(vec2(width, total_h));
    let response = ui.interact(rect, ui.id().with(row.id), sense);

    //必须在可见裁剪早退前触发滚动定位，才能把屏幕外选中项滚进视口。
    if let Some(align) = row.scroll_align {
        ui.scroll_to_rect(rect, Some(align));
    }
    if !ui.is_rect_visible(rect) {
        return false;
    }

    if row.selected {
        ui.painter()
            .rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(128, 102, 52, 130));
    }
    if response.hovered() {
        let alpha = if row.enabled {
            if row.selected { 20 } else { 29 }
        } else {
            14
        };
        ui.painter().rect_filled(rect, 0.0, Color32::from_white_alpha(alpha));
    }
    if row.selected {
        selection_frame(ui, rect, true);
    } else if row.enabled && response.hovered() {
        selection_frame(ui, rect, false);
    } else {
        ui.painter().line_segment(
            [pos2(rect.left() + 4.0, rect.bottom() - 0.5), pos2(rect.right() - 4.0, rect.bottom() - 0.5)],
            Stroke::new(1.0_f32, Color32::from_black_alpha(70)),
        );
    }

    let icon_tint = if row.enabled {
        Color32::WHITE
    } else {
        Color32::from_gray(165)
    };
    let icon = Rect::from_center_size(rect.left_center() + vec2(left_pad + icon_size * 0.5, 0.0), Vec2::splat(icon_size));
    if let Some(texture) = texture() {
        skin::icon(ui, &texture, icon, icon_tint);
    }

    let row_clip = rect.intersect(ui.clip_rect());
    let painter = ui.painter().with_clip_rect(row_clip);
    let mut y = rect.top() + (rect.height() - content_h) * 0.5;
    let x = rect.left() + icon_space;

    if let Some(galley) = wrapped_name {
        let pos = pos2(x, y);
        painter.add(Shape::galley_with_override_text_color(
            pos + vec2(1.0, 1.0),
            galley.clone(),
            Color32::BLACK,
        ));
        painter.galley(pos, galley, name_color);
    } else {
        skin::caption(
            ui,
            Rect::from_min_size(pos2(x, y), vec2(title_w, name_h)),
            Align2::LEFT_CENTER,
            row.name,
            19.0,
            name_color,
        );
    }

    if badge_inline || badge_below {
        let at = if badge_inline { pos2(rect.right() - right_pad - 40.0, y + 2.0) } else { pos2(x, y + name_h + 2.0) };
        let badge = Rect::from_min_size(at, vec2(40.0, 20.0));
        painter.rect(
            badge,
            0.0,
            Color32::from_rgba_unmultiplied(46, 36, 20, 210),
            Stroke::new(1.0_f32, Color32::from_rgb(237, 190, 84)),
            StrokeKind::Inside,
        );
        skin::caption(ui, badge, Align2::CENTER_CENTER, lang::tr("ui.farm.now"), 12.0, Color32::from_rgb(254, 219, 23));
    }

    y += name_h + if badge_below { 24.0 } else { 0.0 };
    if let Some(galley) = lock_galley {
        y += 3.0;
        let h = galley.size().y;
        painter.galley(pos2(x, y), galley, lock_color);
        y += h;
    }
    if let Some(galley) = desc_galley {
        y += 3.0;
        let h = galley.size().y;
        painter.galley(pos2(x, y), galley, desc_color);
        y += h;
    }
    if let Some(galley) = seasons_galley {
        y += 4.0;
        painter.galley(pos2(x, y), galley, Color32::WHITE);
    }

    let response = response.on_hover_ui(hover_ui);
    let response = if row.enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    };
    row.enabled && crate::ui_build_designer::card_clicked(&response, row.scrolled)
}

//牧场和猎场沿用分列选择行，附加信息显示容量、饲料或巡查周期。
pub(crate) fn zone_choice(
    ui: &mut egui::Ui,
    value: u16,
    selected: bool,
    scrolled: bool,
    texture: impl FnOnce() -> Option<egui::TextureHandle>,
    name: &str,
    desc: &str,
    detail: &str,
    enabled: bool,
) -> bool {
    draw_choice_row(
        ui,
        texture,
        ChoiceRow {
            id: egui::Id::new(("animal", value)), classic: false,
            scrolled,
            name,
            desc: if enabled { desc } else { "" },
            lock_reason: (!enabled && !desc.is_empty()).then_some(desc),
            detail,
            seasons_preferred: None,
            enabled,
            selected,
            scroll_align: None,
        },
        |ui| {
            ui.set_max_width(320.0);
            ui.strong(name);
            if !desc.is_empty() {
                if enabled {
                    ui.label(desc);
                } else {
                    ui.colored_label(Color32::from_rgb(242, 154, 118), desc);
                }
            }
            if !detail.is_empty() { ui.label(detail); }
        },
    )
}
