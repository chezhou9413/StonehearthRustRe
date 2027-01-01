use sh_assets::i18n as lang;
mod choice;
mod crew;
mod info;
mod layouts;
mod progress;
mod seeds;

use egui::{Align, Align2, Color32, Context, CursorIcon, Id, Rect, Sense, Vec2, pos2, vec2};
use sh_assets::{AssetDatabase, i18n::t};
use sh_sim::{CropId, GameWorld};

use crate::ui::{SelectedTarget, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{
    SkinButtonStyle, WindowPosition, fitted_modal_at, game_window, skin_button_variant,
    window_content,
};
use crate::ui_hud::skin;

pub(crate) use choice::{ChoiceRow, draw_choice_row, zone_choice};
pub(crate) use layouts::layout_picker;

const PALETTE_SESSION_ID: &str = "sh_farm_palette_session";

//农田和种植盆使用相同的列表切换方式，各自记住上次的选择。
pub(crate) fn list_mode(ui: &mut egui::Ui, classic: &mut bool) -> bool {
    ui.horizontal(|ui| {
        let compact = ui.selectable_value(classic, true, lang::tr("ui.farm.classic"));
        let detailed = ui.selectable_value(classic, false, lang::tr("ui.farm.detailed"));
        compact.changed() || detailed.changed()
    }).inner
}

//下次打开时将当前作物滚入视野，期间允许手动滚动。
fn clear_palette_session(ctx: &Context) {
    ctx.data_mut(|data| data.remove::<u32>(Id::new(PALETTE_SESSION_ID)));
    seeds::clear_focus(ctx);
}

//首次查看尚未选种的本城农田时打开作物列表，等联机端收到农田数据后再显示。
pub fn draw_farm_window(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    state: &mut UiState,
    tool: &mut crate::ui::ToolMode,
    world: &GameWorld,
    owner: u8,
    id: u32,
    classic: bool,
    actions: &mut UiActions,
) {
    let Some(zone) = world.farm_zones.iter().find(|zone| zone.id == id) else {
        if state.viewed_farm == Some(id) {
            state.viewed_farm = None;
        }
        if state.show_crop_palette_for == Some(id) {
            state.show_crop_palette_for = None;
            clear_palette_session(ctx);
        }
        return;
    };
    let own = zone.owner == owner;
    if state.viewed_farm != Some(id) {
        state.viewed_farm = Some(id);
        clear_palette_session(ctx);
        state.show_crop_palette_for = if own && !zone.has_set_crop {
            actions.clicked_ui = true;
            Some(id)
        } else {
            None
        };
    } else if !own && state.show_crop_palette_for == Some(id) {
        state.show_crop_palette_for = None;
        clear_palette_session(ctx);
    }
    if state.show_crop_palette_for == Some(id) {
        return;
    }

    let toggle = own && zone.can_toggle_harvest(world);
    let fertilize = own && !world.crops.fertilizers.is_empty() && (zone.underground
        || world.crops.layouts.get(zone.layout as usize).is_none_or(|s| s.allow_fertilizing));
    let compact = if classic { 40.0 } else { 0.0 };
    let size = vec2(358.0, 396.0 - compact + if toggle { 44.0 } else { 0.0 } + if fertilize { 44.0 } else { 0.0 });
    let avail = ctx.available_rect();
    let (_, _, dock) = crate::ui_menu::dock_geometry(ctx);
    let left = (avail.right() - size.x - 8.0)
        .min(20.0)
        .max(avail.left() + 8.0);
    let top = (avail.bottom() - size.y - 116.0 * dock)
        .min(200.0)
        .max(avail.top() + 8.0);
    let window_title = if zone.name.trim().is_empty() {
        t("stonehearth.jobs.farmer.field.display_name")
    } else {
        lang::resolve_text(&zone.name)
    };
    let staff = info::farmer_staff(world, zone.owner);
    let stats = progress::status(ctx, world, zone);

    let mut open = true;
    game_window(
        ctx,
        tex,
        assets,
        "farm_window",
        window_title,
        size,
        WindowPosition::Fixed(pos2(left, top)),
        &mut open,
        |ui, tex| {
            ui.push_id(id, |ui| {
                let body = ui.available_rect_before_wrap();
                let title_rect = Rect::from_min_size(body.min, vec2(body.width(), 32.0));
                let heading = if zone.crop.is_none() && !zone.has_set_crop {
                    t("stonehearth.ui.game.zones_mode.farm.choose_crop")
                } else {
                    info::crop_display_name(world, zone.crop)
                };
                let title_clipped = skin::fitted_caption(
                    ui,
                    title_rect,
                    Align2::CENTER_CENTER,
                    &heading,
                    20.0,
                    13.0,
                    Color32::WHITE,
                );
                if title_clipped {
                    ui.interact(title_rect, ui.id().with("crop_heading"), Sense::hover())
                        .on_hover_text(&heading);
                }

                let slot = Rect::from_center_size(pos2(body.center().x, body.top() + 92.0 - compact * 0.5),
                    Vec2::splat(110.0 - compact));
                if !classic { crew::draw(ui, body, slot, world, zone, &stats, actions); }
                skin::well(ui, tex, assets, slot);
                let icon = tex.crop_icon(ctx, assets, zone.crop);
                skin::icon(ui, &icon, slot.shrink(5.0), Color32::WHITE);
                let sense = if own { Sense::click() } else { Sense::hover() };
                let response = ui
                    .interact(slot, ui.id().with("crop_slot"), sense)
                    .on_hover_ui(|ui| info::draw_slot_hover(ui, world, zone, &stats, own, staff));
                if own && response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    clear_palette_session(ctx);
                    state.show_crop_palette_for = Some(id);
                    actions.clicked_ui = true;
                }

                //经典模式缩短图标区，保留收获、施肥和异常定位入口。
                let body = Rect::from_min_max(body.min - vec2(0.0, compact), body.max);
                let summary_rect =
                    Rect::from_min_size(pos2(body.left(), body.top() + 152.0), vec2(body.width(), 26.0));
                let (summary_text, summary_color) = info::farm_summary_line(world, zone, &stats, staff);
                let summary_clipped = skin::fitted_caption(
                    ui,
                    summary_rect,
                    Align2::CENTER_CENTER,
                    &summary_text,
                    14.5,
                    11.5,
                    summary_color,
                );
                if summary_clipped {
                    ui.interact(summary_rect, ui.id().with("farm_summary"), Sense::hover())
                        .on_hover_text(&summary_text);
                }

                progress::environment(ui, body, world, zone, &stats);
                if toggle {
                    let rect = Rect::from_min_size(body.min + vec2(0.0, 238.0), vec2(body.width(), 38.0));
                    skin::region(ui, rect, |ui| {
                        let mut enabled = !zone.harvest_disabled;
                        if ui.checkbox(&mut enabled, lang::tr("ui.farm.automatic_harvesting_when_mature")).changed() {
                            actions.player_commands.push(sh_sim::PlayerCommand::SetFarmHarvest { zone_id: id, enabled });
                            actions.clicked_ui = true;
                        }
                    });
                }
                if fertilize {
                    use sh_sim::farming::FertilizerChoice as Choice;
                    let rect = Rect::from_min_size(body.min + vec2(0.0, if toggle { 282.0 } else { 238.0 }), vec2(body.width(), 38.0));
                    skin::region(ui, rect, |ui| {
                        let name = |choice| match choice {
                            Choice::Off => lang::tr("ui.farm.fattening"),
                            Choice::Best => lang::tr("ui.farm.prioritize_efficient_fattening"),
                            Choice::Lowest => lang::tr("ui.farm.normal_fat_first"),
                            Choice::Only(item) => world.resources.get(item).display_name.as_str(),
                        };
                        let mut selected = zone.fertilizer;
                        ui.horizontal(|ui| {
                            let used = stats.fertilized_cells;
                            ui.label(lang::trf("ui.farm.fertilizing_stan", &[format_args!("{used}")])).on_hover_text(lang::tr("ui.farm.need_learn_fatten_farmers_fertilizer"));
                            egui::ComboBox::from_id_salt("farm_fertilizer").width(176.0).selected_text(name(selected)).show_ui(ui, |ui| {
                                for choice in [Choice::Off, Choice::Best, Choice::Lowest].into_iter()
                                    .chain(world.crops.fertilizers.keys().copied().map(Choice::Only)) {
                                    ui.selectable_value(&mut selected, choice, name(choice));
                                }
                            });
                        });
                        if selected != zone.fertilizer {
                            actions.player_commands.push(sh_sim::PlayerCommand::SetFarmFertilizer { zone_id: id, choice: selected });
                            actions.clicked_ui = true;
                        }
                    });
                }
                if own {
                    let remove = Rect::from_min_size(body.left_bottom() - vec2(0.0, 44.0), vec2(130.0, 44.0));
                    skin::region(ui, remove, |ui| {
                        if skin_button_variant(
                            ui,
                            tex,
                            assets,
                            &t("stonehearth.ui.game.common.remove"),
                            remove.size(),
                            SkinButtonStyle::Warn,
                        )
                        .clicked()
                        {
                            actions.remove_farm_zone = Some(id);
                            actions.clear_selection = true;
                            actions.clicked_ui = true;
                            state.viewed_farm = None;
                            state.show_crop_palette_for = None;
                            clear_palette_session(ctx);
                        }
                    });
                }
                let check = Rect::from_min_size(body.right_bottom() - vec2(56.0, 44.0), vec2(56.0, 44.0));
                progress::draw(ui, tex, assets, body, world, zone, &stats, own, state, tool, actions);
                skin::region(ui, check, |ui| {
                    let ok = skin_button_variant(ui, tex, assets, "", check.size(), SkinButtonStyle::Green);
                    skin::picture(
                        ui,
                        tex,
                        assets,
                        "stonehearth/ui/root/css/images/gui/ok_check.png",
                        check.shrink2(vec2(13.0, 9.0)),
                    );
                    if ok.on_hover_text(t("stonehearth.ui.game.common.ok")).clicked() {
                        actions.clear_selection = true;
                        actions.submenu_select = true;
                    }
                });
            });
        },
    );
    if !open {
        actions.clear_selection = true;
        actions.closed_menu = true;
    }
}

//作物面板为独立模态窗口，关闭后仍选中农田，可继续操作或重新选择作物。
pub fn draw_crop_palette(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    state: &mut UiState,
    world: &GameWorld,
    owner: u8,
    selected: Option<SelectedTarget>,
    classic: &mut bool,
    actions: &mut UiActions,
) {
    let Some(id) = state.show_crop_palette_for else {
        return;
    };
    if selected != Some(SelectedTarget::FarmZone(id))
        || state.open_submenu.is_some()
        || state.show_build_panel
    {
        state.show_crop_palette_for = None;
        clear_palette_session(ctx);
        return;
    }
    let Some(zone) = world.farm_zones.iter().find(|z| z.id == id && z.owner == owner) else {
        state.show_crop_palette_for = None;
        clear_palette_session(ctx);
        return;
    };
    state.viewed_farm = Some(id);

    //小窗口时收缩弹窗高度以维持 1:1 清晰列表滚动，大屏保持 488×613 尺寸。
    let screen = ctx.screen_rect();
    let (_, _, dock) = crate::ui_menu::dock_geometry(ctx);
    let max_w = (screen.width() - 24.0).max(320.0);
    let max_h = (screen.height() - 28.0).max(260.0);
    let size = vec2(488.0_f32.min(max_w), 613.0_f32.min(max_h));
    let bottom_margin = (44.0 * dock).max(16.0);
    let left = (screen.right() - size.x - 12.0)
        .min(28.0)
        .max(screen.left() + 12.0);
    let top = (screen.bottom() - size.y - bottom_margin)
        .min(208.0)
        .max(screen.top() + 12.0);

    let base_title = t("stonehearth.ui.game.zones_mode.farm.choose_crop");
    let title = if zone.name.trim().is_empty() {
        base_title
    } else {
        format!("{base_title} · {}", lang::resolve_text(&zone.name))
    };

    let staff = info::farmer_staff(world, owner);
    let stats = progress::status(ctx, world, zone);
    let scroll_pending = ctx.data(|data| data.get_temp::<u32>(Id::new(PALETTE_SESSION_ID)) != Some(id));
    let selected_crop = zone.crop.filter(|cid| {
        info::crop_def(world, *cid).is_some_and(|crop| world.crop_known(owner, &crop.key))
    });
    let selected_fallow = zone.has_set_crop && zone.crop.is_none();
    let unlocked = seeds::newly_known(ctx, world, owner);
    let seed_stock = seeds::stock(ctx, world, owner);
    let scroll_top = unlocked.is_none() && scroll_pending && selected_crop.is_none();
    let scroll_fallow = scroll_top && seed_stock.is_empty();
    let mut list_rendered = false;
    let mut picked: Option<Option<CropId>> = None;

    let dismissed = fitted_modal_at(
        ctx,
        "stonehearth_crop_palette",
        size,
        WindowPosition::Fixed(pos2(left, top)),
        |ui, _| {
            window_content(ui, tex, assets, &title, size, false, |ui, tex| {
                let list = ui.available_rect_before_wrap();
                skin::well(ui, tex, assets, list);
                let inner = list.shrink(9.0);
                skin::region(ui, inner, |ui| {
                    if list_mode(ui, classic) { actions.save_settings = true; }
                    let group = layouts::crop_group(ui, world, scroll_pending || unlocked.is_some());
                    egui::ScrollArea::vertical()
                        .id_salt(("crop_list", id, group, *classic))
                        .auto_shrink([false, false])
                        .max_height(ui.available_height())
                        .show(ui, |ui| {
                            list_rendered = true;
                            ui.spacing_mut().item_spacing.y = 4.0;
                            let scrolled = crate::ui_build_designer::scrolled_since_press(ui, ui.cursor().top());
                            seeds::draw(ui, tex, assets, world, &seed_stock, scroll_top, scrolled, *classic, actions);
                            let fallow_name = t("stonehearth.ui.game.zones_mode.farm.fallow_name");
                            let fallow_desc = t("stonehearth.ui.game.zones_mode.farm.fallow_description");
                            if choice::draw_choice_row(
                                ui,
                                || Some(tex.crop_icon(ctx, assets, None)),
                                choice::ChoiceRow {
                                    id: Id::new("fallow"), classic: *classic,
                                    scrolled,
                                    name: &fallow_name,
                                    desc: &fallow_desc,
                                    lock_reason: None,
                                    detail: "",
                                    seasons_preferred: None,
                                    enabled: true,
                                    selected: selected_fallow,
                                    scroll_align: scroll_fallow.then_some(Align::Min),
                                },
                                |ui| info::draw_fallow_hover(ui, staff, selected_fallow),
                            ) {
                                picked = Some(None);
                            }

                            for crop in &world.crops.items {
                                if let Some(i) = group && !world.resources.farming.crop_groups[i].crops.contains(&crop.key) {
                                    continue;
                                }
                                if !zone.allows(world, crop.id) || !world.crop_known(owner, &crop.key) {
                                    continue;
                                }
                                let enabled = staff.max_level >= crop.level_requirement;
                                let lock = info::lock_reason(crop, staff);
                                let mut seasons = info::season_names(world, crop);
                                if seasons.is_empty() { seasons = lang::tr("ui.farm.all_seasons").into(); }
                                let rate = zone.water.factor(&world.resources.water, Some(crop.id));
                                let detail = lang::trf("ui.farm.crop_row", &[format_args!("{seasons}"),
                                    format_args!("{rate:.2}"), format_args!("{}", crop.stacks_per_harvest)]);
                                let preferred = crop.is_preferred_in_biome(world.biome, world.season);
                                let is_selected = selected_crop == Some(crop.id);
                                if choice::draw_choice_row(
                                    ui,
                                    || {
                                        if !enabled
                                            && let Some(path) = &crop.icon_path
                                            && let Some(icon) = tex.load_icon_variant(ctx, assets, path, 75)
                                        {
                                            return Some(icon);
                                        }
                                        Some(tex.crop_icon(ctx, assets, Some(crop.id)))
                                    },
                                    choice::ChoiceRow {
                                        id: Id::new(("plant", crop.id)), classic: *classic,
                                        scrolled,
                                        name: &crop.display_name,
                                        desc: &crop.description,
                                        lock_reason: lock.as_deref(),
                                        detail: &detail,
                                        seasons_preferred: Some(preferred),
                                        enabled,
                                        selected: is_selected,
                                        scroll_align: (unlocked == Some(crop.id) || (unlocked.is_none() && scroll_pending && is_selected))
                                            .then_some(Align::Center),
                                    },
                                    |ui| info::draw_crop_hover(ui, world, zone, &stats, crop, staff, is_selected),
                                ) {
                                    picked = Some(Some(crop.id));
                                }
                            }
                        });
                });
            });
        },
    );

    if list_rendered && scroll_pending {
        ctx.data_mut(|data| data.insert_temp(Id::new(PALETTE_SESSION_ID), id));
    }
    if list_rendered && unlocked.is_some() { seeds::clear_focus(ctx); }
    if let Some(next_crop) = picked {
        if !zone.has_set_crop || zone.crop != next_crop {
            actions.set_farm_crop = Some((id, next_crop));
        }
        actions.submenu_select = true;
        actions.clicked_ui = true;
        state.show_crop_palette_for = None;
        clear_palette_session(ctx);
    } else if dismissed {
        state.show_crop_palette_for = None;
        clear_palette_session(ctx);
        actions.closed_menu = true;
    }
}
