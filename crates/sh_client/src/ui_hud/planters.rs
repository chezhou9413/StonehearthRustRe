use crate::{ui::UiActions, ui_assets::UiTextures, ui_game_skin::{WindowPosition, game_window}};
use egui::{Context, pos2, vec2};
use sh_assets::{AssetDatabase, defs::planters::{Planters, Pot, PottedCrop}, i18n::resolve_text};
use sh_sim::{GameWorld, PlacedFurniture, PlayerCommand, planters::PlanterOrder};

//缺少翻译的品种显示产物名，面板不显示本地化表达式。
fn label(world: &GameWorld, d: &PottedCrop) -> String {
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
    let title = assets.catalog.get(&f.uri).map_or_else(|| "盆栽".to_owned(), |v| v.display_name.clone());
    let mut open = true;
    let height = (ctx.available_rect().height() - 152.0).clamp(260.0, 440.0);
    game_window(ctx, tex, assets, "planter", title, vec2(400.0, height),
        WindowPosition::TitleDrag(pos2(20.0, 60.0)), &mut open, |ui, tex| {
            let mut send = |order| actions.player_commands.push(PlayerCommand::Planter { furniture_id: f.id, order });
            if let Some(p) = planted {
                let d = &defs.crops[p.crop];
                let status = if p.stage + 1 == d.stages.len() { "成熟" } else { "生长中" };
                ui.strong(format!("{} · {status}　每次 {} 份", label(world, d), pot.yield_count));
                let pollination = if p.pollinated_until > world.tick_count { " · 已授粉" } else { "" };
                ui.add(egui::ProgressBar::new((p.stage + 1) as f32 / d.stages.len() as f32)
                    .text(format!("阶段 {}/{}　照料 {:.1}/5{pollination}", p.stage + 1, d.stages.len(), p.quality)));
            } else {
                ui.label("尚未种植");
            }
            if planted.map(|p| p.crop) != selected {
                let target = selected.map_or_else(|| "清空花盆".into(), |k| label(world, &defs.crops[k]));
                ui.label(format!("等待处理 · {target}"));
            }
            ui.add_enabled_ui(own && !f.should_restock, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let mut harvest = state.map_or(pot.harvest, |v| v.harvest);
                    let mut tend = state.map_or(pot.tending, |v| v.tend);
                    if ui.checkbox(&mut harvest, "自动采收").changed() { send(PlanterOrder::Harvest(harvest)); }
                    if ui.checkbox(&mut tend, "照料").changed() { send(PlanterOrder::Tend(tend)); }
                    if selected.is_some_and(|k| defs.crops[k].plant.is_some()) {
                        let mut whole = state.is_some_and(|v| v.whole);
                        if ui.checkbox(&mut whole, "整株采收").changed() { send(PlanterOrder::Whole(whole)); }
                    }
                });
                ui.horizontal(|ui| {
                    if pot.clear && ui.add_enabled(selected.is_some(), egui::Button::new("清空花盆")).clicked() {
                        send(PlanterOrder::Select(None));
                    }
                    let stored = state.map_or(0, |s| s.stored.len());
                    if ui.add_enabled(stored > 0, egui::Button::new(format!("取出积存 {stored}/{}", pot.capacity))).clicked() {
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
                            let mut text = format!("{}  ·  {} 级", label(world, d), d.level);
                            if world.crop_known(f.owner, &d.key) {
                                text.push_str("  ·  已掌握");
                            } else if let Some(seed) = d.seed {
                                text.push_str(&format!("  ·  需 {}", world.resources.get(seed).display_name));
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
