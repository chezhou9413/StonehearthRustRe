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
    let title = assets.catalog.get(&f.uri).map_or_else(|| "鱼笼".to_owned(), |v| v.display_name.clone());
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
                    let (kind, count) = spec.unit.expect("资源堆已校验");
                    rows.insert((kind, f.quality, f.maker), usize::from(count));
                }
                let count = rows.values().sum::<usize>();
                ui.label(format!("剩余 {count} 件  ·  每次取出 {} 件", spec.rate));
                egui::ScrollArea::vertical().id_salt(f.id).max_height(112.0).show(ui, |ui| {
                    for ((kind, quality, maker), amount) in rows {
                        let grade = super::item::description(quality, w.maker_name(maker));
                        ui.label(format!("{} ×{amount}  ·  {grade}", w.resources.get(kind).display_name));
                    }
                });
                ui.horizontal(|ui| {
                    if f.opening_pile() {
                        ui.label(if f.reserved_by.is_some() { "正在拆取" } else { "等待工人" });
                        if ui.add_enabled(own, egui::Button::new("停止拆取")).clicked() { send(Order::CancelUnpack); }
                    } else {
                        let can = own && !f.should_restock && f.reserved_by.is_none();
                        if ui.add_enabled(can, egui::Button::new("取一批")).clicked() { send(Order::Unpack { all: false }); }
                        if ui.add_enabled(can, egui::Button::new("全部拆开")).clicked() { send(Order::Unpack { all: true }); }
                    }
                });
            } else if let Some(species) = d.aquatic.iter().find(|s| s.captive == f.uri) {
                let height = f32::from(species.stages[0].height) * 0.001;
                ui.label(format!("需要至少 {height:.1} 格水深，离水会窒息。"));
                ui.label("放生后鱼会在水中游动，产下的鱼卵可采集或留待孵化。");
                if ui.add_enabled(own && f.reserved_by.is_none() && f.building_id.is_none(), egui::Button::new("放生")).clicked() {
                    send(Order::ReleaseAquatic);
                    actions.clear_selection = true;
                }
            } else if let Some(t) = f.fish_trap() {
                let [min, low, high] = d.fishing[&f.uri].volumes;
                let state = if t.volume >= high { "丰富" } else if t.volume >= low { "适中" } else { "偏少" };
                ui.label(format!("有效水量  {} · {state}", t.volume));
                if t.conflicts != 0 { ui.label(format!("与 {} 个鱼笼分摊水量", t.conflicts)); }
                let ready = t.due.is_some_and(|n| w.tick_count >= n);
                match t.due {
                    None => { ui.label(format!("水量不足，超过 {min} 后开始捕捞")); }
                    Some(_) if ready => { ui.label("已有收获，等待捕兽师收笼"); }
                    Some(n) => { ui.label(format!("预计还需 {:.1} 小时", left(n))); }
                }
                ui.separator();
                let mut capture = t.capture;
                if ui.add_enabled(own && !ready, egui::Checkbox::new(&mut capture, "活捉鱼类")).changed() {
                    send(Order::Capture(capture));
                }
                if ui.add_enabled(own, egui::Button::new("撤除鱼笼")).clicked() {
                    send(Order::Remove);
                    actions.clear_selection = true;
                }
            } else if let Some(sh_sim::activities::Activity::Recover { ready, .. }) = f.activity.as_deref() {
                ui.label(format!("恢复中，预计剩余 {:.1} 小时", left(*ready)));
            } else if let Some(rows) = d.refits.get(&f.uri) {
                if let Some(sh_sim::activities::Activity::Variant(n)) = f.activity.as_deref() {
                    ui.label(resolve_text(&rows[*n].label));
                    return;
                }
                if let Some(n) = f.refit() {
                    let opt = &rows[n];
                    let name = resolve_text(&opt.label);
                    ui.label(format!("当前任务  {name}"));
                    if let Some(c) = w.citizens.iter().find(|c| Some(c.id) == f.reserved_by) {
                        ui.label(format!("{} 正在处理", c.name));
                    } else {
                        ui.label("等待工人和材料");
                    }
                    if ui.add_enabled(own, egui::Button::new("取消任务")).clicked() { send(Order::Refit(None)); }
                }
                egui::ScrollArea::vertical().id_salt(f.id).show(ui, |ui| {
                    for (n, opt) in rows.iter().enumerate() {
                        if opt.door.is_some() && opt.door == f.gate_closed { continue; }
                        let label = resolve_text(&opt.label);
                        let inputs = opt.materials.iter().map(|&k| w.resources.get(k).display_name.as_str())
                            .collect::<Vec<_>>().join("、");
                        let roles = opt.jobs.iter().filter_map(|key| sh_sim::JobId::by_alias(&w.resources, key))
                            .map(|j| j.localized_label()).collect::<Vec<_>>().join("、");
                        let role = if roles.is_empty() { "工人" } else { &roles };
                        let text = if inputs.is_empty() { role.to_owned() } else { format!("{role} · 需要一件材料\n{inputs}") };
                        if ui.add_enabled(own && f.refit() != Some(n), egui::Button::new(label)).on_hover_text(text).clicked() {
                            send(Order::Refit(Some(n)));
                        }
                    }
                });
            } else if let Some(g) = d.research.get(&f.uri) {
                let (mode, stage, used, ready) = f.study_state();
                let m = &g.modes[mode];
                ui.label(format!("剩余使用次数  {} / {}", g.uses - used, g.uses));
                ui.label(format!("研究进度  {} / {}", stage + 1, m.stages.len()));
                if ready > w.tick_count { ui.label(format!("下次研究还需 {:.1} 小时", left(ready))); }
                else if f.reserved_by.is_some() { ui.label("正在研究"); }
                else if let Some(job) = sh_sim::JobId::by_alias(&w.resources, &m.job) {
                    ui.label(format!("等待 {} 级以上的{}", m.level, job.localized_label()));
                }
                ui.separator();
                ui.add_enabled_ui(own && stage == 0 && f.reserved_by.is_none(), |ui| {
                    for (k, item) in g.modes.iter().enumerate() {
                        let label = format!("{} · {} 级", resolve_text(&item.label), item.level);
                        if ui.selectable_label(mode == k, label).clicked() && mode != k { send(Order::Study(k)); }
                    }
                });
            } else if let Some(t) = d.training.get(&f.uri) {
                let hp = f.training_health(t.health);
                let ratio = f32::from(hp) / f32::from(t.health);
                ui.add(egui::ProgressBar::new(ratio).text(format!("耐久  {hp} / {}", t.health)));
                if ratio * 100.0 < f32::from(t.disable) { ui.label("暂停训练，等待工程师修复"); }
                else if let Some(c) = w.citizens.iter().find(|c| Some(c.id) == f.reserved_by) {
                    ui.label(format!("{} 正在使用", c.name));
                } else { ui.label("空闲"); }
                ui.separator();
                for (key, level) in &t.jobs {
                    if let Some(job) = sh_sim::JobId::by_alias(&w.resources, key) {
                        ui.label(format!("{} · {} 级及以下", job.localized_label(), level));
                    }
                }
            }
        });
    if !open { actions.clear_selection = true; actions.closed_menu = true; }
}
