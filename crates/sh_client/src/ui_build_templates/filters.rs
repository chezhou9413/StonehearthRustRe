use sh_assets::i18n as lang;
use super::{paper_btn, skin};
use egui::{Rect, Vec2};

//绘制建造模板面板的派系、建材、配件与未解锁筛选行
pub(super) fn draw(
    ui: &mut egui::Ui,
    filters: egui::Rect,
    state: &mut crate::ui::UiState,
    actions: &mut crate::ui::UiActions,
) {
    //派系按钮保持原位，隐藏解锁筛选时把空位平分给两个库存筛选。
    let wide = filters.width() >= 480.0;
    let labels = if wide { [lang::tr("ui.build_templates.city_template"), lang::tr("ui.build_templates.custom"), lang::tr("ui.build_templates.all_factions")] } else { [lang::tr("ui.build_templates.city"), lang::tr("ui.build_templates.custom"), lang::tr("ui.build_templates.whole_faction")] };
    let mut widths = if wide { [74.0, 66.0, 74.0, 66.0, 66.0, 96.0] } else { [48.0, 60.0, 60.0, 60.0, 60.0, 72.0] };
    let gap = if wide { 6.0 } else { 4.0 };
    let local = state.template_kingdom_filter == 0;
    if !local {
        widths[3] += (widths[5] + gap) * 0.5;
        widths[4] = widths[3];
    }
    let mut x = filters.left();
    let mut slot = |i: usize| {
        let rect = Rect::from_min_size(egui::pos2(x, filters.top()), Vec2::new(widths[i], filters.height()));
        x += widths[i] + gap;
        rect
    };
    let kingdom_tips = [
        lang::tr("ui.build_templates.show_current_faction_presets_custom"),
        lang::tr("ui.build_templates.show_saved_custom_templates_only"),
        lang::tr("ui.build_templates.browse_preset_templates_unlock_conditions"),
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
        lang::tr("ui.build_templates.building_materials"),
        lang::tr("ui.build_templates.templates_showing_only_existing_building"),
        &mut state.custom_build.template_materials_ready,
        actions,
    );

    let fixtures_rect = slot(4);
    draw_toggle(
        ui,
        fixtures_rect,
        lang::tr("ui.build_templates.compensatory_foot"),
        lang::tr("ui.build_templates.show_only_existing_templates_adequate"),
        &mut state.custom_build.template_fixtures_ready,
        actions,
    );

    if local {
        let locked_rect = slot(5);
        skin::region(ui, locked_rect, |ui| {
            let show_l = state.custom_build.show_locked_templates;
            let label = if wide {
                if show_l {
                    lang::tr("ui.build_templates.hide_un_unlocked")
                } else {
                    lang::tr("ui.build_templates.show_unlocked")
                }
            } else {
                lang::tr("ui.build_templates.contain_un_unlocked")
            };
            let tip = if show_l {
                lang::tr("ui.build_templates.hide_templates_do_yet_exist")
            } else {
                lang::tr("ui.build_templates.templates_show_occupational_municipal_grades")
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
