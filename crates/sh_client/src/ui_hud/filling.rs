use crate::{ui::UiActions, ui_assets::UiTextures, ui_game_skin as skin};
use egui::{Context, ScrollArea, Ui, pos2, vec2};
use sh_assets::{AssetDatabase, i18n as lang};
use sh_sim::{CraftOrder, GameWorld, JobId, PlacedFurniture, PlayerCommand, ResolvedRecipe};
use std::sync::Arc;

//空设备列出能装填的配方，使用中的设备只显示本批进度。
pub(super) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
                   f: &PlacedFurniture, job: JobId, own: bool, actions: &mut UiActions) {
    if own && let Some(open) = crate::ui_mods::panels::takeover(ctx, tex, assets, world,
        "stonehearth:ui:filling", f.id, &f.uri, actions) {
        if !open { actions.clear_selection = true; }
        return;
    }
    let order = world.workshops[job.index()].orders.iter().find(|o| o.station() == Some(f.id));
    let title = &world.resources.get(world.resources.find(&f.uri).unwrap()).display_name;
    let height = if order.is_some() { 306.0 } else { 440.0 };
    let mut open = true;
    let style = &assets.ui.panels["stonehearth:ui:filling"].style;
    skin::game_window(ctx, tex, assets, "fill_station", title, style.size.map_or(vec2(416.0, height), Into::into),
        skin::WindowPosition::TitleDrag(style.position.map_or(pos2(20.0, 60.0), Into::into)), &mut open, |ui, tex| {
            if let Some(order) = order {
                if let Some(recipe) = world.workshop_recipe(f.owner, job, &order.recipe_id) {
                    batch(ui, tex, assets, world, order, recipe, own, actions);
                }
                return;
            }
            ui.label(lang::tr("ui.hud.fill_choice"));
            let queue = &world.workshops[job.index()];
            if queue.paused_for(f.owner, false) {
                ui.colored_label(egui::Color32::GOLD, lang::tr("ui.workshop.workshop_suspended_so_we_t"));
            }
            let (members, level) = world.job_staff_stats(f.owner, job);
            let stock = stock_counts(ui, world, f.owner);
            ScrollArea::vertical().id_salt(f.id).auto_shrink([false, false]).show(ui, |ui| {
                for recipe in world.workshop_recipes(f.owner, job).filter(|r| r.processes_at(&f.uri)) {
                    ui.separator();
                    ui.horizontal(|ui| {
                        let (icon, _) = ui.allocate_exact_size(vec2(42.0, 42.0), egui::Sense::hover());
                        super::skin::picture(ui, tex, assets, &recipe.icon_path, icon);
                        let width = (ui.available_width() - 92.0).max(80.0);
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            let count = recipe.produced_units(recipe.primary_item());
                            ui.strong(format!("{} × {count}", recipe.name)).on_hover_text(&recipe.description);
                            let color = if members == 0 || level < recipe.min_level { egui::Color32::GOLD } else { ui.visuals().text_color() };
                            ui.colored_label(color, format!("{} Lv.{} · {}", job.localized_label(), recipe.min_level,
                                process_time(world, recipe)));
                            for ing in &recipe.ingredients {
                                let n = world.ingredient_count(f.owner, ing, &stock);
                                let color = if n < ing.amount { egui::Color32::GOLD } else { ui.visuals().text_color() };
                                ui.colored_label(color, lang::trf("ui.hud.fill_ingredient", &[format_args!("{}", ing.label),
                                    format_args!("{}", ing.amount), format_args!("{n}")]));
                            }
                        });
                        ui.add_enabled_ui(own && f.reserved_by.is_none(), |ui| {
                            let label = if recipe.auto_refill(&world.resources) { "ui.hud.fill_repeat" } else { "ui.hud.fill_station" };
                            if skin::skin_button_variant(ui, tex, assets, lang::tr(label),
                                vec2(76.0, 36.0), skin::SkinButtonStyle::Green).clicked() {
                                actions.player_commands.push(PlayerCommand::FillStation { id: f.id, recipe_id: recipe.id.clone() });
                            }
                        });
                    });
                }
            });
        });
    if !open { actions.clear_selection = true; actions.closed_menu = true; }
}

//乳酪熟成、发酵等连续工序按当前环境合计加工时长，不提前消耗随机数。
fn process_time(world: &GameWorld, recipe: &ResolvedRecipe) -> String {
    let (mut min, mut max) = (0.0, 0.0);
    for stage in &recipe.unattended_times {
        let factor = stage.multiplier(world.biome, world.season, world.weather);
        if factor == 0.0 { return lang::tr("sim.work_supplies.s_closed_during_season_s").into(); }
        let [base, jitter] = stage.hours;
        min += base * factor;
        max += (base + jitter) * factor;
    }
    let hours = if max == min { format!("{min:.1}") } else { format!("{min:.1}–{max:.1}") };
    lang::trf("ui.hud.fill_time", &[format_args!("{}", recipe.unattended_times.len()), format_args!("{hours}")])
}

//同一面板共用最近半秒的实物计数，不随绘制帧率重复扫描仓库。
fn stock_counts(ui: &Ui, world: &GameWorld, owner: u8) -> Arc<Vec<u32>> {
    let key = ui.id().with(("station_stock", owner));
    let at = world.tick_count / 10;
    ui.data_mut(|data| {
        if let Some((tick, counts)) = data.get_temp::<(u64, Arc<Vec<u32>>)>(key) && tick == at { return counts; }
        let counts = Arc::new(world.physical_stock(owner));
        data.insert_temp(key, (at, counts.clone()));
        counts
    })
}

//自动加工与交付由工坊结算，取消本台的连续装填后可改选产品。
fn batch(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, order: &CraftOrder,
         recipe: &ResolvedRecipe, own: bool, actions: &mut UiActions) {
    ui.strong(format!("{} × {}", recipe.name, recipe.produced_units(recipe.primary_item())));
    let fraction = order.station_progress(world.tick_count);
    let pct = format!("{:.0}%", fraction * 100.0);
    let caption = if let Some(stage) = order.unattended_stage() {
        format!("{stage}/{} · {pct}", recipe.unattended_times.len())
    } else { pct };
    skin::vanilla_progress_bar(ui, tex, assets, vec2(ui.available_width(), 26.0),
        fraction, skin::VanillaBarStyle::Meter, Some(&caption));
    let key = ui.id().with("station_status");
    let stamp = (order.id, world.tick_count / 10);
    let status = ui.data_mut(|data| {
        if let Some((at, text)) = data.get_temp::<((u32, u64), String)>(key) && at == stamp { return text; }
        let text = world.order_status(order, recipe, &world.workshop_stock(order.owner)).0;
        data.insert_temp(key, (stamp, text.clone()));
        text
    });
    ui.label(status);
    let repeat = order.requested_bench.is_some() && recipe.auto_refill(&world.resources);
    if repeat { ui.label(lang::tr("ui.hud.fill_repeat_hint")); }
    let label = if repeat { "ui.hud.fill_stop" } else { "ui.hud.fill_cancel" };
    if own && order.requested_bench.is_some() && (repeat || !order.awaiting_final_pickup())
        && skin::skin_button_variant(ui, tex, assets, lang::tr(label),
            vec2(142.0, 34.0), skin::SkinButtonStyle::Warn).clicked() {
        actions.player_commands.push(PlayerCommand::CraftQueueOp { job_idx: recipe.job.index(), op: 3, order_id: order.id });
    }
}
