use sh_assets::i18n as lang;
use super::{drawers, layout, materials, skin, paper_btn, BuildDrawer, ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_build_templates::{MaterialStock, PAPER_BLUE, PAPER_DARK};
use crate::ui_game_skin::{fitted_modal, tools::ToolIcon};
use egui::{Context, Rect, Ui, vec2};
use sh_assets::AssetDatabase;
use sh_sim::GameWorld;

//切换清单只影响放大视图。材质页始终跟随当前可用的绘图工具。
fn navigation(ui: &mut Ui, tex: &UiTextures, rect: Rect, drawer: BuildDrawer, state: &mut UiState, actions: &mut UiActions) -> bool {
    use BuildDrawer::*;
    let tabs = [
        (Templates, lang::tr("ui.build_designer.template")), (Fixtures(2), lang::tr("ui.build_designer.furniture")), (Fixtures(3), lang::tr("ui.build_designer.decorations")),
        (Fixtures(0), lang::tr("ui.build_designer.doors")), (Fixtures(1), lang::tr("ui.build_designer.windows")), (Materials, lang::tr("ui.build_designer.materials")),
    ];
    let back = rect.with_min_x(rect.right() - 92.0);
    let width = ((back.left() - rect.left() - 10.0) / tabs.len() as f32).min(89.0);
    let hint = rect.with_min_x(rect.left() + tabs.len() as f32 * width + 6.0).with_max_x(back.left() - 6.0);
    if hint.width() >= 110.0 {
        let text = if hint.width() >= 264.0 { lang::tr("ui.build_designer.ctrl_f_search_browse_get") } else { lang::tr("ui.build_designer.ctrl_f_search") };
        super::list_text(ui, hint, text, 14.0, egui::Color32::WHITE);
    }
    for (i, (tab, label)) in tabs.into_iter().enumerate() {
        if tab == Materials && !state.custom_build.drawers.contains(&Materials) { continue; }
        let r = Rect::from_min_size(rect.min + vec2(i as f32 * width, 0.0), vec2(width - 4.0, rect.height()));
        skin::region(ui, r, |ui| {
            if paper_btn(ui, label, tab == drawer, r.size()).clicked() && tab != drawer {
                state.custom_build.expanded_drawer = Some(tab);
                if tab == Templates { actions.refresh_saved_templates = true; }
                actions.clicked_ui = true;
                actions.sfx.push(tab.sound());
            }
        });
    }
    let mut close = false;
    skin::region(ui, back, |ui| {
        close = ToolIcon::Back.labeled(ui, tex, lang::tr("ui.build_designer.back"), false, back.size()).on_hover_text(lang::tr("ui.build_designer.return_architect_esc")).clicked();
    });
    close
}

//放大列表用独立画布，保持字形和图标大小，只在屏幕放不下最小面板时整体缩放。
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    owner: u8, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions, drawer: BuildDrawer,
) {
    let screen = ctx.available_rect();
    let size = vec2((screen.width() - 36.0).clamp(480.0, 1020.0), (screen.height() - 48.0).clamp(420.0, 812.0));
    let mut back = false;
    let dismissed = fitted_modal(ctx, "build_expanded_list", size, |ui, canvas| {
        layout::paper_controls(ui);
        layout::paper_frame(ui, canvas, if matches!(drawer, BuildDrawer::Fixtures(_)) { PAPER_DARK } else { PAPER_BLUE });
        let inner = canvas.shrink(10.0);
        let header = inner.with_max_y(inner.top() + 36.0);
        back = navigation(ui, tex, header, drawer, state, actions);
        if back || state.custom_build.expanded_drawer != Some(drawer) { return; }
        let list = inner.with_min_y(header.bottom() + 10.0);
        skin::region(ui, list, |ui| match drawer {
            BuildDrawer::Templates => {
                let stock = MaterialStock::for_town(world, owner);
                crate::ui_build_templates::draw_template_list_panel(ui, ctx, tex, assets, world, owner, state, tool, actions, &stock);
            }
            BuildDrawer::Fixtures(tab) => {
                let supply = world.fixture_supply(owner, None);
                let choices = drawers::FixtureChoices::new(world, owner, state.dev_god_mode, &supply);
                drawers::fixtures(ui, ctx, tex, assets, &choices, state, tool, actions, tab);
            }
            BuildDrawer::Materials => {
                let stock = MaterialStock::for_town(world, owner);
                materials::draw(ui, tex, assets, state, tool, actions, &stock);
            }
            BuildDrawer::Costs => unreachable!("{}", lang::tr("ui.build_designer.price_list_shown_site_details")),
        });
    });
    if (back || dismissed) && state.build_confirmation.is_none() {
        state.custom_build.expanded_drawer = None;
        actions.clicked_ui = true;
        actions.sfx.push(drawer.sound());
    }
}
