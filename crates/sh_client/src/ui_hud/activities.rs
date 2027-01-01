use sh_assets::i18n::{self as lang, ExpectText as _};
use crate::{ui::UiActions, ui_assets::UiTextures, ui_game_skin::{WindowPosition, game_window}};
use egui::{Context, pos2, vec2};
use sh_assets::{AssetDatabase, i18n::resolve_text};
use sh_sim::{GameWorld, PlacedFurniture, PlayerCommand, activities::Order, calendar::{FIXED_TICK_DT, SIM_SECONDS_PER_HOUR}};

//选择设施时只读服务端进度，切换模式和拆除通过联机命令处理。
pub(super) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, w: &GameWorld,
                   f: &PlacedFurniture, own: bool, actions: &mut UiActions) {
    let d = &w.resources.activities;
    let mut open = true;
    let left = |n: u64| n.saturating_sub(w.tick_count) as f32 * FIXED_TICK_DT / SIM_SECONDS_PER_HOUR;
    let title = assets.catalog.get(&f.uri).map_or_else(|| lang::tr("ui.hud.fish_cages").to_owned(), |v| v.display_name.clone());
    let mut send = |order| actions.player_commands.push(PlayerCommand::Activity { furniture_id: f.id, order });
    game_window(ctx, tex, assets, "facility_activity", title, vec2(364.0, 242.0),
        WindowPosition::TitleDrag(pos2(20.0, 60.0)), &mut open, |ui, _| {
            if let Some(spec) = d.piles.get(&f.uri) {
                let mut rows = std::collections::BTreeMap::new();
                if let Some(items) = w.pile_contents(f) {
                    for item in items {
                        *rows.entry((item.resource_id(), item.quality, item.maker)).or_insert(0usize) += 1;
                    }
                } else {
                    let (kind, count) = spec.unit.expect_text("ui.hud.resource_stack_verified");
                    rows.insert((kind, f.quality, f.maker), usize::from(count));
                }
                let count = rows.values().sum::<usize>();
                ui.label(lang::trf("ui.hud.remaining_items_every_time_take", &[format_args!("{count}"), format_args!("{}", spec.rate)]));
                egui::ScrollArea::vertical().id_salt(f.id).max_height(112.0).show(ui, |ui| {
                    for ((kind, quality, maker), amount) in rows {
                        let grade = super::item::description(quality, w.maker_name(maker));
                        ui.label(format!("{} ×{amount}  ·  {grade}", w.resources.get(kind).display_name));
                    }
                });
                ui.horizontal(|ui| {
                    if f.opening_pile() {
                        ui.label(if f.reserved_by.is_some() { lang::tr("ui.hud.ripping") } else { lang::tr("ui.hud.waiting_workers") });
                        if ui.add_enabled(own, egui::Button::new(lang::tr("ui.hud.stop_taking_away"))).clicked() { send(Order::CancelUnpack); }
                    } else {
                        let can = own && !f.should_restock && f.reserved_by.is_none();
                        if ui.add_enabled(can, egui::Button::new(lang::tr("ui.hud.take_batch"))).clicked() { send(Order::Unpack { all: false }); }
                        if ui.add_enabled(can, egui::Button::new(lang::tr("ui.hud.open_them_all_up"))).clicked() { send(Order::Unpack { all: true }); }
                    }
                });
            } else if let Some(species) = d.aquatic.iter().find(|s| s.captive == f.uri) {
                let height = f32::from(species.stages[0].height) * 0.001;
                ui.label(lang::trf("ui.hud.least_s_deep_s_suffocating", &[format_args!("{height:.1}")]));
                ui.label(lang::tr("ui.hud.once_released_fish_will_move"));
                if ui.add_enabled(own && f.reserved_by.is_none() && f.building_id.is_none(), egui::Button::new(lang::tr("ui.hud.let_him_go"))).clicked() {
                    send(Order::ReleaseAquatic);
                    actions.clear_selection = true;
                }
            } else if let Some(t) = f.fishery() {
                let [min, low, high] = d.fishing[&f.uri].volumes;
                let state = if t.volume >= high { lang::tr("ui.hud.rich") } else if t.volume >= low { lang::tr("ui.hud.medium") } else { lang::tr("ui.hud.less") };
                ui.label(lang::trf("ui.hud.effective_quantity_water", &[format_args!("{}", t.volume), format_args!("{state}")]));
                if t.conflicts != 0 { ui.label(lang::trf("ui.hud.fish_cage_shares_amount_water", &[format_args!("{}", t.conflicts)])); }
                let ready = t.due.is_some_and(|n| w.tick_count >= n);
                match t.due {
                    None => { ui.label(lang::trf("ui.hud.inadequate_water_excess_then_we", &[format_args!("{min}")])); }
                    Some(_) if ready => { ui.label(lang::tr("ui.hud.we_ve_got_something_we")); }
                    Some(n) => { ui.label(lang::trf("ui.hud.s_expected_necessary_hours", &[format_args!("{:.1}", left(n))])); }
                }
                ui.separator();
                let choices = &d.fishing[&f.uri].lures;
                if choices.is_empty() {
                    let mut capture = t.capture;
                    if ui.add_enabled(own && !ready, egui::Checkbox::new(&mut capture, lang::tr("ui.hud.alive_fish"))).changed() {
                        send(Order::Capture(capture));
                    }
                } else {
                    ui.add_enabled_ui(own && f.reserved_by.is_none(), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for (index, name) in choices.iter().enumerate() {
                                if ui.selectable_label(usize::from(t.lure) == index, resolve_text(name)).clicked() {
                                    send(Order::Lure(index as u8));
                                }
                            }
                        });
                    });
                }
                if !t.installed && ui.add_enabled(own, egui::Button::new(lang::tr("ui.hud.pull_out_fish_cage"))).clicked() {
                    send(Order::Remove);
                    actions.clear_selection = true;
                }
            } else if let Some(def) = d.fishing.get(&f.uri) {
                ui.label(lang::trf("ui.hud.bank_water", &[format_args!("{}", def.bank_radius)]));
            } else if let Some(sh_sim::activities::Activity::Recover { ready, .. }) = f.activity.as_deref() {
                ui.label(lang::trf("ui.hud.recovery_under_way_projected_surplus", &[format_args!("{:.1}", left(*ready))]));
            } else if let Some(rows) = d.refits.get(&f.uri) {
                let materials = |opt: &sh_assets::activities::Refit| opt.materials.iter()
                    .map(|&k| w.resources.get(k).display_name.as_str()).collect::<Vec<_>>().join(lang::tr("ui.common.list_separator"));
                let workers = |opt: &sh_assets::activities::Refit| {
                    if opt.jobs.is_empty() { return lang::tr("ui.hud.worker").to_owned(); }
                    opt.jobs.iter().filter_map(|key| sh_sim::JobId::by_alias(&w.resources, key))
                        .map(|j| j.localized_label()).collect::<Vec<_>>().join(lang::tr("ui.common.list_separator"))
                };
                if let Some(sh_sim::activities::Activity::Variant(n)) = f.activity.as_deref() {
                    ui.label(resolve_text(&rows[*n].label));
                    return;
                }
                if let Some(n) = f.refit() {
                    let opt = &rows[n];
                    let name = resolve_text(&opt.label);
                    ui.label(lang::trf("ui.hud.current_task", &[format_args!("{name}")]));
                    if let Some(c) = f.reserved_by.and_then(|id| w.citizens.by_id(id)) {
                        ui.label(lang::trf("ui.hud.processing", &[format_args!("{}", c.name)]));
                    } else if !opt.materials.is_empty() && opt.materials.iter().all(|&k| w.physical_units(f.owner, k) == 0) {
                        ui.colored_label(egui::Color32::from_rgb(255, 207, 103),
                            lang::trf("ui.hud.missing_refit_material", &[format_args!("{}", materials(opt))]));
                    } else {
                        ui.label(lang::trf("ui.hud.waiting_refit_worker", &[format_args!("{}", workers(opt))]));
                    }
                    if ui.add_enabled(own, egui::Button::new(lang::tr("ui.hud.cancel_tasks"))).clicked() { send(Order::Refit(None)); }
                }
                egui::ScrollArea::vertical().id_salt(f.id).show(ui, |ui| {
                    for (n, opt) in rows.iter().enumerate() {
                        if f.refit() == Some(n) || opt.door.is_some() && opt.door == f.gate_closed { continue; }
                        let label = resolve_text(&opt.label);
                        let role = workers(opt);
                        let text = if opt.materials.is_empty() { role } else {
                            lang::trf("ui.hud.we_need_piece_material", &[format_args!("{role}"), format_args!("{}", materials(opt))])
                        };
                        if ui.add_enabled(own, egui::Button::new(label)).on_hover_text(text).clicked() {
                            send(Order::Refit(Some(n)));
                        }
                    }
                });
            } else if let Some(g) = d.research.get(&f.uri) {
                let (mode, stage, used, ready) = f.study_state();
                let m = &g.modes[mode];
                ui.label(lang::trf("ui.hud.number_remaining_uses", &[format_args!("{}", g.uses - used), format_args!("{}", g.uses)]));
                ui.label(lang::trf("ui.hud.progress_research", &[format_args!("{}", stage + 1), format_args!("{}", m.stages.len())]));
                if ready > w.tick_count { ui.label(lang::trf("ui.hud.we_ll_have_do_next", &[format_args!("{:.1}", left(ready))])); }
                else if f.reserved_by.is_some() { ui.label(lang::tr("ui.hud.s_working")); }
                else if let Some(job) = sh_sim::JobId::by_alias(&w.resources, &m.job) {
                    ui.label(lang::trf("ui.hud.wait_above_level", &[format_args!("{}", m.level), format_args!("{}", job.localized_label())]));
                }
                ui.separator();
                ui.add_enabled_ui(own && stage == 0 && f.reserved_by.is_none(), |ui| {
                    for (k, item) in g.modes.iter().enumerate() {
                        let label = lang::trf("ui.hud.level", &[format_args!("{}", resolve_text(&item.label)), format_args!("{}", item.level)]);
                        if ui.selectable_label(mode == k, label).clicked() && mode != k { send(Order::Study(k)); }
                    }
                });
            } else if let Some(t) = d.training.get(&f.uri) {
                let hp = f.training_health(t.health);
                let ratio = f32::from(hp) / f32::from(t.health);
                ui.add(egui::ProgressBar::new(ratio).text(lang::trf("ui.hud.long_time", &[format_args!("{hp}"), format_args!("{}", t.health)])));
                if ratio * 100.0 < f32::from(t.disable) { ui.label(lang::tr("ui.hud.training_suspended_pending_rehabilitation_engine")); }
                else if let Some(c) = f.reserved_by.and_then(|id| w.citizens.by_id(id)) {
                    ui.label(lang::trf("ui.hud.use", &[format_args!("{}", c.name)]));
                } else { ui.label(lang::tr("ui.hud.idle")); }
                ui.separator();
                for (key, level) in &t.jobs {
                    if let Some(job) = sh_sim::JobId::by_alias(&w.resources, key) {
                        ui.label(lang::trf("ui.hud.level_below", &[format_args!("{}", job.localized_label()), format_args!("{}", level)]));
                    }
                }
            }
        });
    if !open { actions.clear_selection = true; actions.closed_menu = true; }
}
