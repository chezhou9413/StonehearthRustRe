use sh_assets::i18n as lang;
use super::skin;
use crate::{ui::UiActions, ui_assets::UiTextures, ui_game_skin::{SkinButtonStyle, VanillaBarStyle,
    WindowPosition, checkbox, game_window, skin_button_variant, skin_tab, vanilla_progress_bar}};
use crate::ui_farm::{ChoiceRow, draw_choice_row, list_mode};
use egui::{Color32, Context, pos2, vec2};
use sh_assets::{AssetDatabase, defs::planters::{Planters, Pot, PottedCrop}, i18n::resolve_text};
use sh_sim::{GameWorld, PlacedFurniture, PlayerCommand, planters::PlanterOrder};

//缺少翻译的品种显示产物名，面板不显示本地化表达式。
pub(crate) fn label(world: &GameWorld, d: &PottedCrop) -> String {
    let text = resolve_text(&d.name);
    if text.starts_with("i18n(") { world.resources.get(d.item).display_name.clone() } else { text }
}

//选中栽培容器后显示当前植株与等待执行的改种指令。
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
                   f: &PlacedFurniture, own: bool, defs: &Planters, pot: &Pot, classic: &mut bool, actions: &mut UiActions) {
    let state = f.planter.as_deref();
    let selected = state.map_or(pot.initial, |s| s.selected);
    let planted = state.and_then(|s| s.plant.as_ref());
    let title = assets.catalog.get(&f.uri).map_or_else(|| lang::tr("ui.hud.battery_plant").to_owned(), |v| v.display_name.clone());
    let mut open = true;
    let height = if pot.choices.is_empty() { 315.0 } else { (ctx.available_rect().height() - 100.0).clamp(460.0, 860.0) };
    game_window(ctx, tex, assets, "planter", title, vec2(552.0, height),
        WindowPosition::TitleDrag(pos2(20.0, 36.0)), &mut open, |ui, tex| {
            ui.spacing_mut().item_spacing = vec2(10.0, 6.0);
            let mut send = |order| actions.player_commands.push(PlayerCommand::Planter { furniture_id: f.id, order });
            if let Some(p) = planted {
                let d = &defs.crops[p.crop];
                let status = if p.stage + 1 == d.stages.len() { lang::tr("ui.hud.grow_up") } else { lang::tr("ui.hud.growing") };
                ui.strong(lang::trf("ui.hud.every_time_grandpa", &[format_args!("{}", label(world, d)),
                    format_args!("{status}"),
                    format_args!("{}", pot.yield_count)]));
                if let Some(tags) = &world.resources.get(d.item).meta.herb_properties {
                    ui.colored_label(Color32::LIGHT_GREEN, tags.as_ref());
                }
                let pollination = if p.pollinated_until > world.tick_count { lang::tr("ui.hud.pollination") } else { "" };
                let progress = lang::trf("ui.hud.phase_care", &[format_args!("{}", p.stage + 1),
                    format_args!("{}", d.stages.len()), format_args!("{:.1}", p.quality), format_args!("{pollination}")]);
                vanilla_progress_bar(ui, tex, assets, vec2(ui.available_width(), 28.0),
                    (p.stage + 1) as f32 / d.stages.len() as f32, VanillaBarStyle::Health, Some(&progress));
            } else {
                ui.label(lang::tr("ui.hud.yet_cultivated"));
            }
            if planted.map(|p| p.crop) != selected {
                let target = selected.map_or_else(|| lang::tr("ui.hud.empty_flowerpot").into(), |k| label(world, &defs.crops[k]));
                ui.label(lang::trf("ui.hud.waiting_processing", &[format_args!("{target}")]));
            }
            ui.add_enabled_ui(own && !f.should_restock, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let mut harvest = state.map_or(pot.harvest, |v| v.harvest);
                    let mut tend = state.map_or(pot.tending, |v| v.tend);
                    if checkbox(ui, tex, assets, lang::tr("ui.hud.automatic_harvest"), &mut harvest).changed() { send(PlanterOrder::Harvest(harvest)); }
                    if checkbox(ui, tex, assets, lang::tr("ui.hud.care_2"), &mut tend).changed() { send(PlanterOrder::Tend(tend)); }
                    if selected.is_some_and(|k| defs.crops[k].plant.is_some()) {
                        let mut whole = state.is_some_and(|v| v.whole);
                        if checkbox(ui, tex, assets, lang::tr("ui.hud.whole_harvest"), &mut whole).changed() { send(PlanterOrder::Whole(whole)); }
                    }
                });
                ui.horizontal(|ui| {
                    if pot.clear && ui.add_enabled_ui(selected.is_some(), |ui| skin_button_variant(ui, tex, assets,
                        lang::tr("ui.hud.empty_flowerpot"), vec2(155.0, 38.0), SkinButtonStyle::Metal)).inner.clicked() {
                        send(PlanterOrder::Select(None));
                    }
                    let stored = state.map_or(0, |s| s.stored.len());
                    let collect = lang::trf("ui.hud.check_out_accumulation", &[format_args!("{stored}"), format_args!("{}", pot.capacity)]);
                    if ui.add_enabled_ui(stored > 0, |ui| skin_button_variant(ui, tex, assets, &collect,
                        vec2(214.0, 38.0), SkinButtonStyle::Green)).inner.clicked() {
                        send(PlanterOrder::Collect);
                    }
                });
                if pot.choices.is_empty() { return; }
                //种子解锁状态和草药师等级分开显示，隐藏品种仍遵循探索规则。
                let mut choices = pot.choices.iter().filter_map(|&n| {
                    let crop = &defs.crops[n];
                    let enabled = world.can_select_planter_crop(f.owner, crop);
                    (enabled || !crop.hidden).then_some((n, enabled))
                }).collect::<Vec<_>>();
                let known = choices.iter().filter(|(_, enabled)| *enabled).count();
                let key = ui.id().with(("planter_filter", f.id));
                let mut filter = ui.data(|d| d.get_temp::<u8>(key)).unwrap_or(0);
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 20.0) / 3.0;
                    for (i, label, total) in [(0, "ui.hud.planter_all", choices.len()),
                        (1, "ui.hud.planter_known", known), (2, "ui.hud.planter_unknown", choices.len() - known)] {
                        let title = format!("{} ({total})", lang::tr(label));
                        if skin_tab(ui, tex, assets, &title, vec2(width, 32.0), i == filter).clicked() {
                            filter = i;
                            ui.data_mut(|d| d.insert_temp(key, filter));
                        }
                    }
                });
                choices.retain(|&(_, enabled)| filter == 0 || (filter == 1) == enabled);
                choices.sort_by_key(|&(n, enabled)| (!enabled, defs.crops[n].level));
                if list_mode(ui, classic) { actions.save_settings = true; }
                let list = ui.available_rect_before_wrap();
                skin::well(ui, tex, assets, list);
                skin::region(ui, list.shrink(10.0), |ui| {
                    let level = sh_sim::JobId::by_alias(&world.resources, &defs.job)
                        .and_then(|job| world.available_crafter_level(f.owner, job));
                    ui.spacing_mut().item_spacing.y = 2.0;
                    egui::ScrollArea::vertical().id_salt((f.id, filter, *classic)).auto_shrink([false; 2])
                        .show(ui, |ui| {
                            let scrolled = crate::ui_build_designer::scrolled_since_press(ui, ui.cursor().top());
                            for (n, enabled) in choices {
                                let d = &defs.crops[n];
                                if crop_row(ui, tex, assets, world, d, enabled, selected == Some(n), level, *classic, scrolled)
                                    && selected != Some(n) {
                                    send(PlanterOrder::Select(Some(n)));
                                }
                            }
                        });
                });
            });
        });
    if !open { actions.clear_selection = true; actions.closed_menu = true; }
}

//解锁状态决定能否改种，等级不足时保留品种并提示所需等级。
fn crop_row(ui: &mut egui::Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    d: &PottedCrop, enabled: bool, selected: bool, level: Option<u8>, classic: bool, scrolled: bool) -> bool {
    let item = world.resources.get(d.item);
    let tags = item.meta.herb_properties.as_deref().unwrap_or_default();
    let mut name = label(world, d);
    let rank = lang::trf("ui.hud.planter_level", &[format_args!("{}", d.level)]);
    let status = if !enabled { lang::tr("ui.hud.planter_unknown") }
        else if d.seed.is_some() { lang::tr("ui.hud.planter_seed") }
        else { lang::tr("ui.hud.planter_known") };
    let detail = format!("{rank} · {status}");
    let warn = !enabled || level.is_none_or(|v| v < d.level);
    //经典行只画标题和限制，药性放进标题以便直接比较。
    if classic {
        if !tags.is_empty() { name.push_str(&format!(" · {tags}")); }
        if !warn { name.push_str(&format!(" · {rank}")); }
        if !warn && d.seed.is_some() { name.push_str(&format!(" · {status}")); }
    }
    let row = ChoiceRow {
        id: egui::Id::new(("pot", &d.key)), classic, scrolled, name: &name,
        desc: tags, lock_reason: warn.then_some(detail.as_str()),
        detail: if warn { "" } else { &detail }, seasons_preferred: None,
        enabled, selected, scroll_align: None,
    };
    let ctx = ui.ctx().clone();
    draw_choice_row(ui, || tex.get_or_load_icon(&ctx, assets, item.icon_path.as_deref()?), row, |ui| {
        ui.strong(&item.display_name);
        if !tags.is_empty() { ui.colored_label(Color32::LIGHT_GREEN, tags); }
        ui.label(&detail);
        if !enabled {
            ui.label(lang::tr("ui.hud.planter_research"));
        } else if let Some(seed) = d.seed {
            ui.label(lang::trf("ui.hud.yes", &[format_args!("{}", world.resources.get(seed).display_name)]));
        }
    })
}
