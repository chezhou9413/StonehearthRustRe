use sh_assets::i18n as lang;
use super::*;

//绘制目标占位格和清晰插入标线，区分移动落位、撤销和原位取消。
pub(in crate::ui_workshop::orders) fn placeholder(ui: &Ui, rect: Rect, preview: &Preview, total: usize, strip: bool) {
    let painter = ui.painter();
    if preview.will_move() {
        let gold = Color32::from_rgb(255, 204, 64);
        painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(237, 190, 84, 38));
        painter.rect_stroke(rect, 0.0, Stroke::new(2.0_f32, gold), StrokeKind::Inside);
        let y = if preview.to < preview.from { rect.top() + 3.0 } else { rect.bottom() - 3.0 };
        painter.line_segment([pos2(rect.left() + 4.0, y), pos2(rect.right() - 4.0, y)], Stroke::new(3.0_f32, gold));
        let cap = if strip { 6.0 } else { 8.0 };
        let inward = if preview.to < preview.from { cap } else { -cap };
        painter.add(Shape::convex_polygon(
            vec![pos2(rect.left() + 2.0, y), pos2(rect.left() + 2.0 + cap, y), pos2(rect.left() + 2.0, y + inward)],
            gold,
            Stroke::NONE,
        ));
        painter.add(Shape::convex_polygon(
            vec![pos2(rect.right() - 2.0, y), pos2(rect.right() - 2.0, y + inward), pos2(rect.right() - 2.0 - cap, y)],
            gold,
            Stroke::NONE,
        ));
        let text = if strip {
            format!("#{}", preview.to + 1)
        } else {
            lang::trf("ui.workshop.insert_first_bits", &[format_args!("{}", preview.to + 1), format_args!("{}", total)])
        };
        let size = if strip { 14.0 } else { 17.0 };
        skin::caption(ui, rect, Align2::CENTER_CENTER, &text, size, Color32::from_rgb(255, 224, 120));
    } else if preview.trash {
        painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(150, 35, 30, 72));
        painter.rect_stroke(rect, 0.0, Stroke::new(1.5_f32, Color32::from_rgb(235, 88, 78)), StrokeKind::Inside);
    } else {
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(90));
        painter.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, Color32::from_white_alpha(125)), StrokeKind::Inside);
    }
}

//为跟随指针的拖动图块叠加强调边框或列表外松手取消提示。
pub(in crate::ui_workshop::orders) fn floating_frame(ui: &Ui, rect: Rect, preview: &Preview, strip: bool) {
    let painter = ui.painter();
    if preview.trash {
        painter.rect_stroke(rect, 0.0, Stroke::new(2.0_f32, Color32::from_rgb(255, 96, 88)), StrokeKind::Inside);
    } else if !preview.inside {
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(125));
        painter.rect_stroke(rect, 0.0, Stroke::new(1.5_f32, Color32::from_gray(185)), StrokeKind::Inside);
        let text = if strip { lang::tr("ui.workshop.let_go_cancel") } else { lang::tr("ui.workshop.other_organiser") };
        let size = if strip { 12.0 } else { 16.0 };
        skin::caption(ui, rect, Align2::CENTER_CENTER, text, size, Color32::from_gray(235));
    } else {
        painter.rect_stroke(rect, 0.0, Stroke::new(2.0_f32, Color32::from_rgb(255, 204, 64)), StrokeKind::Inside);
    }
}

//在长队列顶部和底部绘制溢出与拖动自动滚动提示。
pub(in crate::ui_workshop::orders) fn edge_scroll_hints(
    ui: &Ui,
    viewport: Rect,
    can_up: bool,
    can_down: bool,
    preview: Option<&Preview>,
    strip: bool,
) {
    if !can_up && !can_down {
        return;
    }
    let painter = ui.painter().with_clip_rect(viewport.intersect(ui.clip_rect()));
    for (is_top, enabled) in [(true, can_up), (false, can_down)] {
        if !enabled {
            continue;
        }
        if let Some(p) = preview {
            let active = if is_top { p.auto_scroll > 0.0 } else { p.auto_scroll < 0.0 };
            let h = if strip { 20.0 } else { 26.0 };
            let band = if is_top {
                Rect::from_min_size(viewport.min, vec2(viewport.width(), h))
            } else {
                Rect::from_min_max(pos2(viewport.left(), viewport.bottom() - h), viewport.max)
            };
            let bg = if active {
                Color32::from_rgba_unmultiplied(132, 96, 24, 215)
            } else {
                Color32::from_rgba_unmultiplied(18, 16, 14, 170)
            };
            let accent = if active {
                Color32::from_rgb(255, 214, 72)
            } else {
                Color32::from_rgb(190, 158, 86)
            };
            painter.rect_filled(band, 0.0, bg);
            let line_y = if is_top { band.bottom() - 1.0 } else { band.top() + 1.0 };
            painter.line_segment(
                [pos2(band.left(), line_y), pos2(band.right(), line_y)],
                Stroke::new(if active { 2.0_f32 } else { 1.0 }, accent),
            );
            let text = match (strip, is_top, active) {
                (true, true, _) => "▲",
                (true, false, _) => "▼",
                (false, true, true) => lang::tr("ui.workshop.zipper_scrolling_up"),
                (false, false, true) => lang::tr("ui.workshop.zen_rolling_down"),
                (false, true, false) => lang::tr("ui.workshop.scroll_up_top_edge"),
                (false, false, false) => lang::tr("ui.workshop.scroll_down_bottom_edge"),
            };
            let size = if strip { 13.0 } else { 14.0 };
            skin::caption(ui, band, Align2::CENTER_CENTER, text, size, accent);
        } else if !strip {
            let h = 16.0;
            let band = if is_top {
                Rect::from_min_size(viewport.min, vec2(viewport.width(), h))
            } else {
                Rect::from_min_max(pos2(viewport.left(), viewport.bottom() - h), viewport.max)
            };
            painter.rect_filled(band, 0.0, Color32::from_black_alpha(125));
            let text = if is_top { "▲" } else { "▼" };
            skin::caption(ui, band, Align2::CENTER_CENTER, text, 11.0, Color32::from_rgb(196, 174, 120));
        }
    }
}
