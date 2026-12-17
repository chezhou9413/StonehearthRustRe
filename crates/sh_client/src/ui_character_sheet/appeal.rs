use egui::{Align2, Color32, Pos2, Rect, RichText, Sense, Ui, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::{Citizen, survival::Preference};

use crate::{ui_assets::UiTextures, ui_game_skin::control_font, ui_shell_kit::paint_icon_contain};

const IMAGES: &str = "stonehearth/ui/game/character_sheets/citizen_character_sheet/images";
const GOLD: Color32 = Color32::from_rgb(188, 160, 88);

//按原版分组顺序绘制偏好，已发现的物品按实体标识降序排在前面。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, c: &Citizen) {
    ui.label(RichText::new(format!("{}的物品偏好", c.name)).color(GOLD).font(control_font(23.0)));
    ui.add_space(10.0);
    for (group, name, image, color) in [
        (Preference::Love, "挚爱", "love", Color32::from_rgb(239, 146, 189)),
        (Preference::Like, "喜欢", "like", Color32::from_rgb(239, 222, 127)),
        (Preference::Dislike, "厌恶", "dislike", Color32::from_rgb(129, 147, 203)),
    ] {
        let mut items: Vec<_> = c.preferences.group(group).collect();
        items.sort_by(|a, b| b.map(|id| &assets.resources.get(id).uri).cmp(&a.map(|id| &assets.resources.get(id).uri)));
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 68.0), Sense::hover());
        let badge = Rect::from_center_size(row.left_center() + Vec2::new(24.0, 0.0), Vec2::splat(40.0));
        if let Some(icon) = tex.get_or_load_icon(ui.ctx(), assets, &format!("{IMAGES}/item_preference_{image}.png")) {
            paint_icon_contain(ui.painter(), badge, &icon, Color32::WHITE);
        }
        ui.painter().text(row.left_center() + Vec2::new(54.0, 0.0), Align2::LEFT_CENTER, name, control_font(19.0), color);
        for (idx, item) in items.into_iter().enumerate() {
            let rect = Rect::from_min_size(row.min + Vec2::new(130.0 + idx as f32 * 72.0, 0.0), Vec2::splat(68.0));
            let bg = if item.is_some() { "item_background" } else { "item_unknown" };
            if let Some(icon) = tex.get_or_load_icon(ui.ctx(), assets, &format!("{IMAGES}/{bg}.png")) {
                paint_icon_contain(ui.painter(), rect, &icon, Color32::WHITE);
            }
            let tooltip = if let Some(id) = item {
                let def = assets.resources.get(id);
                if let Some(icon) = tex.subject_icon(ui.ctx(), assets, def.icon_path.as_deref().unwrap_or(&def.qb_path)) {
                    paint_icon_contain(ui.painter(), rect.shrink(4.0), &icon, Color32::WHITE);
                }
                format!("{}\n美观值 {:+.1}", def.display_name, def.meta.appeal)
            } else {
                "尚未发现".to_string()
            };
            ui.interact(rect, ui.id().with((image, idx)), Sense::hover()).on_hover_text(tooltip);
        }
    }
    ui.add_space(15.0);
    ui.label(RichText::new("周围环境与当前美观感受").color(GOLD).font(control_font(19.0)));
    appeal_bar(ui, tex, assets, c.last_appeal_score, c.preferences.effective_appeal);
}

//上下箭头分别指向最近一次环境采样和逐步变化的实际感受。数值在显示范围外也保留原值。
fn appeal_bar(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, target: f32, current: f32) {
    let (area, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().min(650.0), 100.0), Sense::hover());
    let bar = area.shrink2(Vec2::new(18.0, 44.0));
    let x = |value: f32| bar.left() + ((value + 12.0) / 30.0).clamp(0.0, 1.0) * bar.width();
    let negative = Color32::from_rgb(81, 101, 144);
    let positive = Color32::from_rgb(189, 162, 93);
    let mut left = bar.left();
    ui.painter().rect_filled(bar.expand(2.0), 0.0, Color32::BLACK);
    for (end, label, color) in [
        (-5.0, "糟透了", negative), (-1.0, "难看", negative), (2.0, "一般", Color32::from_gray(148)),
        (4.0, "悦目", positive), (6.0, "美丽", positive), (10.0, "令人惊叹", positive), (18.0, "叹为观止", positive),
    ] {
        let right = x(end);
        let rect = Rect::from_min_max(Pos2::new(left, bar.top()), Pos2::new(right, bar.bottom()));
        ui.painter().rect_filled(rect.shrink2(Vec2::new(1.0, 0.0)), 0.0, color);
        ui.interact(rect, ui.id().with(label), Sense::hover()).on_hover_text(label);
        left = right;
    }
    for (value, path, dir, hint) in [
        (target, "target", -1.0, "附近摆设的美观值，会随居民移动而变化。"),
        (current, "effective", 1.0, "居民现在的感受，随时间逐渐接近周围环境的美观值。"),
    ] {
        let anchor = Pos2::new(x(value), bar.center().y);
        let marker = Rect::from_center_size(anchor + Vec2::new(0.0, dir * 19.0), Vec2::new(38.0, 19.0));
        if let Some(icon) = tex.get_or_load_icon(ui.ctx(), assets, &format!("{IMAGES}/appeal_arrow_{path}.png")) {
            paint_icon_contain(ui.painter(), marker, &icon, Color32::WHITE);
        }
        ui.painter().text(anchor + Vec2::new(0.0, dir * 39.0), Align2::CENTER_CENTER, format!("{value:.1}"), control_font(15.0), Color32::WHITE);
        ui.interact(marker.expand(4.0), ui.id().with(path), Sense::hover()).on_hover_text(hint);
    }
}
