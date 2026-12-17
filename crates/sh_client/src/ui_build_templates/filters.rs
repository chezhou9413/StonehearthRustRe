use super::{paper_btn, skin};
use egui::{Rect, Vec2};

//绘制建造模板面板的派系、建材、配件与未解锁筛选行
pub(super) fn draw(
    ui: &mut egui::Ui,
    filters: egui::Rect,
    state: &mut crate::ui::UiState,
    actions: &mut crate::ui::UiActions,
) {
    //六个按钮和五个间隔在侧栏中刚好占用 380 点，展开后保留固定槽位。
    let wide = filters.width() >= 480.0;
    let labels = if wide { ["本城模板", "自定义", "全部派系"] } else { ["本城", "自定义", "全派系"] };
    let widths = if wide { [74.0, 66.0, 74.0, 66.0, 66.0, 96.0] } else { [48.0, 60.0, 60.0, 60.0, 60.0, 72.0] };
    let mut x = filters.left();
    let mut slot = |i: usize| {
        let rect = Rect::from_min_size(egui::pos2(x, filters.top()), Vec2::new(widths[i], filters.height()));
        x += widths[i] + if wide { 6.0 } else { 4.0 };
        rect
    };
    let kingdom_tips = [
        "显示当前派系预设与自定义模板",
        "仅显示已保存的自定义模板",
        "浏览全部派系的预设模板与解锁条件",
    ];
    for idx in 0..3 {
        let f_idx = idx as u8;
        let btn_rect = slot(idx);
        skin::region(ui, btn_rect, |ui| {
            if paper_btn(
                ui,
                labels[idx],
                state.template_kingdom_filter == f_idx,
                btn_rect.size(),
            )
            .on_hover_text(kingdom_tips[idx])
            .clicked()
                && state.template_kingdom_filter != f_idx
            {
                state.template_kingdom_filter = f_idx;
                if f_idx != 2 {
                    actions.refresh_saved_templates = true;
                }
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
            }
        });
    }

    let materials_rect = slot(3);
    draw_toggle(
        ui,
        materials_rect,
        "建材足",
        "只显示现有建材及余料能完成结构的模板，配件和在途物资另计",
        &mut state.custom_build.template_materials_ready,
        actions,
    );

    let fixtures_rect = slot(4);
    draw_toggle(
        ui,
        fixtures_rect,
        "配件足",
        "仅显示现有门窗和家具足够的模板，指定品质单独核对，不计订单和在途物资",
        &mut state.custom_build.template_fixtures_ready,
        actions,
    );

    if state.template_kingdom_filter == 0 {
        let locked_rect = slot(5);
        skin::region(ui, locked_rect, |ui| {
            let show_l = state.custom_build.show_locked_templates;
            let label = if wide {
                if show_l {
                    "隐藏未解锁"
                } else {
                    "显示未解锁"
                }
            } else {
                "含未解锁"
            };
            let tip = if show_l {
                "隐藏尚缺职业或城镇等级的模板"
            } else {
                "显示尚缺职业或城镇等级的模板"
            };
            if paper_btn(ui, label, show_l, locked_rect.size())
                .on_hover_text(tip)
                .clicked()
            {
                state.custom_build.show_locked_templates = !show_l;
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
            }
        });
    }
}

//绘制布尔型库存筛选按钮并在切换时触发复选音效
fn draw_toggle(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    tip: &str,
    value: &mut bool,
    actions: &mut crate::ui::UiActions,
) {
    skin::region(ui, rect, |ui| {
        if paper_btn(ui, label, *value, rect.size())
            .on_hover_text(tip)
            .clicked()
        {
            *value = !*value;
            actions.sfx.push(crate::audio::SfxKind::BuildCheckbox);
        }
    });
}
