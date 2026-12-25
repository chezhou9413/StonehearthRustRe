use sh_assets::i18n as lang;
use crate::{ui::UiActions, ui_assets::UiTextures, ui_game_skin::{WindowPosition, game_window}};
use egui::{Context, pos2, vec2};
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
                   f: &PlacedFurniture, own: bool, defs: &Planters, pot: &Pot, actions: &mut UiActions) {
    let state = f.planter.as_deref();
    let selected = state.map_or(pot.initial, |s| s.selected);
    let planted = state.and_then(|s| s.plant.as_ref());
    let title = assets.catalog.get(&f.uri).map_or_else(|| lang::tr("ui.hud.battery_plant").to_owned(), |v| v.display_name.clone());
    let mut open = true;
    let height = (ctx.available_rect().height() - 152.0).clamp(260.0, 440.0);
    game_window(ctx, tex, assets, "planter", title, vec2(400.0, height),
        WindowPosition::TitleDrag(pos2(20.0, 60.0)), &mut open, |ui, tex| {
            let mut send = |order| actions.player_commands.push(PlayerCommand::Planter { furniture_id: f.id, order });
            if let Some(p) = planted {
                let d = &defs.crops[p.crop];
                let status = if p.stage + 1 == d.stages.len() { lang::tr("ui.hud.grow_up") } else { lang::tr("ui.hud.growing") };
                ui.strong(lang::trf("ui.hud.every_time_grandpa", &[format_args!("{}", label(world, d)),
                    format_args!("{status}"),
                    format_args!("{}", pot.yield_count)]));
                let pollination = if p.pollinated_until > world.tick_count { lang::tr("ui.hud.pollination") } else { "" };
                ui.add(egui::ProgressBar::new((p.stage + 1) as f32 / d.stages.len() as f32)
                    .text(lang::trf("ui.hud.phase_care", &[format_args!("{}", p.stage + 1),
                        format_args!("{}", d.stages.len()),
                        format_args!("{:.1}", p.quality),
                        format_args!("{pollination}")])));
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
                    if ui.checkbox(&mut harvest, lang::tr("ui.hud.automatic_harvest")).changed() { send(PlanterOrder::Harvest(harvest)); }
                    if ui.checkbox(&mut tend, lang::tr("ui.hud.care_2")).changed() { send(PlanterOrder::Tend(tend)); }
                    if selected.is_some_and(|k| defs.crops[k].plant.is_some()) {
                        let mut whole = state.is_some_and(|v| v.whole);
                        if ui.checkbox(&mut whole, lang::tr("ui.hud.whole_harvest")).changed() { send(PlanterOrder::Whole(whole)); }
                    }
                });
                ui.horizontal(|ui| {
                    if pot.clear && ui.add_enabled(selected.is_some(), egui::Button::new(lang::tr("ui.hud.empty_flowerpot"))).clicked() {
                        send(PlanterOrder::Select(None));
                    }
                    let stored = state.map_or(0, |s| s.stored.len());
                    if ui.add_enabled(stored > 0, egui::Button::new(lang::trf("ui.hud.check_out_accumulation", &[format_args!("{stored}"), format_args!("{}", pot.capacity)]))).clicked() {
                        send(PlanterOrder::Collect);
                    }
                });
                if pot.choices.is_empty() { return; }
                ui.separator();
                egui::ScrollArea::vertical().id_salt(f.id).show(ui, |ui| {
                    for &n in &pot.choices {
                        let d = &defs.crops[n];
                        ui.horizontal(|ui| {
                            if let Some(icon) = world.resources.get(d.item).icon_path.as_deref()
                                .and_then(|path| tex.get_or_load_icon(ctx, assets, path)) {
                                ui.image((icon.id(), vec2(25.0, 25.0)));
                            }
                            let mut text = lang::trf("ui.hud.levels_2", &[format_args!("{}", label(world, d)), format_args!("{}", d.level)]);
                            if world.crop_known(f.owner, &d.key) {
                                text.push_str(lang::tr("ui.hud.got"));
                            } else if let Some(seed) = d.seed {
                                text.push_str(&lang::trf("ui.hud.yes", &[format_args!("{}", world.resources.get(seed).display_name)]));
                            }
                            if ui.selectable_label(selected == Some(n), text).clicked() && selected != Some(n) {
                                send(PlanterOrder::Select(Some(n)));
                            }
                        });
                    }
                });
            });
        });
    if !open { actions.clear_selection = true; actions.closed_menu = true; }
}
