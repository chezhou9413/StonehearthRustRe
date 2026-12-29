use sh_assets::i18n as lang;
mod contents;
mod filters;
mod links;
pub(crate) use links::StorageLinks;

use super::skin;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, WindowPosition, game_window, skin_button_variant, skin_tab};
use egui::{Align2, Color32, Context, Rect, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, StockpileZone, building::PlacedFurniture, storage::ContainerStorage};

//地面仓储和已建好的箱柜共用过滤与库存页，普通箱柜还可管理链接。
#[derive(Clone, Copy)]
pub(super) enum Store<'a> {
    Zone(&'a StockpileZone),
    Box(&'a PlacedFurniture, &'a ContainerStorage),
}

impl<'a> Store<'a> {
    //用实体编号隔离每个仓库的滚动位置。
    fn id(self) -> u32 {
        match self { Self::Zone(z) => z.id, Self::Box(f, _) => f.id }
    }

    //同时区分仓库类型与实体编号，用于隔离各仓库的控件状态。
    fn key(self) -> (bool, u32) {
        (self.container().is_some(), self.id())
    }

    //仓储设置和领用操作只向本城开放。
    fn owner(self) -> u8 {
        match self { Self::Zone(z) => z.owner, Self::Box(f, _) => f.owner }
    }

    //输入箱和输出箱的专用规则来自储物组件。
    fn container(self) -> Option<&'a ContainerStorage> {
        match self { Self::Box(_, st) => Some(st), Self::Zone(_) => None }
    }

    //箱柜按实体槽位计数，地面堆场额外排除被散货占用或不能站立的格子。
    fn capacity(self, world: &GameWorld) -> (usize, usize, usize, usize) {
        let zone = match self {
            Self::Zone(zone) => zone,
            Self::Box(f, st) => return world.storage_members(f, st).fold((0, 0, 0, 0),
                |(total, used, reserved, free), (_, s)| (total + s.capacity, used + s.used_slots(),
                    reserved + s.reserved_slots, free + s.free_slots())),
        };
        let (mut total, mut used, mut reserved) = (0, 0, 0);
        let mut open = std::collections::HashSet::new();
        for slot in world.stockpile_slots.iter().filter(|s| s.zone_id == zone.id) {
            total += 1;
            if slot.occupied_by.is_some() { used += 1; }
            else if slot.reserved_by.is_some() { reserved += 1; }
            else if world.terrain.is_walkable(slot.cell.x, slot.cell.y, slot.cell.z) { open.insert(slot.cell); }
        }
        for item in &world.dropped_items {
            if item.stored_slot.is_none() { open.remove(&item.cell); }
        }
        (total, used, reserved, open.len())
    }
}

//数量单独占两行，长数字不会挤动页签和确认按钮。
fn capacity_label(ui: &mut Ui, store: Store<'_>, world: &GameWorld) {
    let (total, used, reserved, free) = store.capacity(world);
    let (rect, response) = ui.allocate_exact_size(vec2(146.0, 42.0), Sense::hover());
    skin::caption(ui, rect, Align2::RIGHT_TOP, &lang::trf("ui.hud.used_blocks", &[format_args!("{used}"), format_args!("{total}")]), 17.0, Color32::from_rgb(254, 219, 23));
    skin::caption(ui, rect, Align2::RIGHT_BOTTOM, &lang::trf("ui.hud.retention_free", &[format_args!("{reserved}"), format_args!("{free}")]), 14.0, Color32::WHITE);
    let mut tip = lang::trf("ui.hud.used_garment_set_aside_goods", &[format_args!("{used}"), format_args!("{reserved}"), format_args!("{free}")]);
    let blocked = total.saturating_sub(used + reserved + free);
    if blocked > 0 { tip.push_str(&lang::trf("ui.hud.s_more_occupied_bulk_unable", &[format_args!("{blocked}")])); }
    response.on_hover_text(tip);
}

//输入箱底栏展示当前选中的原料，切换到库存时仍保留。
fn selected_input(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase,
                  cat: Option<&sh_assets::vanilla::StockpileFilterCategory>) {
    let (rect, response) = ui.allocate_exact_size(vec2(118.0, 42.0), Sense::hover());
    let icon = Rect::from_min_size(rect.min, Vec2::splat(41.0));
    ui.painter().rect_stroke(icon, 4.0, (2.0, Color32::GOLD), egui::StrokeKind::Inside);
    if let Some(path) = cat.and_then(|c| c.icon_path.as_deref()) {
        skin::picture(ui, tex, assets, path, icon.shrink(4.0));
    }
    let text = cat.map_or(lang::tr("ui.hud.selection"), |c| c.display_name.as_str());
    skin::caption(ui, rect.with_min_x(icon.right() + 5.0), Align2::LEFT_CENTER, text, 14.0, Color32::WHITE);
    response.on_hover_text(text);
}

//筛选即时生效，链接页的多选名单在按绿勾后一起提交。
fn confirm(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, check: Rect,
           tutorial: bool, links: &mut Option<StorageLinks>, actions: &mut UiActions) {
    skin::region(ui, check, |ui| {
        let ok = skin_button_variant(ui, tex, assets, "", check.size(), SkinButtonStyle::Green);
        skin::picture(ui, tex, assets, "stonehearth/ui/root/css/images/gui/ok_check.png", check.shrink2(vec2(12.0, 8.0)));
        if tutorial {
            crate::ui_tutorial::highlight(ui, check, lang::tr("ui.hud.click_greenlink_confirm"), lang::tr("ui.hud.select_type_item_allowed_stored"), 0.0);
        }
        let hint = if links.is_some() { "ui.hud.storage_apply_links" } else { "ui.hud.confirm_close" };
        if ok.on_hover_text(lang::tr(hint)).clicked() {
            if let Some(edit) = links.take() {
                actions.player_commands.push(sh_sim::PlayerCommand::LinkStorage {
                    anchor: edit.anchor, members: edit.chosen.into_iter().collect(),
                });
            } else { actions.clear_selection = true; }
            actions.submenu_select = true;
        }
    });
}

//燃料仓在同一页显示筛选和余量，窗口向上避让底部操作栏。
pub(super) fn draw_window(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
                         state: &mut UiState, world: &GameWorld, player: u8, store: Store<'_>, actions: &mut UiActions) {
    let own = store.owner() == player;
    let subject = match store { Store::Zone(_) => "", Store::Box(f, _) => f.uri.as_str() };
    if own && let Some(open) = crate::ui_mods::panels::takeover(ctx, tex, assets, world,
        "stonehearth:ui:stockpile", store.id(), subject, actions) {
        if !open { actions.clear_selection = true; }
        return;
    }
    let linkable = match store {
        Store::Box(f, st) if world.linkable_cabinet(player, f) => Some((f, st)),
        _ => None,
    };
    if linkable.is_none() { state.storage_links = None; }
    let fuel = store.container().and_then(|st| st.fuel.as_deref());
    let single = store.container().is_some_and(|s| s.single_filter);
    let fixed = matches!(store, Store::Box(f, _) if fuel.is_none() && world.fixed_storage_filter(f));
    let selected = store.container().and_then(|s| {
        let index = *s.categories.as_ref()?.first()?;
        assets.resources.vanilla.as_ref()?.materials.storage_lists.get(s.filter_list as usize)?.category(index)
    });
    let mut title = match store {
        Store::Zone(zone) => zone.name.clone(),
        Store::Box(f, _) => assets.catalog.get(&f.uri).map_or_else(|| f.uri.clone(), |entry| entry.display_name.clone()),
    };
    if let Some(bin) = fuel {
        let rule = &world.resources.fuels[&bin.station];
        let batches = bin.units(rule) / u32::from(rule.per_use);
        title.push_str(" · ");
        if batches == 0 { title.push_str(lang::tr("ui.hud.fuel_shortage")); }
        else { title.push_str(&lang::trf("ui.hud.fuel_batches_left", &[format_args!("{batches}")])); }
    } else if single && own {
        title.push_str(&format!("（{}）", selected.map_or(lang::tr("ui.hud.selection"), |cat| cat.display_name.as_str())));
    } else if let Some((f, st)) = linkable && st.link_group.is_some() {
        title.push_str(&lang::trf("ui.hud.storage_linked_count", &[format_args!("{}", world.storage_members(f, st).count())]));
    }
    let (_, _, dock) = crate::ui_menu::dock_geometry(ctx);
    let height = if fuel.is_some() { 425.0 } else { 515.0 };
    let top = (ctx.available_rect().height() - height - 116.0 * dock).clamp(0.0, 200.0);
    let mut open = true;
    game_window(ctx, tex, assets, "stockpile_window", title, vec2(560.0, height),
        WindowPosition::TitleDrag(pos2(20.0, top)), &mut open, |ui, tex| {
            let body = ui.available_rect_before_wrap();
            let y = body.bottom() - 45.0;
            let check = Rect::from_min_size(pos2(body.right() - 50.0, y), vec2(50.0, 42.0));
            let footer = Rect::from_min_max(pos2(body.left(), y), pos2(check.left() - 8.0, body.bottom()));
            skin::region(ui, footer, |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.horizontal(|ui| {
                    if let Some(bin) = fuel {
                        let rule = &world.resources.fuels[&bin.station];
                        let info = lang::trf("ui.hud.fuel_in_bin", &[format_args!("{}", bin.units(rule)),
                            format_args!("{}", rule.per_use)]);
                        if bin.ready(rule) { ui.label(info); }
                        else { ui.colored_label(Color32::LIGHT_RED, format!("{} · {info}", lang::tr("ui.hud.fuel_shortage"))); }
                    } else if fixed {
                        selected_input(ui, tex, assets, selected);
                    } else if own {
                        if let Store::Zone(zone) = store {
                            //按当前仓库编号隔离移除按钮，避免切换仓库时误删另一处堆场。
                            ui.push_id(store.key(), |ui| {
                                if skin_button_variant(ui, tex, assets, lang::tr("ui.hud.remove_storage_area"), vec2(116.0, 41.0), SkinButtonStyle::Warn).clicked() {
                                    actions.remove_stockpile_zone = Some(zone.id);
                                    actions.clear_selection = true;
                                }
                            });
                        } else if single {
                            selected_input(ui, tex, assets, selected);
                        }
                        for (contents, label) in [(false, lang::tr("ui.hud.filter_conditions")), (true, lang::tr("ui.hud.inventory_2"))] {
                            let active = state.storage_links.is_none() && state.stockpile_contents == contents;
                            if skin_tab(ui, tex, assets, label, vec2(88.0, 41.0), active).clicked() {
                                state.stockpile_contents = contents;
                                state.storage_links = None;
                                actions.small_click = true;
                            }
                        }
                        if let Some((f, st)) = linkable
                            && skin_tab(ui, tex, assets, lang::tr("ui.hud.storage_links"), vec2(80.0, 41.0),
                                state.storage_links.is_some()).on_hover_text(lang::tr("ui.hud.storage_link_hint")).clicked() {
                            state.storage_links.get_or_insert_with(|| StorageLinks::new(world, f, st));
                            actions.small_click = true;
                        }
                    } else {
                        let is_shelf = store.container().is_some() && world.is_sale_shelf(store.id());
                        ui.label(if is_shelf { lang::tr("ui.hud.selecting_commodities") } else { lang::tr("ui.hud.stock_other_towns") });
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| capacity_label(ui, store, world));
                });
            });
            let tutorial = own && matches!(store, Store::Zone(_))
                && crate::ui_tutorial::step(world) == sh_sim::tutorial::IntroTutorial::ExplainCarpenter;
            confirm(ui, tex, assets, check, tutorial, &mut state.storage_links, actions);
            let list = body.with_max_y(y - 6.0);
            skin::well(ui, tex, assets, list);
            skin::region(ui, list.shrink(10.0), |ui| {
                //按仓库隔离筛选开关与搜索框编号，避免切换仓库后串用焦点或误改另一处。
                ui.push_id(store.key(), |ui| {
                    if let Some((f, st)) = linkable && let Some(edit) = &mut state.storage_links {
                        if edit.draw(ui, tex, assets, world, f, st, actions) { state.storage_links = None; }
                    } else if fixed || !own || fuel.is_none() && state.stockpile_contents {
                        contents::draw(ui, tex, assets, world, store, player, actions);
                    } else {
                        filters::draw(ui, tex, assets, store, actions);
                    }
                });
            });
        });
    if !open {
        state.storage_links = None;
        actions.clear_selection = true;
        actions.closed_menu = true;
    }
}
