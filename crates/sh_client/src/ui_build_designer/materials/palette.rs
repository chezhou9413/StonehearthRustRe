use sh_assets::i18n as lang;
use super::*;
use crate::ui_build_designer::{card_clicked, list_text};
use crate::ui_build_templates::{ICON_SEARCH, paper_search};

//名称和画刷标识允许组合检索，色号也支持没有井号的写法。
fn matches(brush: &BrushDef, query: &str) -> bool {
    let name = brush.display_name.to_lowercase();
    let key = brush.uri.to_lowercase();
    let hex = brush.color_srgb.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"));
    query.split_whitespace().all(|word| name.contains(word) || key.contains(word)
        || hex.as_ref().is_some_and(|color| color.contains(word)))
}

//只保留最近一次检索的索引，切换原料时直接显示同一批结果。
pub(super) struct Matches {
    id: egui::Id,
    rows: Vec<Vec<usize>>,
}

impl Matches {
    //吸管补色只在所属原料的第一格出现，其余画刷沿用各自的色板顺序。
    fn find(ui: &Ui, assets: &AssetDatabase, tab: Tab, current: BuildMaterial,
            sample: Option<&BrushDef>, text: &str) -> std::sync::Arc<Self> {
        let id = egui::Id::new((text, tab, current, sample.map(|b| (&b.uri, b.color_srgb))));
        let key = egui::Id::new("building_brush_matches");
        if let Some(previous) = ui.data(|d| d.get_temp::<std::sync::Arc<Self>>(key))
            && previous.id == id { return previous; }
        let rows = assets.brushes.materials().map(|mat| {
            let extra = sample.filter(|_| current == mat);
            extra.into_iter().chain(assets.brushes.palette(tab.kind(), mat)).enumerate()
                .filter_map(|(i, brush)| matches(brush, text).then_some(i)).collect()
        }).collect();
        let results = std::sync::Arc::new(Self { id, rows });
        ui.data_mut(|d| d.insert_temp(key, results.clone()));
        results
    }

    //返回对应原料的匹配格下标。
    pub(super) fn rows(&self, material: BuildMaterial) -> &[usize] {
        &self.rows[material.slot()]
    }
}

//放大视图的检索框独占一行，左侧原料按钮保持原位。空搜索直接沿用原始索引。
pub(super) fn search(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, palette: &mut Rect,
                     query: &mut String, locate: bool, tab: Tab, current: BuildMaterial,
                     sample: Option<&BrushDef>, filter: BuildMaterial)
                     -> (Option<std::sync::Arc<Matches>>, Option<super::search::results::Step>) {
    if locate {
        query.clear();
        egui::TextEdit::store_state(ui.ctx(), crate::ui_build_designer::search::id(BuildDrawer::Materials), Default::default());
    }
    let header = palette.with_max_y(palette.top() + 28.0);
    let field = header.with_max_x(header.right() - 76.0);
    *palette = palette.with_min_y(header.bottom() + 8.0);
    let (_, step) = paper_search(ui, tex, assets, field, query, lang::tr("ui.build_designer.draw_name_colour_number"), ICON_SEARCH, BuildDrawer::Materials);
    let text = query.trim().to_lowercase();
    let result = (!text.is_empty()).then(|| Matches::find(ui, assets, tab, current, sample, &text));
    let total = assets.brushes.palette(tab.kind(), filter).len() + usize::from(current == filter && sample.is_some());
    let shown = result.as_ref().map_or(total, |hits| hits.rows(filter).len());
    let count = header.with_min_x(field.right() + 8.0);
    list_text(ui, count, &format!("{shown} / {total}"), 13.0, Color32::WHITE);
    (result, step)
}

//色块、底图和文字共用点击区，悬停时可读出纯色的完整色号。
pub(super) fn card(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, stock: &MaterialStock,
                   tab: Tab, filter: BuildMaterial, b: &BrushDef, (card, icon, label): (Rect, Rect, Option<Rect>),
                   selected: bool, scrolled: bool) -> bool {
    let response = ui.interact(card, ui.id().with((tab, filter, &b.uri)), Sense::click());
    if let Some(text) = label {
        let fill = if selected { crate::ui_build_templates::PAPER_ACTIVE }
            else if response.hovered() { PAPER_DARK_BORDER } else { PAPER_DARK };
        ui.painter().rect_filled(card, 2.0, fill);
        let color = if selected { PAPER_GOLD } else { Color32::WHITE };
        skin::fitted_caption(ui, text, Align2::CENTER_CENTER, &b.display_name, 14.0, 12.0, color);
    }
    if let Some(path) = b.icon_path.as_deref() {
        skin::picture(ui, tex, assets, path, icon);
    } else if let Some([r, g, blue]) = b.color_srgb {
        ui.painter().rect_filled(icon, 1.0, Color32::from_rgb(r, g, blue));
        skin::picture(ui, tex, assets, COLOR_BORDER, icon);
    }
    if selected {
        skin::picture(ui, tex, assets, SELECT, icon);
    } else if response.hovered() {
        ui.painter().rect_stroke(card, 1.0, (1.5, PAPER_BORDER), egui::StrokeKind::Inside);
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui(|ui| {
        ui.strong(&b.display_name);
        if let Some([r, g, blue]) = b.color_srgb {
            ui.label(format!("#{r:02X}{g:02X}{blue:02X}"));
        }
        let rule = assets.resources.building_resource(filter);
        ui.label(lang::trf("ui.build_designer.each_them_built_blocks", &[format_args!("{}", rule.name), format_args!("{}", rule.stacks)]));
        ui.label(resource_bar::stock_text(stock, filter, rule.stacks));
        if selected { ui.weak(lang::tr("ui.build_designer.current_selection")); }
    });
    card_clicked(&response, scrolled)
}
