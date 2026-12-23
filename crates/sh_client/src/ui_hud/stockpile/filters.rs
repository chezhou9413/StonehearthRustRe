use sh_assets::i18n as lang;
use super::{Store, skin};
use crate::ui::UiActions;
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, checkbox, skin_button_variant};
use egui::{Align2, Color32, Rect, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::{AssetDatabase, vanilla::StockpileFilterCategory};
use sh_sim::{PlayerCommand, StockpileFilter};

//按半开区间生成有效分类位掩码，限制在 63 位以内避免移位溢出。
fn bit_range(first: usize, end: usize) -> u64 {
    let start = first.min(63);
    let stop = end.min(63);
    if stop <= start {
        return 0;
    }
    (1u64 << stop) - (1u64 << start)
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

//输入箱只保留一个目录序号。堆场和普通箱共用分类位图。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase,
                   store: Store<'_>, actions: &mut UiActions) {
    let single = store.container().is_some_and(|st| st.single_filter);
    let selected = store.container().and_then(|st| st.input_filter);
    let original = match store {
        Store::Zone(zone) => zone.filter.mask,
        Store::Box(_, st) if st.all_allowed => u64::MAX,
        Store::Box(_, st) => st.filter_mask,
    };
    let mut mask = original;
    let mut input = selected;
    let fuel = store.container().and_then(|st| st.fuel.as_ref().map(|bin| (st, bin.station)));
    let groups = if let Some((_, station)) = fuel {
        &assets.resources.fuel_filters[&station].groups[..]
    } else if let Some(v) = &assets.resources.vanilla {
        if single { v.materials.input_box_groups.as_slice() } else { v.materials.stockpile_groups.as_slice() }
    } else { &[] };
    let count = if groups.is_empty() { StockpileFilter::LABELS.len() }
        else { groups.iter().map(|g| g.categories.len()).sum() };
    let visible = bit_range(0, count);
    if single {
        ui.horizontal_wrapped(|ui| {
            let name = input.and_then(|idx| groups.iter().flat_map(|g| &g.categories).nth(idx as usize));
            if let Some(cat) = name {
                if skin_button_variant(ui, tex, assets, lang::tr("ui.hud.clear_selection"), vec2(126.0, 33.0), SkinButtonStyle::Metal).clicked() {
                    input = None;
                }
                ui.label(lang::trf("ui.hud.target_replenishment", &[format_args!("{}", cat.display_name)]));
            } else { ui.label(lang::tr("ui.hud.choose_catch_up_item_cancel")); }
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            let mut all = mask & visible == visible;
            let mut none = mask & visible == 0;
            if checkbox(ui, tex, assets, lang::tr("ui.hud.all"), &mut all).clicked() { mask = u64::MAX; }
            if checkbox(ui, tex, assets, lang::tr("ui.hud.none"), &mut none).clicked() { mask = 0; }
            if let Some((_, station)) = fuel
                && skin_button_variant(ui, tex, assets, lang::tr("ui.hud.fuel_default"), vec2(112.0, 33.0), SkinButtonStyle::Metal).clicked() {
                mask = assets.resources.fuel_filters[&station].default_mask;
            }
            let text = lang::trf("ui.hud.selected_category", &[format_args!("{}", (mask & visible).count_ones()), format_args!("{}", visible.count_ones())]);
            ui.label(text).on_hover_text(if store.container().is_some_and(|st| st.is_output_box) {
                lang::tr("ui.hud.tradesmen_store_finished_products_hearthlings")
            } else { lang::tr("ui.hud.check_categories_allowed_storage_click") });
        });
    }
    ui.add_space(4.0);
    egui::ScrollArea::vertical().id_salt(("storage_filters", store.key())).auto_shrink([false, false])
        .show(ui, |ui| {
            if groups.is_empty() {
                if single { ui.label(lang::tr("ui.hud.filter_directory_without_loading_input")); return; }
                //未加载物品目录时使用模拟层的粗分类。
                egui::Grid::new("storage_categories").num_columns(2).show(ui, |ui| {
                    for (i, label) in StockpileFilter::LABELS.iter().enumerate() {
                        let bit = 1u64 << i;
                        let mut on = mask & bit != 0;
                        if checkbox(ui, tex, assets, lang::tr(label), &mut on).changed() {
                            mask = (mask ^ bit) & visible;
                        }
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
                let len = if single { offset } else { offset.min(63) }.saturating_sub(first);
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
                    let bits = bit_range(first, offset);
                    let picked = (mask & bits).count_ones() as usize;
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
                    if toggle.clicked() { mask = (if picked == len { mask & !bits } else { mask | bits }) & visible; }
                    skin::region(ui, only, |ui| {
                        if skin_button_variant(ui, tex, assets, lang::tr("ui.hud.group_only"), only.size(), SkinButtonStyle::Blue)
                            .on_hover_text(lang::tr("ui.hud.only_group_items_allowed_stored")).clicked() { mask = bits; }
                    });
                }
                for (i, cat) in group.categories.iter().take(len).enumerate() {
                    let index = first + i;
                    let pos = r.min + vec2(4.0 + (i % columns) as f32 * 54.0, 34.0 + (i / columns) as f32 * 54.0);
                    let rect = Rect::from_min_size(pos, Vec2::splat(54.0));
                    if !ui.is_rect_visible(rect) { continue; }
                    let on = if single { input == Some(index as u16) } else { mask & (1u64 << index) != 0 };
                    if category(ui, tex, assets, rect, cat, on, single, index) {
                        if single { input = (!on).then_some(index as u16); }
                        else { mask = (mask ^ (1u64 << index)) & visible; }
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
                ui.label(lang::tr(if mask == 0 { "ui.hud.fuel_off" } else { "ui.hud.fuel_tip" }));
            }
        });
    if mask == original && input == selected { return; }
    actions.clicked_ui = true;
    match store {
        Store::Zone(zone) => actions.update_stockpile_filter = Some((zone.id, StockpileFilter { mask })),
        Store::Box(f, _) => actions.player_commands.push(PlayerCommand::SetZoneConfig {
            zone_kind: 5, zone_id: f.id, mask: if single { 0 } else { mask },
            sub_opt: if single { input.map_or(0, |n| n + 1) } else { u16::from(mask == u64::MAX) },
            crop_key: None, delete: false,
        }),
    }
}
