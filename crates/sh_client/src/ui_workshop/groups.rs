use super::{RecipeView, SfxKind, UiActions, WorkshopPage, hover_sound, orders, skin, skin_tab};
use crate::ui::CraftQueueOp;
use crate::ui_assets::UiTextures;
use egui::{Align2, Color32, Rect, Sense, Ui, UiBuilder, vec2};
use sh_assets::{AssetDatabase, i18n as lang};
use sh_sim::CraftOrder;

//派工和界面按主单模式分列，列内沿用原有排序。
pub(super) fn split<'a>(orders: &[&'a CraftOrder]) -> [Vec<&'a CraftOrder>; 2] {
    let mut groups = [Vec::new(), Vec::new()];
    for &order in orders { groups[order.mode.is_maintain() as usize].push(order); }
    groups
}

//窄列和订单页使用相同的分类名称。
fn title(maintain: bool) -> &'static str {
    lang::tr(if maintain { "ui.workshop.maintain_group" } else { "ui.workshop.make_group" })
}

//详情页在当前分类内拖动或置顶，不改变另一列的次序。
pub(super) fn tabs(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, list: &mut Rect,
                   groups: &[Vec<&CraftOrder>; 2], page: &mut WorkshopPage, actions: &mut UiActions) {
    skin::region(ui, Rect::from_min_size(list.min, vec2(list.width(), 44.0)), |ui| {
        ui.horizontal(|ui| {
            for maintain in [false, true] {
                let name = format!("{} ({})", title(maintain), groups[maintain as usize].len());
                let tab = skin_tab(ui, tex, assets, &name, vec2(185.0, 42.0), page.list_maintain == maintain);
                hover_sound(&tab, actions);
                if tab.clicked() {
                    page.list_maintain = maintain;
                    page.cancel_sorting();
                    actions.sfx.push(SfxKind::WorkshopHighlight);
                }
            }
        });
    });
    list.min.y += 46.0;
}

//两个开关分别控制整列，绿色箭头表示可接单，暂停时显示双竖线。
pub(super) fn columns(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, strip: Rect,
                      view: &RecipeView<'_>, groups: &[Vec<&CraftOrder>; 2], page: &mut WorkshopPage,
                      focus: bool, actions: &mut UiActions) {
    let queue = &view.world.workshops[view.job.index()];
    for maintain in [true, false] {
        let mut column = ui.new_child(UiBuilder::new().id_salt(("queue_group", view.job, maintain)));
        let rect = if maintain { strip } else { strip.translate(vec2(76.0, 0.0)) };
        let button = Rect::from_min_size(rect.min - vec2(0.0, 128.0), vec2(70.0, 99.0));
        let paused = queue.paused_groups[maintain as usize].contains(&view.owner);
        let response = column.interact(button, column.id().with("switch"), Sense::click());
        hover_sound(&response, actions);
        let sprite = if paused { "sign_yellow" } else { "sign_green" };
        skin::picture(&column, tex, assets, &format!("stonehearth/ui/game/show_workshop/images/{sprite}.png"), button);
        let ink = if response.hovered() { Color32::GOLD } else { Color32::WHITE };
        let status = Rect::from_center_size(button.center() + vec2(0.0, 6.0), vec2(48.0, 28.0));
        skin::caption(&column, status, Align2::CENTER_CENTER, if paused { "Ⅱ" } else { "▼" }, 24.0, ink);
        let text = Rect::from_min_size(button.left_bottom() - vec2(0.0, 30.0), vec2(70.0, 22.0));
        skin::fitted_caption(&column, text, Align2::CENTER_CENTER, title(maintain), 15.0, 11.0, ink);
        if response.on_hover_ui(|ui| {
            let action = if paused { "ui.workshop.resume" } else { "ui.workshop.pause" };
            ui.strong(format!("{} · {}", title(maintain), lang::tr(action)));
            ui.label(lang::tr("ui.workshop.group_priority"));
            if queue.paused(view.owner) { ui.colored_label(Color32::GOLD, lang::tr("ui.workshop.restore_production_queue")); }
        }).clicked() {
            let op = CraftQueueOp::SetGroupPaused { maintain, paused: !paused };
            actions.craft_queue_action = Some((view.job, op));
            actions.sfx.push(if paused { SfxKind::WorkshopResume } else { SfxKind::WorkshopPause });
        }
        let rows = &groups[maintain as usize];
        orders::sidebar(&mut column, tex, assets, rect, view, rows, page, focus, actions);
    }
}
