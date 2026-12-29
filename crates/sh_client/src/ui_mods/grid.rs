use crate::ui_assets::UiTextures;
use crate::ui_hud::item::quality_color;
use egui::{Color32, Id, Response, Sense, Ui, Vec2, Stroke, StrokeKind, Rect, Pos2, Align2, FontId};
use sh_assets::{AssetDatabase, i18n, native::abi::UI_GRID_DROP};
use sh_sim::storage::ItemQuality;

//拖动时仅传递本包的资源标识，不转交实体引用或指针。
struct Drag {
    namespace: String,
    key: String,
}

//网格只接收可见页，图像按资源路径复用图标、模型和地标缓存。
pub(super) fn show(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, ns: &str, id: Id,
    rows: &str, columns: i64) -> Option<(Response, i64)> {
    if !(1..=16).contains(&columns) || rows.len() > 131072 { return None; }
    let columns = columns as usize;
    let mut event = 0;
    let gap = 4.0;
    let side = ((ui.available_width() + gap) / columns as f32 - gap).clamp(12.0, 84.0);
    let response = ui.push_id(id, |ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        egui::Grid::new(id.with("cells")).spacing(Vec2::splat(gap)).min_col_width(side).show(ui, |ui| {
            for (i, line) in rows.lines().enumerate() {
                let mut fields = line.split('\t');
                let key = fields.next()?;
                let icon = fields.next()?;
                let title = fields.next()?;
                let quality = fields.next().unwrap_or("0").parse::<u8>().ok()?;
                let role = fields.next().unwrap_or("");
                if i >= 128 || key.is_empty() || key.len() > 512 || quality > 4
                    || !matches!(role, "" | "drag" | "drop" | "both") || fields.next().is_some() { return None; }
                let drag = matches!(role, "drag" | "both");
                let drop = matches!(role, "drop" | "both");
                let (rect, r) = ui.allocate_exact_size(Vec2::splat(side), if drag { Sense::click_and_drag() } else { Sense::click() });
                let index = (i + 1) as i64;
                if r.clicked() { event = index; }
                if r.secondary_clicked() { event = -index; }
                if drag && r.drag_started() { r.dnd_set_drag_payload(Drag { namespace: ns.into(), key: key.into() }); }
                let target = drop && r.dnd_hover_payload::<Drag>().is_some_and(|d| d.namespace == ns);
                if target && let Some(source) = r.dnd_release_payload::<Drag>() {
                    ui.data_mut(|d| d.insert_temp(id, source.key.clone()));
                    event = UI_GRID_DROP + index;
                }
                if ui.is_rect_visible(rect) {
                    let painter = ui.painter();
                    let tint = if target { Color32::LIGHT_GREEN } else if r.hovered() { Color32::GOLD }
                        else { Color32::from_rgb(82, 103, 114) };
                    painter.rect(rect, 2.0_f32, Color32::from_rgb(32, 45, 53), Stroke::new(2.0_f32, tint), StrokeKind::Inside);
                    let image = if let Some(path) = icon.strip_prefix("landmark:") {
                        tex.landmark_icon(ui.ctx(), assets, path)
                    } else if icon.is_empty() { None } else { tex.subject_icon(ui.ctx(), assets, icon) };
                    if let Some(t) = image {
                        let s = t.size_vec2();
                        let size = s * ((side - 8.0) / s.max_elem());
                        painter.image(t.id(), Rect::from_center_size(rect.center(), size),
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)), Color32::WHITE);
                    } else {
                        let short = i18n::resolve_text(title).chars().take(2).collect::<String>();
                        painter.text(rect.center(), Align2::CENTER_CENTER, short, FontId::proportional((side * 0.36).min(16.0)), Color32::WHITE);
                    }
                    if quality > 0 {
                        let color = quality_color(ItemQuality::from_u8(quality));
                        painter.text(rect.right_bottom() - Vec2::splat(3.), Align2::RIGHT_BOTTOM, quality, FontId::proportional(14.), color);
                    }
                    if r.hovered() { r.on_hover_text(i18n::resolve_text(title)); }
                }
                if (i + 1) % columns == 0 { ui.end_row(); }
            }
            Some(())
        }).inner
    });
    response.inner?;
    Some((response.response, event))
}
