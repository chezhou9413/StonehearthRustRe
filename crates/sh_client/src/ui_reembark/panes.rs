use super::{CARGO_LIMIT, Cargo, CrewPicker, UiActions, UiTextures, skin};
use crate::ui_build_designer::{card_clicked, scrolled_since_press};
use crate::ui_game_skin::{SkinButtonStyle, hover_sound, selection_frame, skin_button_variant};
use crate::ui_hud::item;
use egui::{Align2, Color32, Rect, Sense, Ui, Vec2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::reembark::{GOLD_BAG, GOLD_PER_BAG, cargo_talisman};
use sh_sim::{Citizen, CraftOutput, GameWorld};

const GOLD: Color32 = Color32::from_rgb(255, 192, 0);

//左右两栏固定标题，滚动时始终显示可用量和装载上限。
fn panel(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, area: Rect, side: usize, summary: &str) -> Rect {
    let width = (area.width() - 59.0) * 0.5;
    let rect = Rect::from_min_size(area.min + vec2((width + 59.0) * side as f32, 0.0), vec2(width, area.height()));
    skin::well(ui, tex, assets, rect);
    let inner = rect.shrink2(vec2(12.0, 11.0));
    let header = inner.with_max_y(inner.top() + 28.0);
    skin::fitted_caption(ui, header, Align2::LEFT_CENTER, summary, 17.0, 13.0, GOLD);
    inner.with_min_y(header.bottom() + 3.0)
}

//左右箭头与快捷操作每次只移动一人或一件。
fn arrows(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, area: Rect, enabled: [bool; 2], full: bool, actions: &mut UiActions,
) -> Option<usize> {
    let mut transfer = None;
    let r = Rect::from_center_size(area.center(), vec2(47.0, 106.0));
    skin::region(ui, r, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        for (side, (style, icon, help)) in [
            (SkinButtonStyle::Green, "right", "加入远征队"),
            (SkinButtonStyle::Red, "left", "移回城镇"),
        ].into_iter().enumerate() {
            ui.add_enabled_ui(enabled[side], |ui| {
                let button = skin_button_variant(ui, tex, assets, "", vec2(47.0, 49.0), style);
                let path = format!("stonehearth/ui/root/css/images/numeric/{icon}_arrow.png");
                if let Some(pic) = tex.get_or_load_icon(ui.ctx(), assets, &path) {
                    let tint = if ui.is_enabled() { Color32::WHITE } else { Color32::GRAY };
                    skin::icon(ui, &pic, button.rect.shrink(12.0), tint);
                }
                hover_sound(&button, actions);
                if button.clicked() { transfer = Some(side); }
                let reason = if side == 1 { "请先选择要移回的居民或物品" }
                    else if full { "已达上限，请先从右侧移回一项" } else { "请先在左侧选择一项" };
                button.on_hover_text(help).on_disabled_hover_text(reason);
            });
        }
    });
    transfer
}

//未滚动且在可见格子上松开才触发选择或快移，保留键盘激活。
fn item_activated(response: &egui::Response, scrolled: bool) -> (bool, bool) {
    let primary = card_clicked(response, scrolled);
    let secondary = !scrolled && response.secondary_clicked()
        && response.interact_pointer_pos().is_some_and(|p| response.interact_rect.contains(p));
    (primary || secondary, secondary || (primary && response.double_clicked()))
}

impl CrewPicker {
    //居民名册显示职业、等级及心智、体魄、精神三项属性。
    pub(super) fn people_pane(
        &mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, people: &[&Citizen],
        limit: usize, area: Rect, actions: &mut UiActions,
    ) {
        let used = self.citizens.len();
        let mut quick = None;
        for side in 0..2 {
            let summary = if side == 0 { format!("城镇可用居民 · {} 人", people.len() - used) }
                else { format!("远征队成员 · {used} / {limit} 人") };
            let rect = panel(ui, tex, assets, area, side, &summary);
            skin::region(ui, rect, |ui| {
                egui::ScrollArea::vertical().id_salt(("crew_members", side)).auto_shrink([false, false]).show_viewport(ui, |ui, view| {
                    let scrolled = scrolled_since_press(ui, view.top());
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for &c in people {
                        if self.citizens.contains(&c.id) != (side == 1) { continue; }
                        let (_, r) = ui.allocate_space(vec2(ui.available_width(), 46.0));
                        if !ui.is_rect_visible(r) { continue; }
                        let response = ui.interact(r, ui.id().with(("crew", side, c.id)), Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if self.selected_people[side] == Some(c.id) {
                            ui.painter().rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(143, 120, 70, 153));
                        } else if response.hovered() {
                            ui.painter().rect_filled(r, 0.0, Color32::from_white_alpha(28));
                        }
                        let cell = |x, w| Rect::from_min_size(r.min + vec2(x, 0.0), vec2(w, r.height()));
                        skin::caption(ui, cell(3.0, 55.0), Align2::CENTER_CENTER, &format!("等级 {}", c.job_level), 15.0, GOLD);
                        skin::picture(ui, tex, assets, world.job_icon(c), cell(60.0, 40.0).shrink2(vec2(0.0, 3.0)));
                        skin::fitted_caption(ui, cell(106.0, r.width() - 231.0), Align2::LEFT_CENTER, &c.name, 20.0, 13.0, Color32::WHITE);
                        for (index, (val, color)) in [(c.mind, Color32::from_rgb(255, 208, 73)),
                            (c.body, Color32::from_rgb(248, 103, 82)), (c.spirit, Color32::from_rgb(54, 200, 255))].into_iter().enumerate() {
                            let x = r.width() - 118.0 + 39.0 * index as f32;
                            if index > 0 { skin::caption(ui, cell(x - 8.0, 9.0), Align2::CENTER_CENTER, "/", 16.0, GOLD); }
                            skin::caption(ui, cell(x, 30.0), Align2::CENTER_CENTER, &val.to_string(), 18.0, color);
                        }
                        let (selected, fast) = item_activated(&response, scrolled);
                        if selected {
                            self.selected_people[side] = Some(c.id);
                            actions.small_click = true;
                            self.notice = None;
                            if fast { quick = Some(side); }
                        }
                        response.on_hover_text(format!("{} · {}  等级 {}", c.name, world.job_label(c), c.job_level));
                    }
                });
            });
        }
        let enabled = [used < limit && self.selected_people[0].is_some(), self.selected_people[1].is_some()];
        if quick == Some(0) && used >= limit { self.notice = Some(format!("远征队已满，最多可选 {limit} 名居民")); }
        if let Some(side) = arrows(ui, tex, assets, area, enabled, used >= limit, actions).or(quick).filter(|&s| enabled[s]) {
            self.notice = None;
            let id = self.selected_people[side].take().unwrap();
            if side == 0 { self.citizens.push(id); }
            else { self.citizens.retain(|&c| c != id); }
            actions.small_click = true;
        }
    }

    //同一品质的格子在左右两栏分摊库存，箭头可以连续点击到移完为止。
    pub(super) fn goods_pane(
        &mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
        owner: u8, area: Rect, actions: &mut UiActions,
    ) {
        let used = self.items.values().sum::<u32>();
        let mut quick = None;
        for side in 0..2 {
            let entries: Vec<_> = self.stock.iter().filter_map(|(key, &total)| {
                let loaded = self.items.get(key).copied().unwrap_or(0);
                let count = if side == 0 { total - loaded } else { loaded };
                (count > 0).then_some((key, count, total))
            }).collect();
            let summary = if side == 0 {
                format!("城镇可用物资 · {} 种 · {} 件", entries.len(), entries.iter().map(|e| u64::from(e.1)).sum::<u64>())
            } else { format!("远征队物资 · {used} / {CARGO_LIMIT} 件") };
            let rect = panel(ui, tex, assets, area, side, &summary);
            if entries.is_empty() {
                let empty = if side == 0 { "没有其他可携带物资" } else { "可不携带物资出发" };
                skin::caption(ui, rect, Align2::CENTER_CENTER, empty, 15.0, Color32::LIGHT_GRAY);
                continue;
            }
            skin::region(ui, rect, |ui| {
                let columns = (((rect.width() - 12.0) / 72.0).floor() as usize).max(1);
                let total_rows = entries.len().div_ceil(columns);
                let row_step = 72.0;
                ui.spacing_mut().item_spacing.y = 4.0;
                egui::ScrollArea::vertical().id_salt(("crew_goods", side)).auto_shrink([false, false])
                    .show_viewport(ui, |ui, view| {
                        let scrolled = scrolled_since_press(ui, view.top());
                        let total_height = total_rows as f32 * row_step - 4.0;
                        let (_, canvas) = ui.allocate_space(vec2(ui.available_width(), total_height));
                        let first = (view.top() / row_step).floor() as usize;
                        let last = ((view.bottom() / row_step).ceil() as usize).min(total_rows);
                        for row in first..last {
                            let line = Rect::from_min_size(canvas.min + vec2(0.0, row as f32 * row_step), vec2(canvas.width(), 68.0));
                            for (col, &(key, count, total)) in entries[row * columns..].iter().take(columns).enumerate() {
                                let r = Rect::from_min_size(line.min + vec2(col as f32 * 72.0, 0.0), Vec2::splat(68.0));
                                if !ui.is_rect_visible(r) { continue; }
                                let id = ui.id().with(("crew_cargo", side, &key.0, key.1 as u8));
                                let response = ui.interact(r, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                                let name = cargo_icon(ui, tex, assets, world, owner, r, key);
                                if response.hovered() {
                                    ui.painter().rect_filled(r.shrink(4.0), 0.0, Color32::from_white_alpha(34));
                                }
                                selection_frame(ui, r, self.selected_goods[side].as_ref() == Some(key));
                                skin::fitted_caption(ui, r.shrink(4.0), Align2::RIGHT_BOTTOM, &count.to_string(), 17.0, 12.0, Color32::WHITE);
                                let (selected, fast) = item_activated(&response, scrolled);
                                if selected {
                                    self.selected_goods[side] = Some(key.clone());
                                    self.notice = None;
                                    actions.small_click = true;
                                    if fast { quick = Some(side); }
                                }
                                let kind = if side == 0 { "可用" } else { "已装入" };
                                response.on_hover_text(format!("{name} · {}\n{kind} {count} 件，共 {total} 件", item::description(key.1, None)));
                            }
                        }
                    });
            });
        }
        let enabled = [used < CARGO_LIMIT && self.selected_goods[0].is_some(), self.selected_goods[1].is_some()];
        if quick == Some(0) && used >= CARGO_LIMIT {
            self.notice = Some(format!("物资已满，最多携带 {CARGO_LIMIT} 件"));
        }
        if let Some(side) = arrows(ui, tex, assets, area, enabled, used >= CARGO_LIMIT, actions).or(quick).filter(|&s| enabled[s]) {
            let key = self.selected_goods[side].as_ref().unwrap();
            if side == 0 {
                *self.items.entry(key.clone()).or_default() += 1;
            } else if let Some(count) = self.items.get_mut(key) {
                *count -= 1;
                if *count == 0 { self.items.remove(key); }
            }
            self.sync_goods_selection();
            self.notice = None;
            actions.small_click = true;
        }
    }
}

//金币使用开局钱袋，信物按远征队所属王国解析到实际物品。
fn cargo_icon(ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, owner: u8, r: Rect, key: &Cargo) -> String {
    skin::border(ui, tex, assets, "stonehearth/ui/root/css/images/gui/well2.png", r, [7.0, 11.0, 7.0, 14.0]);
    let name = if key.0 == GOLD_BAG {
        skin::picture(ui, tex, assets, "stonehearth/data/loadouts/images/items/gold.png", r.shrink(6.0));
        format!("钱袋 · 每袋 {GOLD_PER_BAG} 金")
    } else if let Some(id) = world.resources.find(&key.0)
        .or_else(|| cargo_talisman(&world.resources, &key.0).and_then(|job| world.job_definition(owner, job)?.talisman_resource)) {
        skin::icon(ui, &tex.resource_icon(ui.ctx(), assets, id), r.shrink(5.0), Color32::WHITE);
        world.resources.get(id).display_name.clone()
    } else {
        let label = sh_sim::ALL_RECIPES.iter().find_map(|r| match r.output {
            CraftOutput::Item { key: k, label, .. } if k == key.0 => Some(label),
            _ => None,
        }).unwrap_or(&key.0);
        skin::caption(ui, r.shrink(5.0), Align2::CENTER_CENTER, label, 13.0, GOLD);
        label.to_owned()
    };
    item::badge(ui, tex, assets, Rect::from_min_size(r.min, Vec2::splat(26.0)), key.1);
    name
}
