use sh_assets::i18n as lang;
use super::{Store, skin};
use crate::ui::UiActions;
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, checkbox, skin_button_variant};
use egui::{Align2, Color32, Rect, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::{AssetDatabase, vanilla::StockpileFilterCategory};
use sh_sim::{PlayerCommand, StockpileFilter};

//堆场和炉具的选择按各自的目录顺序编码。
fn mask(selected: &[bool]) -> u128 {
    selected.iter().enumerate().fold(0, |bits, (i, &on)| bits | (u128::from(on) << i))
}

//选中框由九块 4 像素贴图拼成，边条和底色按原图大小平铺。
fn selected_tile(ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, r: Rect) {
    let x = [r.left(), r.left() + 4.0, r.right() - 4.0, r.right()];
    let y = [r.top(), r.top() + 4.0, r.bottom() - 4.0, r.bottom()];
    for row in 0..3 {
        for col in 0..3 {
            let n = 7 - row * 3 + col;
            let path = format!("stonehearth/ui/root/css/images/togglegrid/active_bg_{n}.png");
            if let Some(tile) = tex.get_or_load_repeat_icon(ui.ctx(), assets, &path) {
                let dest = Rect::from_min_max(pos2(x[col], y[row]), pos2(x[col + 1], y[row + 1]));
                let uv = Rect::from_min_size(egui::Pos2::ZERO, dest.size() / 4.0);
                ui.painter().image(tile.id(), dest, uv, Color32::WHITE);
            }
        }
    }
}

//输入箱与普通仓储共用 54 像素的分类图标。
fn category(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect,
            cat: &StockpileFilterCategory, on: bool, single: bool, index: usize) -> bool {
    let response = ui.interact(rect, ui.id().with(("filter", index)), Sense::click());
    if on { selected_tile(ui, tex, assets, rect); }
    if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, Color32::from_white_alpha(100));
    }
    if let Some(path) = &cat.icon_path {
        skin::picture(ui, tex, assets, path, rect.shrink(8.0));
    } else {
        let short: String = cat.display_name.chars().take(3).collect();
        skin::caption(ui, rect, Align2::CENTER_CENTER, &short, 13.0, Color32::WHITE);
    }
    let tip = match (single, on) {
        (true, true) => lang::trf("ui.hud.current_replenishment_target_click_cancel", &[format_args!("{}", cat.display_name)]),
        (true, false) => lang::trf("ui.hud.selection_click_set_replacement_target", &[format_args!("{}", cat.display_name)]),
        (false, true) => lang::trf("ui.hud.current_allowed_storage_click_ban", &[format_args!("{}", cat.display_name)]),
        (false, false) => lang::trf("ui.hud.current_store_disable_click_allowed", &[format_args!("{}", cat.display_name)]),
    };
    response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

//箱柜的分类数由实际目录决定，显示时只使用本目录的相对序号。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase,
                   store: Store<'_>, actions: &mut UiActions) {
    let single = store.container().is_some_and(|st| st.single_filter);
    let fuel = store.container().and_then(|st| st.fuel.as_ref().map(|bin| (st, bin.station)));
    let (groups, start) = if let Some((_, station)) = fuel {
        (&assets.resources.fuel_filters[&station].groups[..], 0)
    } else if let Some(v) = &assets.resources.vanilla {
        if let Some(st) = store.container() {
            let list = &v.materials.storage_lists[st.filter_list as usize];
            (list.groups.as_slice(), list.indices.start)
        } else { (v.materials.stockpile_groups.as_slice(), 0) }
    } else { (&[][..], 0) };
    if groups.is_empty() && store.container().is_some() {
        ui.label(lang::tr("ui.hud.filter_directory_without_loading_input"));
        return;
    }
    let count = if groups.is_empty() { StockpileFilter::LABELS.len() } else { groups.iter().map(|g| g.categories.len()).sum() };
    let mut selected: Vec<_> = (0..count).map(|i| match store {
        Store::Zone(zone) => zone.filter.mask & (1u128 << i) != 0,
        Store::Box(_, st) if fuel.is_some() => st.filter_mask & (1u64 << i) != 0,
        Store::Box(_, st) => st.categories.as_ref().is_none_or(|ids| ids.binary_search(&(start + i as u16)).is_ok()),
    }).collect();
    let mut changed = false;
    if single {
        ui.horizontal_wrapped(|ui| {
            let name = selected.iter().position(|&on| on).and_then(|idx| groups.iter().flat_map(|g| &g.categories).nth(idx));
            if let Some(cat) = name {
                if skin_button_variant(ui, tex, assets, lang::tr("ui.hud.clear_selection"), vec2(126.0, 33.0), SkinButtonStyle::Metal).clicked() {
                    selected.fill(false);
                    changed = true;
                }
                ui.label(lang::trf("ui.hud.target_replenishment", &[format_args!("{}", cat.display_name)]));
            } else { ui.label(lang::tr("ui.hud.choose_catch_up_item_cancel")); }
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            let mut all = selected.iter().all(|&on| on);
            let mut none = !selected.iter().any(|&on| on);
            if checkbox(ui, tex, assets, lang::tr("ui.hud.all"), &mut all).clicked() { selected.fill(true); changed = true; }
            if checkbox(ui, tex, assets, lang::tr("ui.hud.none"), &mut none).clicked() { selected.fill(false); changed = true; }
            if let Some((_, station)) = fuel
                && skin_button_variant(ui, tex, assets, lang::tr("ui.hud.fuel_default"), vec2(112.0, 33.0), SkinButtonStyle::Metal).clicked() {
                let bits = assets.resources.fuel_filters[&station].default_mask;
                for (i, on) in selected.iter_mut().enumerate() { *on = bits & (1u64 << i) != 0; }
                changed = true;
            }
            let text = lang::trf("ui.hud.selected_category", &[format_args!("{}", selected.iter().filter(|&&on| on).count()), format_args!("{count}")]);
            ui.label(text).on_hover_text(if store.container().is_some_and(|st| st.is_output_box) {
                lang::tr("ui.hud.tradesmen_store_finished_products_hearthlings")
            } else { lang::tr("ui.hud.check_categories_allowed_storage_click") });
        });
    }
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt(("storage_filters", store.key())).auto_shrink([false, false])
        .show(ui, |ui| {
            if groups.is_empty() {
                //未加载物品目录时使用模拟层的粗分类。
                egui::Grid::new("storage_categories").num_columns(2).show(ui, |ui| {
                    for (i, label) in StockpileFilter::LABELS.iter().enumerate() {
                        changed |= checkbox(ui, tex, assets, lang::tr(label), &mut selected[i]).changed();
                        if i % 2 == 1 { ui.end_row(); }
                    }
                });
                return;
            }
            let mut offset = 0usize;
            let columns = ((ui.available_width() - 16.0) / 54.0).floor().max(1.0) as usize;
            ui.spacing_mut().item_spacing.y = 3.0;
            for (row, group) in groups.iter().enumerate() {
                let first = offset;
                offset += group.categories.len();
                let len = group.categories.len();
                if len == 0 { continue; }
                let height = len.div_ceil(columns) as f32 * 54.0 + 39.0;
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                if !ui.is_rect_visible(r) { continue; }
                let shade = if row % 2 == 0 { 51 } else { 24 };
                ui.painter().rect_filled(r, 1.0, Color32::from_black_alpha(shade));
                let header = r.with_max_y(r.top() + 34.0).shrink2(vec2(5.0, 0.0));
                if single {
                    let mut title = header;
                    if let Some(icon) = &group.icon_path {
                        skin::picture(ui, tex, assets, icon, Rect::from_min_size(header.min, Vec2::splat(32.0)));
                        title.min.x += 37.0;
                    }
                    skin::fitted_caption(ui, title, Align2::LEFT_CENTER, &group.display_name, 16.0, 12.0, Color32::WHITE);
                    ui.interact(header, ui.id().with(("input_group", row)), Sense::hover()).on_hover_text(&group.display_name);
                } else {
                    let picked = selected[first..offset].iter().filter(|&&on| on).count();
                    let (status, color) = if picked == 0 { (lang::tr("ui.hud.selected"), Color32::LIGHT_GRAY) }
                        else if picked == len { (lang::tr("ui.hud.select_all"), Color32::LIGHT_GREEN) }
                        else { (lang::tr("ui.hud.partial"), Color32::from_rgb(245, 198, 110)) };
                    let summary = format!("{status} {picked}/{len}");
                    let only = header.with_min_x(header.right() - 87.0);
                    let stats = header.with_min_x(only.left() - 94.0).with_max_x(only.left() - 4.0);
                    let title = header.with_max_x(stats.left() - 2.0);
                    skin::fitted_caption(ui, title, Align2::LEFT_CENTER, &group.display_name, 16.0, 12.0, Color32::WHITE);
                    skin::fitted_caption(ui, stats, Align2::RIGHT_CENTER, &summary, 14.0, 11.0, color);
                    let toggle = ui.interact(header.with_max_x(stats.right()), ui.id().with(("group", row)), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(lang::trf("ui.hud.click", &[format_args!("{}", group.display_name),
                            format_args!("{}", if picked == len { lang::tr("ui.hud.clear_group") } else { lang::tr("ui.hud.select_group") })]));
                    if toggle.hovered() { ui.painter().rect_filled(toggle.rect, 1.0, Color32::from_white_alpha(26)); }
                    if toggle.clicked() {
                        selected[first..offset].fill(picked != len);
                        changed = true;
                    }
                    skin::region(ui, only, |ui| {
                        if skin_button_variant(ui, tex, assets, lang::tr("ui.hud.group_only"), only.size(), SkinButtonStyle::Blue)
                            .on_hover_text(lang::tr("ui.hud.only_group_items_allowed_stored")).clicked() {
                            selected.fill(false);
                            selected[first..offset].fill(true);
                            changed = true;
                        }
                    });
                }
                for (i, cat) in group.categories.iter().enumerate() {
                    let index = first + i;
                    let pos = r.min + vec2(4.0 + (i % columns) as f32 * 54.0, 34.0 + (i / columns) as f32 * 54.0);
                    let rect = Rect::from_min_size(pos, Vec2::splat(54.0));
                    if !ui.is_rect_visible(rect) { continue; }
                    let on = selected[index];
                    if category(ui, tex, assets, rect, cat, on, single, index) {
                        if single { selected.fill(false); }
                        selected[index] = !on;
                        changed = true;
                    }
                }
            }
            if let Some((st, station)) = fuel {
                let rule = &assets.resources.fuels[&station];
                ui.add_space(5.0);
                ui.label(lang::tr("ui.hud.fuel_stored"));
                ui.horizontal_wrapped(|ui| {
                    if st.used_slots() == 0 { ui.label(lang::tr("ui.hud.fuel_empty")); }
                    for item in st.stored_items() {
                        let kind = item.resource_id();
                        let (rect, hover) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::hover());
                        skin::icon(ui, &tex.resource_icon(ui.ctx(), assets, kind), rect, Color32::WHITE);
                        hover.on_hover_text(lang::trf("ui.hud.fuel_item", &[format_args!("{}", assets.resources.get(kind).display_name),
                            format_args!("{}", rule.units[&kind])]));
                    }
                });
                ui.add_space(5.0);
                ui.label(lang::tr(if selected.iter().any(|&on| on) { "ui.hud.fuel_tip" } else { "ui.hud.fuel_off" }));
            }
        });
    if !changed { return; }
    actions.clicked_ui = true;
    let all = !single && selected.iter().all(|&on| on);
    match store {
        Store::Zone(zone) => actions.update_stockpile_filter = Some((zone.id, StockpileFilter {
            mask: if all { u128::MAX } else { mask(&selected) },
        })),
        Store::Box(f, _) if fuel.is_some() => actions.player_commands.push(PlayerCommand::SetZoneConfig {
            zone_kind: 5, zone_id: f.id, mask: mask(&selected), sub_opt: 0, crop_key: None, delete: false,
        }),
        Store::Box(f, _) => actions.player_commands.push(PlayerCommand::SetStorageCategories {
            furniture_id: f.id,
            categories: (!all).then(|| selected.into_iter().enumerate()
                .filter_map(|(i, on)| on.then_some(start + i as u16)).collect()),
        }),
    }
}
