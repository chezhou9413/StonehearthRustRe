use super::*;
use sh_assets::defs::ResourceId;

//物品图标和名字来自当前已启用的物品目录，长名字悬停可读。
fn item(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, row: Rect, id: ResourceId) {
    let resource = assets.resources.get(id);
    let side = row.height().min(46.0);
    let image = Rect::from_center_size(row.left_center() + vec2(side * 0.5, 0.0), Vec2::splat(side - 2.0));
    if let Some(path) = &resource.icon_path && let Some(icon) = tex.get_or_load_icon(ui.ctx(), assets, path) {
        paint_icon_contain(ui.painter(), image, &icon, Color32::WHITE);
    }
    row_label(ui, row.with_min_x(image.right() + 8.0), &resource.display_name);
}

//左页按名称和标识搜索，只有滚动区域内的物品才请求贴图。
pub(super) fn catalog(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, page: Rect,
    draft: &mut Supplies, search: &mut String, rules: EmbarkEditor) {
    skin::region(ui, page, |ui| {
        heading(ui, lang::tr("prepare_carefully.catalog"));
        skin::search(ui, tex, search, lang::tr("prepare_carefully.search"), ui.available_width());
        let query = search.trim().to_lowercase();
        let items: Vec<_> = assets.resources.ids().filter(|&id| {
            if query.is_empty() { return true; }
            let r = assets.resources.get(id);
            r.display_name.to_lowercase().contains(&query) || r.key.to_lowercase().contains(&query)
                || r.uri.to_lowercase().contains(&query)
        }).collect();
        let space = draft.items.values().sum::<u32>() < u32::from(rules.max_items);
        if items.is_empty() {
            ui.colored_label(INK, lang::tr("prepare_carefully.empty"));
        }
        egui::ScrollArea::vertical().id_salt(("supplies", &query)).show_rows(ui, 48.0, items.len(), |ui, rows| {
            for &id in &items[rows] {
                let resource = assets.resources.get(id);
                let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0),
                    if space { Sense::click() } else { Sense::hover() });
                let selected = draft.items.contains_key(&resource.key);
                let bg = if space && response.hovered() { SELECTED } else if selected { Color32::from_white_alpha(100) }
                    else { Color32::from_black_alpha(22) };
                ui.painter().rect_filled(row, 3.0, bg);
                item(ui, tex, assets, row.with_max_x(row.right() - 50.0), id);
                if space {
                    ui.painter().text(row.right_center() - vec2(23.0, 0.0), Align2::CENTER_CENTER,
                        "+", egui::FontId::proportional(26.0), INK);
                }
                if response.on_hover_text(format!("{}\n{}", resource.display_name, resource.uri)).clicked() {
                    *draft.items.entry(resource.key.clone()).or_default() += 1;
                }
            }
        });
    });
}

//右页可以输入数量、删掉整个条目，或从当前王国的预设重新装箱。
pub(super) fn packed(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, page: Rect,
    draft: &mut Supplies, embark: &EmbarkConfig, rules: EmbarkEditor) {
    skin::region(ui, page, |ui| {
        let total: u32 = draft.items.values().sum();
        heading(ui, lang::trf("prepare_carefully.items", &[format_args!("{total}"), format_args!("{}", rules.max_items)]));
        ui.horizontal(|ui| {
            ui.label(RichText::new(lang::tr("ui.multiplayer.gold_2")).size(17.0).color(INK));
            ui.add_sized([100.0, 32.0], egui::DragValue::new(&mut draft.gold).range(0..=rules.max_gold));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if skin_button_variant(ui, tex, assets, lang::tr("prepare_carefully.restore"),
                    vec2(166.0, 36.0), SkinButtonStyle::Metal).clicked() {
                    let packs = assets.vanilla.loadouts(embark.kingdom as u8, embark.kingdom_profile);
                    let pack = packs.iter().find(|p| p.key == embark.loadout_key).unwrap();
                    *draft = Supplies::from_pack(pack, &assets.resources);
                }
            });
        });
        ui.add_space(5.0);
        let mut remove = None;
        let remaining = u32::from(rules.max_items).saturating_sub(draft.items.values().sum());
        egui::ScrollArea::vertical().id_salt("packed").show_rows(ui, 48.0, draft.items.len(), |ui, rows| {
            for (key, amount) in draft.items.iter_mut().skip(rows.start).take(rows.len()) {
                let id = assets.resources.find(key).unwrap();
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
                ui.painter().rect_filled(row, 3.0, Color32::from_black_alpha(22));
                let label = row.with_max_x(row.right() - 136.0);
                item(ui, tex, assets, label, id);
                ui.interact(label, ui.id().with(key), Sense::hover()).on_hover_text(&assets.resources.get(id).display_name);
                skin::region(ui, row.with_min_x(label.right()).shrink2(vec2(4.0, 6.0)), |ui| {
                    ui.push_id(key, |ui| ui.horizontal(|ui| {
                        let limit = *amount + remaining;
                        ui.add_sized([76.0, 36.0], egui::DragValue::new(amount).range(1..=limit));
                        if crate::ui_game_skin::tools::ToolIcon::Delete.button(ui, tex, Vec2::splat(36.0), false, true,
                            lang::tr("ui.multiplayer.remove")).clicked() {
                            remove = Some(key.clone());
                        }
                    }));
                });
            }
        });
        if let Some(key) = remove { draft.items.remove(&key); }
    });
}

//物资页始终显示最终装箱结果，避免提交自选清单时仍看到原预设。
pub(crate) fn summary(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, area: Rect, pack: &Supplies) {
    skin::region(ui, area, |ui| {
        let total = pack.items.values().sum::<u32>();
        heading(ui, lang::trf("prepare_carefully.summary", &[format_args!("{total}"), format_args!("{}", pack.gold)]));
        egui::ScrollArea::vertical().id_salt("packed_summary").show_rows(ui, 42.0, pack.items.len(), |ui, rows| {
            for (key, amount) in pack.items.iter().skip(rows.start).take(rows.len()) {
                let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
                item(ui, tex, assets, row.with_max_x(row.right() - 84.0), assets.resources.find(key).unwrap());
                ui.painter().text(row.right_center(), Align2::RIGHT_CENTER, format!("× {amount}"),
                    crate::ui_game_skin::control_font(19.0), INK);
            }
        });
    });
}
