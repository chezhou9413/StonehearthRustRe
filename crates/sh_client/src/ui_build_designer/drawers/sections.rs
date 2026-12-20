use sh_assets::i18n as lang;
use crate::ui_build_templates::{PAPER_DARK, PAPER_DARK_BORDER, PAPER_GOLD};
use crate::ui_build_designer::{card_clicked, list_text};
use egui::{Color32, CursorIcon, Rect, Sense, Ui, vec2};

//吸顶分组标题栏产生的交互变更
pub(super) enum Change {
    Toggle,
    Previous,
    Next,
}

//有可定位的配件时用金色标题标明入口，长名称仍保持单行。
pub(super) fn title(ui: &mut Ui, rect: Rect, label: &str, target: Option<(&str, bool)>) -> bool {
    let Some((name, available)) = target else {
        list_text(ui, rect, label, 16.0, Color32::WHITE);
        return false;
    };
    let sense = if available { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, ui.id().with("fixture_locate"), sense);
    let color = if available { PAPER_GOLD } else { Color32::WHITE };
    list_text(ui, rect, label, 16.0, color);
    if !available {
        response.on_hover_text(lang::trf("ui.build_designer.quality_inventory_production_portal_available", &[format_args!("{name}")]));
        return false;
    }
    if response.hovered() {
        ui.painter().hline(rect.x_range(), rect.bottom() - 2.0, (1.0, color));
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(lang::trf("ui.build_designer.positioning_place_expand_classification_unblock", &[format_args!("{name}")])).clicked()
}

//绘制家具目录分组的吸顶标题栏并处理折叠与翻组交互
pub(super) fn header(
    ui: &mut Ui,
    rect: Rect,
    tab: u8,
    group: usize,
    label: &str,
    count: usize,
    index: usize,
    groups: usize,
    collapsed: bool,
    can_toggle: bool,
    scrolled: bool,
) -> Option<Change> {
    ui.painter().rect_filled(rect, 1.0, PAPER_DARK_BORDER);
    let mut title = rect;
    let mut change = None;
    if groups > 1 {
        let next = rect.with_max_x(rect.right() - 2.0).with_min_x(rect.right() - 30.0);
        let prev = next.translate(vec2(-30.0, 0.0));
        let counter = rect.with_max_x(prev.left() - 4.0).with_min_x(prev.left() - 50.0);
        title = title.with_max_x(counter.left() - 2.0);
        let number = format!("{}/{}", index + 1, groups);
        crate::ui_hud::skin::fitted_caption(ui, counter, egui::Align2::CENTER_CENTER, &number, 12.0, 10.0, PAPER_GOLD);
        let id = ui.id().with(("fixture_nav", tab, group));
        if nav_button(ui, prev, id.with("prev"), true, index > 0, scrolled) {
            change = Some(Change::Previous);
        }
        if nav_button(ui, next, id.with("next"), false, index + 1 < groups, scrolled) {
            change = Some(Change::Next);
        }
    }

    let heading = if can_toggle {
        format!("{} {} ({})", if collapsed { "▸" } else { "▾" }, label, count)
    } else {
        format!("{} ({})", label, count)
    };
    if can_toggle {
        let tip = if collapsed { lang::tr("ui.build_designer.click_expand_grouping") } else { lang::tr("ui.build_designer.click_collapse_group") };
        let resp = ui.interact(title, ui.id().with(("fixture_group", tab, group)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
        if resp.hovered() { ui.painter().rect_filled(title, 1.0, Color32::from_white_alpha(18)); }
        if card_clicked(&resp, scrolled) { change = Some(Change::Toggle); }
    }
    list_text(ui, title.shrink2(vec2(6.0, 0.0)), &heading, 14.0, Color32::WHITE);
    change
}

//前后翻组按钮各占独立点击区，首组和末组禁用相应方向。
fn nav_button(ui: &mut Ui, rect: Rect, id: egui::Id, up: bool, enabled: bool, scrolled: bool) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(rect, id, sense);
    let tip = match (up, enabled) {
        (true, true) => lang::tr("ui.build_designer.previous_category"),
        (true, false) => lang::tr("ui.build_designer.first_class_already"),
        (false, true) => lang::tr("ui.build_designer.next_category"),
        (false, false) => lang::tr("ui.build_designer.other_organiser"),
    };
    let color = if !enabled { PAPER_GOLD.gamma_multiply(0.35) }
        else if resp.hovered() { Color32::WHITE } else { PAPER_GOLD };
    ui.painter().rect_filled(rect.shrink2(vec2(0.0, 2.0)), 1.0, PAPER_DARK);
    let y = if up { 2.5 } else { -2.5 };
    let point = rect.center() - vec2(0.0, y);
    for x in [-4.5, 4.5] {
        ui.painter().line_segment([rect.center() + vec2(x, y), point], (1.6, color));
    }
    let resp = resp.on_hover_text(tip);
    enabled && card_clicked(&resp.on_hover_cursor(CursorIcon::PointingHand), scrolled)
}
