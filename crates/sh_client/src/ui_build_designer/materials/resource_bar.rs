use sh_assets::i18n as lang;
use super::*;

//每件材料可铺的格数由资源定义提供，余料已经按格记录。
pub(super) fn capacity(stock: &MaterialStock, mat: BuildMaterial, stacks: u32) -> u64 {
    let i = mat.slot();
    u64::from(stock.units[i]) * u64::from(stacks) + u64::from(stock.salvage[i])
}

//展示可领取的材料总量，保留整件和余料的来源。
pub(super) fn stock_text(stock: &MaterialStock, mat: BuildMaterial, stacks: u32) -> String {
    let i = mat.slot();
    lang::trf("ui.build_designer.accessible_items_rest_blocks_total", &[format_args!("{}", stock.units[i]),
                format_args!("{}", stock.salvage[i]),
                format_args!("{}", capacity(stock, mat, stacks))])
}

//紧凑侧栏只放原料图标，展开后并列显示名称与可铺格数。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, stock: &MaterialStock,
                   bar: Rect, expanded: bool, tab: Tab, sampled: Option<BuildMaterial>,
                   filter: BuildMaterial, current: BuildMaterial, can_locate: bool,
                   results: Option<&palette::Matches>) -> Option<BuildMaterial> {
    let mut picked = None;
    if expanded { ui.painter().vline(bar.right() + 6.0, bar.y_range(), (1.0, PAPER_BORDER)); }
    skin::region(ui, bar, |ui| {
        let (row_h, row_step) = if expanded { (44.0, 48.0) } else { (SWATCH, STEP) };
        let materials: Vec<_> = resources(assets, tab, sampled).collect();
        let height = row_h + materials.len().saturating_sub(1) as f32 * row_step;
        let mut scroll = egui::ScrollArea::vertical().id_salt(("material_sources", tab))
            .max_height(bar.height()).auto_shrink([false, false]);
        if !expanded {
            scroll = scroll.scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        }
        scroll.show(ui, |ui| {
            ui.set_min_height(height);
            let bar_w = ui.available_width();
            let origin = ui.min_rect().min;
            for (row, material) in materials.into_iter().enumerate() {
                let rule = assets.resources.building_resource(material);
                let is_browsing = filter == material;
                let is_current = can_locate && current == material;
                let status = match (is_current, is_browsing) {
                    (true, true) => lang::tr("ui.build_designer.current_use_browsing"),
                    (true, false) => lang::tr("ui.build_designer.current_use"),
                    (false, true) => lang::tr("ui.build_designer.browsing"),
                    (false, false) => "",
                };
                let tip = lang::trf("ui.build_designer.each_them_built_blocks_2", &[format_args!("{}", rule.name),
                    format_args!("{}", status),
                    format_args!("{}", rule.stacks),
                    format_args!("{}", stock_text(stock, material, rule.stacks))]);
                let row_rect = Rect::from_min_size(origin + vec2(0.0, row as f32 * row_step), vec2(bar_w, row_h));
                let response = ui.interact(row_rect, ui.id().with(("resource", material)), Sense::click());
                let rect = if expanded { Rect::from_min_size(row_rect.min + vec2(4.0, 4.0), Vec2::splat(SWATCH)) } else { row_rect };
                if expanded {
                    if is_browsing { ui.painter().rect_filled(row_rect, 2.0, Color32::from_rgb(36, 72, 98)); }
                    let stroke = if is_browsing { Some((1.5, Color32::WHITE)) } else if is_current { Some((1.0, PAPER_GOLD)) } else if response.hovered() { Some((1.0, PAPER_BORDER)) } else { None };
                    if let Some(stroke) = stroke { ui.painter().rect_stroke(row_rect, 2.0, stroke, egui::StrokeKind::Inside); }
                    let color = if is_browsing || response.hovered() { Color32::WHITE } else if is_current { PAPER_GOLD } else { Color32::from_rgb(195, 215, 226) };
                    let text = Rect::from_min_max(row_rect.min + vec2(SWATCH + 12.0, 0.0), row_rect.max - vec2(4.0, 0.0));
                    let mid = text.top() + 23.0;
                    super::super::list_text(ui, text.with_max_y(mid), &rule.name, 15.0, color);
                    let info = if let Some(found) = results {
                        lang::trf("ui.build_designer.match_plant", &[format_args!("{}", found.rows(material).len())])
                    } else {
                        lang::trf("ui.build_designer.buildable_blocks", &[format_args!("{}", capacity(stock, material, rule.stacks))])
                    };
                    super::super::list_text(ui, text.with_min_y(mid), &info, 12.0, color);
                }
                let icon = if response.hovered() { &rule.builder_icon_hover } else { &rule.builder_icon };
                skin::picture(ui, tex, assets, icon, rect);
                if is_browsing { skin::picture(ui, tex, assets, SELECT, rect); }
                if is_current {
                    //用金色角标区分当前使用的建材，跨建材浏览时补画金框避免与浏览选中框混淆。
                    if !is_browsing {
                        ui.painter().rect_stroke(rect.shrink(1.0), 2.0, (2.0, PAPER_GOLD), egui::StrokeKind::Inside);
                    }
                    let badge = rect.right_top() + vec2(-6.0, 6.0);
                    ui.painter().circle_filled(badge, 4.0, PAPER_GOLD);
                    ui.painter().circle_stroke(badge, 4.0, (1.0, Color32::from_rgb(30, 45, 55)));
                }
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                    picked = Some(material);
                }
            }
        });
    });
    picked
}
