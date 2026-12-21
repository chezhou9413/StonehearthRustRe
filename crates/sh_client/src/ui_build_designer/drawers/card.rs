use sh_assets::i18n as lang;
use super::*;

//点击跟随实物与有效品质，补货换位不串选，普通库存与可制作切换不丢点击。
pub(super) fn draw(ui: &mut Ui, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, state: &mut UiState,
                tool: &mut ToolMode, actions: &mut UiActions, tab: u8,
                choice: catalog::Choice, r: Rect, sel: bool, scrolled: bool, confirm: bool) {
    let catalog::Choice { item, quality, quantity, available } = choice;
    //以本帧已排好的卡片宽度为准，选中后同一行的其他卡片仍按原布局绘制。
    let expanded = r.width() > ICON_SIZE + 1.0;
    let icon = Rect::from_min_size(r.min, Vec2::splat(ICON_SIZE));
    let resp = ui.interact(r, ui.id().with(("fixture", &item.uri, quality.filter(|&q| q > 1))), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 0.0, PAPER_DARK_BORDER);
    } else if expanded {
        ui.painter().rect_filled(r, 1.0, if sel { Color32::from_white_alpha(24) } else { Color32::from_black_alpha(45) });
    }
    if let Some(p) = item.icon_path.as_deref()
        && let Some(ic) = tex.get_or_load_icon(ctx, assets, p) {
        skin::icon(ui, &ic, icon, Color32::WHITE);
    } else {
        //无图标时直接绘制缩略名，避免子标签拦截整卡悬停与点击。
        skin::fitted_caption(ui, icon.shrink(3.0), Align2::CENTER_CENTER, &item.display_name, 12.0, 10.0, Color32::WHITE);
    }
    let tip = if let Some(q) = quality {
        let grade = sh_sim::storage::ItemQuality::from_u8(q);
        let badge = Rect::from_min_size(r.min + vec2(2.0, 2.0), Vec2::splat(18.0));
        crate::ui_hud::item::badge(ui, tex, assets, badge, grade);
        let usage = if q == 1 { lang::tr("ui.build_designer.general_demand_prioritizes_common_finished") }
            else { lang::tr("ui.build_designer.quality_must_received_installation") };
        format!("{} · {} ×{quantity}\n{usage}", item.display_name, grade.label())
    } else { lang::trf("ui.build_designer.any_quality_may_produced_city", &[format_args!("{}", item.display_name)]) };
    //紧凑格保留实物数量。当草图或在建工地已分走部分库存时才替换成余量。
    let adjusted = !state.dev_god_mode && available.spare != quantity;
    let occupied = !state.dev_god_mode && available.displaced();
    let depleted = !state.dev_god_mode && quantity > 0 && available.spare == 0;
    if !expanded && (quantity > 0 || !state.dev_god_mode) {
        let (label, color) = if occupied {
            (lang::tr("ui.build_designer.occupation").to_owned(), PAPER_GOLD)
        } else if depleted {
            (lang::tr("ui.build_designer.need_completed_2").to_owned(), Color32::LIGHT_RED)
        } else if adjusted {
            (lang::trf("ui.build_designer.yu_2", &[format_args!("{}", available.spare)]), Color32::LIGHT_GREEN)
        } else if quality.is_none() {
            (lang::tr("ui.build_designer.available").to_owned(), Color32::from_rgb(185, 212, 223))
        } else {
            (format!("×{quantity}"), PAPER_GOLD)
        };
        let w = ui.painter().layout_no_wrap(label.clone(), egui::FontId::proportional(12.0), color).size().x;
        let end = icon.max - vec2(2.0, 2.0);
        let count = Rect::from_min_max(end - vec2((w + 6.0).min(51.0), 17.0), end);
        ui.painter().rect_filled(count, 1.0, Color32::from_black_alpha(200));
        skin::fitted_caption(ui, count, Align2::CENTER_CENTER, &label, 12.0, 9.0, color);
    }
    if expanded {
        let w = (r.width() - ICON_SIZE - 11.0).max(0.0);
        let grade = quality.map(|q| sh_sim::storage::ItemQuality::from_u8(q).label()).unwrap_or(lang::tr("ui.build_designer.unlimited"));
        let (meta, color) = if occupied {
            (lang::trf("ui.build_designer.occupied", &[format_args!("{grade}")]), PAPER_GOLD)
        } else if depleted {
            (lang::trf("ui.build_designer.need_completed", &[format_args!("{grade}")]), Color32::LIGHT_RED)
        } else if adjusted {
            (lang::trf("ui.build_designer.yu", &[format_args!("{grade}"), format_args!("{}", available.spare)]), Color32::LIGHT_GREEN)
        } else if quality.is_some() {
            (format!("{grade} ×{quantity}"), PAPER_GOLD)
        } else {
            (lang::tr("ui.build_designer.craftable").to_owned(), Color32::from_white_alpha(190))
        };
        super::super::list_text(ui, Rect::from_min_size(r.min + vec2(ICON_SIZE + 6.0, 5.0), vec2(w, 23.0)), &item.display_name, 13.0, Color32::WHITE);
        super::super::list_text(ui, Rect::from_min_size(r.min + vec2(ICON_SIZE + 6.0, 28.0), vec2(w, 22.0)), &meta, 12.0, color);
    }
    if sel {
        skin::picture(ui, tex, assets, "stonehearth/ui/root/css/images/input/paper/select.png", icon);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui(|ui| {
        ui.label(&tip);
        if !state.dev_god_mode { available.tip(ui, quality); }
    });
    if confirm || super::super::card_clicked(&resp, scrolled) {
        ui.memory_mut(|m| m.stop_text_input());
        actions.clicked_ui = true;
        state.custom_build.close_drawer(BuildDrawer::Materials);
        if expanded {
            //选中后让已经打开的配件栏跟随所选分类，保持它在侧栏中的位置。
            if let Some(page) = state.custom_build.drawers.iter_mut().find(|p| matches!(p, BuildDrawer::Fixtures(_))) {
                *page = BuildDrawer::Fixtures(tab);
            }
            state.custom_build.expanded_drawer = None;
        }
        actions.clear_selection = true;
        if tab <= 1 {
            pick_portal(state, tab, item, quality);
            *tool = ToolMode::BuildPortal;
        } else {
            state.active_draft.fixture_quality = quality;
            state.active_draft.feedback = Some(lang::trf("ui.build_designer.selected", &[format_args!("{}", item.display_name)]));
            state.selected_furniture_uri = Some(item.uri.clone());
            *tool = ToolMode::BuildFixture;
        }
        actions.sfx.push(crate::audio::SfxKind::BuildButton);
    }
}
