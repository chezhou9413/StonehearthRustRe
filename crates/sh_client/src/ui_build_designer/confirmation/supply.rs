use sh_assets::i18n as lang;
use crate::ui_workshop::plan::{Action, Preview};

const HEADER_HEIGHT: f32 = 52.0;

//绘制建筑工地完整备料模态窗并处理范围切换与提交动作。
pub(super) fn draw(
    ctx: &egui::Context,
    world: &sh_sim::GameWorld,
    owner: u8,
    state: &mut crate::ui::UiState,
    tool: &mut crate::ui::ToolMode,
    actions: &mut crate::ui::UiActions,
    mut preview: Box<Preview>,
) {
    actions.clicked_ui = true;
    let size = egui::vec2(600.0, 680.0);
    let sh_sim::CraftRequest::Build { site_id, town } = preview.request else {
        unreachable!("{}", lang::tr("ui.build_designer.site_preview_received_only_requests"));
    };
    let mut action = Action::None;
    let closed = crate::ui_game_skin::fitted_modal(
        ctx,
        "construction_supply_plan",
        size,
        |ui, rect| {
            let header = rect.with_max_y(rect.top() + HEADER_HEIGHT);
            let body = rect.with_min_y(header.bottom());
            if let Some(next) = draw_scope_bar(ui, header, town) {
                *preview = Preview::new(world, owner, sh_sim::CraftRequest::Build { site_id, town: next });
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
            }

            action = preview.draw(ui, body, world, owner);
        },
    );

    if closed || action == Action::Back {
        actions.closed_menu = true;
        return;
    }
    if action == Action::Submit {
        (*preview).submit(actions);
        state.custom_build.notice = Some((ctx.input(|i| i.time) + 3.0, lang::tr("ui.build_designer.project_site_readiness_request_submitted").to_owned()));
        return;
    }
    if action == Action::Refresh {
        *preview = Preview::new(world, owner, preview.request.clone());
        actions.sfx.push(crate::audio::SfxKind::BuildButton);
    }
    if let Action::Locate(row) = action && let Some(source) = preview.locate(world, owner, row) {
        state.focus_ingredient(world, source, tool, actions);
        return;
    }
    state.build_confirmation = Some(super::BuildConfirmation::Supply(preview));
}

//绘制顶部备料范围切换栏并返回切换后的全城合并状态。
fn draw_scope_bar(ui: &mut egui::Ui, rect: egui::Rect, town: bool) -> Option<bool> {
    ui.painter().rect_filled(rect, 0.0, crate::ui_build_templates::PAPER_DARK);
    let pad_x = 10.0;
    let pad_top = 6.0;
    let gap = 8.0;
    let btn_h = 24.0;
    let btn_w = ((rect.width() - pad_x * 2.0 - gap) * 0.5).max(1.0);
    let site_rect = egui::Rect::from_min_size(
        egui::pos2(rect.min.x + pad_x, rect.min.y + pad_top),
        egui::vec2(btn_w, btn_h),
    );
    let town_rect = egui::Rect::from_min_size(
        egui::pos2(site_rect.max.x + gap, site_rect.min.y),
        egui::vec2(btn_w, btn_h),
    );

    let mut switched = None;
    crate::ui_hud::skin::region(ui, site_rect, |ui| {
        if crate::ui_build_templates::paper_btn(ui, lang::tr("ui.build_designer.current_site"), !town, site_rect.size()).clicked()
            && town
        {
            switched = Some(false);
        }
    });
    crate::ui_hud::skin::region(ui, town_rect, |ui| {
        if crate::ui_build_templates::paper_btn(ui, lang::tr("ui.build_designer.city_under_construction"), town, town_rect.size()).clicked()
            && !town
        {
            switched = Some(true);
        }
    });

    let hint_pos = egui::pos2(rect.min.x + pad_x, rect.min.y + pad_top + btn_h + 11.0);
    ui.painter()
        .with_clip_rect(rect.intersect(ui.clip_rect()))
        .text(
            hint_pos,
            egui::Align2::LEFT_CENTER,
            lang::tr("ui.build_designer.keep_current_site_while_merging"),
            crate::ui_game_skin::control_font(13.0),
            egui::Color32::from_rgb(192, 213, 224),
        );

    switched
}
