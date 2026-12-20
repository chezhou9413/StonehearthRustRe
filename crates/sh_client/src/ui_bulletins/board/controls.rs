use super::*;

//带重置能力的纵向滚动区，切换公告时强制回到顶部。
pub(in crate::ui_bulletins) fn scrolling_box(
    ui: &mut Ui, rect: Rect, id_salt: impl std::hash::Hash, reset: bool, add_contents: impl FnOnce(&mut Ui),
) {
    let mut child = ui.new_child(UiBuilder::new().id_salt(("box", &id_salt)).max_rect(rect));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let mut area = egui::ScrollArea::vertical()
        .id_salt(("scroll", id_salt))
        .max_height(rect.height())
        .auto_shrink([false, false]);
    if reset {
        area = area.vertical_scroll_offset(0.0);
    }
    area.show(&mut child, |ui| {
        ui.set_max_width((rect.width() - 22.0).max(40.0));
        add_contents(ui);
    });
}

//构造多行选项文本排版，用于测高与按钮内绘制。
fn choice_layout(ctx: &Context, label: &str, width: f32, color: Color32) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = (width - 24.0).max(40.0);
    job.append(label, 0.0, TextFormat {
        font_id: control_font(15.0),
        line_height: Some(20.0),
        color,
        ..Default::default()
    });
    ctx.fonts(|f| f.layout_job(job))
}

//测量选项按钮在给定宽度下的安全高度，长文案自动换行避免截断。
pub(in crate::ui_bulletins) fn measure_choice_height(ctx: &Context, label: &str, width: f32) -> f32 {
    let single = ctx.fonts(|f| f.layout_no_wrap(label.to_owned(), control_font(14.5), Color32::BLACK)).size().x;
    if single <= (width - 20.0).max(20.0) {
        return 48.0;
    }
    let galley = choice_layout(ctx, label, width, Color32::BLACK);
    (galley.size().y + 20.0).max(48.0)
}

//绘制可自动换行的皮肤按钮，短文案沿用单行按钮，长文案换行显示不裁字。
pub(in crate::ui_bulletins) fn choice_button(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase,
    label: &str, width: f32, height: f32, selected: bool,
) -> egui::Response {
    if height <= 48.5 {
        let single = ui.painter().layout_no_wrap(label.to_owned(), control_font(14.5), Color32::BLACK).size().x;
        if single <= (width - 20.0).max(20.0) {
            return skin_button(ui, tex, assets, label, vec2(width, height), selected);
        }
    }
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let response = if ui.is_enabled() { response.on_hover_cursor(CursorIcon::PointingHand) } else { response };
    if ui.is_rect_visible(rect) {
        let (file, stroke) = if selected {
            ("button_gold", Color32::from_rgb(239, 215, 100))
        } else {
            ("button", Color32::from_rgb(157, 168, 176))
        };
        let path = format!("stonehearth/ui/root/css/images/gui/{file}.png");
        let tint = if ui.is_enabled() { Color32::WHITE } else { Color32::from_rgba_unmultiplied(150, 150, 150, 180) };
        if let Some(texture) = tex.get_or_load_icon(ui.ctx(), assets, &path) {
            border_image(ui.painter(), rect, &texture, BUTTON_BORDER, BUTTON_BORDER, 10.0, tint);
            let hover = ui.ctx().animate_bool_with_time(
                response.id.with("brightness"),
                response.hovered() && ui.is_enabled(),
                0.35,
            );
            if hover > 0.0
                && let Some(bright) = tex.bright_icon(ui.ctx(), assets, &path)
            {
                border_image(
                    ui.painter(), rect, &bright, BUTTON_BORDER, BUTTON_BORDER, 10.0,
                    Color32::from_white_alpha((hover * 255.0) as u8),
                );
            }
        }
        let fg = if ui.is_enabled() { Color32::BLACK } else { Color32::from_gray(96) };
        let galley = choice_layout(ui.ctx(), label, width, fg);
        let clip = rect.shrink2(vec2(10.0, 5.0)).intersect(ui.clip_rect());
        let painter = ui.painter().with_clip_rect(clip);
        let origin = pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5 - 1.0,
        );
        painter.add(egui::Shape::galley_with_override_text_color(origin + vec2(0.0, 1.0), galley.clone(), stroke));
        painter.galley(origin, galley, fg);
    }
    response
}

//显示单条随信赠礼，统一金币与物品图标并支持长名称换行。
pub(in crate::ui_bulletins) fn gift_row(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    (uri, count, quality): &sh_sim::treasure::Gift, color: Color32,
) {
    let ctx = ui.ctx().clone();
    ui.horizontal(|ui| {
        let gold;
        let name = if uri == &assets.vanilla.treasure.currency {
            if let Some(icon) = tex.get_or_load_icon(&ctx, assets, GOLD_ICON) {
                ui_icon_contain(ui, &icon, Vec2::splat(30.0));
            } else {
                ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            }
            gold = t("stonehearth.entities.loot.gold.label");
            gold.as_str()
        } else if let Some(id) = world.resources.find(uri) {
            let icon = tex.resource_icon(&ctx, assets, id);
            ui_icon_contain(ui, &icon, Vec2::splat(30.0));
            world.resources.get(id).display_name.as_str()
        } else {
            ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            uri.as_str()
        };
        let label = if *quality == sh_sim::storage::ItemQuality::Normal { format!("{name} × {count}") }
            else { format!("{name}（{}）× {count}", quality.label()) };
        ui.add(egui::Label::new(RichText::new(label).size(15.0).color(color)).wrap());
    });
}
