use sh_assets::i18n as lang;
use super::{RecipeView, RequirementLink, WorkshopPage, label};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use crate::ui_hud::skin;
use egui::{Align2, Color32, Rect, RichText, Sense, Ui, Vec2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{CraftOrder, CraftOrderMode, JobId, ResolvedRecipe, ResourceId};

mod pickup;

const INK: Color32 = Color32::from_rgb(45, 34, 20);

//纸面上的文字使用深色油墨，过长时按本列可用宽度缩放。
fn ink(ui: &Ui, rect: Rect, text: &str, size: f32, color: Color32) {
    let line = ui.painter().layout_no_wrap(text.to_owned(), control_font(size), color);
    let scale = (rect.width() / line.size().x.max(1.0)).min(1.0);
    ui.painter().with_clip_rect(ui.clip_rect().intersect(rect)).text(
        rect.center(), Align2::CENTER_CENTER, text, control_font((size * scale).max(12.0)), color,
    );
}

//职业、净值和工作量围绕成品大图排布，下半张纸在说明过长时单独滚动。
pub(super) fn draw(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect, view: &RecipeView<'_>, rec: &ResolvedRecipe,
    page: &WorkshopPage, source: Option<&CraftOrder>, actions: &mut crate::ui::UiActions,
) -> Option<RequirementLink> {
    let at = |x, y, w, h| Rect::from_min_size(rect.min + vec2(x, y), vec2(w, h));
    skin::picture(ui, tex, assets, "stonehearth/ui/game/show_workshop/images/crafterDetailsBackground.png",
        at(0.0, 0.0, 415.0, 570.0));
    let stock = view.sources.output(view.world, rec).available;
    ink(ui, at(18.0, 9.0, 108.0, 50.0), &lang::trf("ui.workshop.in_stock", &[format_args!("{stock}")]), 17.0, INK);
    ink(ui, at(128.0, 9.0, 249.0, 50.0), &rec.name, 28.0, INK);
    if !rec.icon_path.is_empty() && let Some(image) = tex.get_or_load_icon(ui.ctx(), assets, &rec.icon_path) {
        skin::icon(ui, &image, at(85.0, 70.0, 200.0, 200.0), Color32::WHITE);
    }
    let mut products: Vec<(ResourceId, u32)> = Vec::new();
    for &(id, count) in &rec.produces {
        if let Some((_, n)) = products.iter_mut().find(|(rid, _)| *rid == id) {
            *n += count;
        } else {
            products.push((id, count));
        }
    }
    let product_text = products.iter().map(|&(id, n)| {
        let extra: u32 = rec.variable_yields.iter().filter(|&&(i, _)| rec.produces[i].0 == id)
            .map(|&(i, max)| u32::from(max) - rec.produces[i].1).sum();
        let mut label = format!("{} ×{n}", view.world.resources.get(id).display_name);
        if extra > 0 { label.push_str(&format!("～{}", n + extra)); }
        label
    }).collect::<Vec<_>>().join(lang::tr("ui.common.list_separator"));
    if !products.is_empty() {
        ui.interact(at(85.0, 70.0, 200.0, 200.0), ui.id().with("product"), Sense::hover())
            .on_hover_text(lang::trf("ui.workshop.each_output", &[format_args!("{product_text}")]));
    }
    let mut y = 70.0;
    if let Some(&(id, _)) = products.first() && let Some(spec) = &view.world.resources.get(id).meta.equipment {
        let classes: Vec<_> = JobId::all(&view.world.resources).filter_map(|job| {
            let def = view.world.job_definition(view.owner, job)?;
            def.roles.iter().any(|role| spec.roles.contains(role)).then_some((job, def))
        }).collect();
        //职业增多时滚动图标列，避免装备需求和穿戴等级互相挤占。
        let step = (180.0 / classes.len().max(1) as f32).clamp(34.0, 50.0);
        let height = (classes.len() as f32 * step).min(180.0);
        if !classes.is_empty() {
            skin::region(ui, at(6.0, 65.0, 65.0, height), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical().id_salt(("equipment_jobs", &rec.id))
                    .auto_shrink([false, false]).show_rows(ui, step, classes.len(), |ui, rows| {
                        for index in rows {
                            let (job, def) = classes[index];
                            let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), step), Sense::hover());
                            let path = def.icon_path.as_deref().unwrap_or_else(|| job.icon_path());
                            skin::picture(ui, tex, assets, path, Rect::from_center_size(row.center(), Vec2::splat(step)));
                            response.on_hover_text(lang::trf("ui.workshop.equipmentable_occupation", &[format_args!("{}", def.display_name)]));
                        }
                    });
            });
        }
        if spec.required_job_level > 0 {
            let level = at(6.0, 65.0 + height, 65.0, 28.0);
            let prefix = sh_assets::i18n::t("stonehearth.ui.game.unit_frame.level");
            ink(ui, level, &format!("{prefix}{}", spec.required_job_level), 18.0, INK);
            ui.interact(level, ui.id().with("equip_level"), Sense::hover())
                .on_hover_text(lang::trf("ui.workshop.takes_career_wear", &[format_args!("{}", spec.required_job_level)]));
        }
        for (name, value) in [("damage", spec.base_damage), ("armor", spec.base_armor)] {
            if value <= 0.0 { continue; }
            let path = format!("stonehearth/ui/game/show_workshop/images/stat_{name}_bg.png");
            skin::picture(ui, tex, assets, &path, at(304.0, y, 64.0, 66.0));
            skin::caption(ui, at(304.0, y + 9.0, 64.0, 30.0), Align2::CENTER_CENTER, &value.to_string(), 22.0, Color32::WHITE);
            skin::caption(ui, at(304.0, y + 37.0, 64.0, 20.0), Align2::CENTER_CENTER, &label(&format!("{name}_stat")), 13.0, Color32::WHITE);
            y += 66.0;
        }
    }
    if let Some(&(id, _)) = products.first() {
        let meta = &view.world.resources.get(id).meta;
        if let Some(storage) = &meta.storage && storage.public {
            let capacity = lang::trf("ui.compendium.capacity", &[format_args!("{}", storage.capacity)]);
            let badge = at(10.0, 76.0, 98.0, 36.0);
            ui.painter().rect_filled(badge, 9.0, Color32::from_rgb(236, 221, 182));
            ui.painter().rect_stroke(badge, 9.0, (1.5, INK), egui::StrokeKind::Inside);
            ink(ui, badge.shrink(3.0), &lang::trf("ui.workshop.slots", &[format_args!("{}", storage.capacity)]), 18.0, INK);
            ui.interact(badge, ui.id().with("capacity"), Sense::hover()).on_hover_text(capacity);
            if let Some(f) = &meta.furniture {
                ink(ui, at(10.0, 115.0, 98.0, 25.0), &format!("{} × {}", f.footprint.x, f.footprint.z), 17.0, INK);
            }
        }
    }
    let property = |appeal: bool| {
        let mut values = Vec::new();
        let mut shown = false;
        for &(id, n) in &products {
            let meta = &view.world.resources.get(id).meta;
            let value = if appeal { meta.appeal } else { meta.net_worth_gold as f32 };
            shown |= value != 0.0;
            values.push(if n > 1 { format!("{value}×{n}") } else { value.to_string() });
        }
        shown.then(|| values.join(", "))
    };
    for (name, value) in [
        ("net_worth", property(false)), ("appeal", property(true)), ("effort", rec.effort.map(|v| v.to_string())),
    ] {
        let Some(value) = value else { continue; };
        let path = format!("stonehearth/ui/game/show_workshop/images/stat_{name}_icon.png");
        let tag = at(276.0, y, 104.0, 39.0);
        ui.painter().rect_filled(tag, 13.0, Color32::from_rgb(218, 213, 187));
        ui.painter().rect_stroke(tag, 13.0, (3.0, Color32::BLACK), egui::StrokeKind::Inside);
        skin::picture(ui, tex, assets, &path, at(282.0, y + 4.0, 30.0, 31.0));
        ink(ui, at(313.0, y, 61.0, 39.0), &value, 17.0, Color32::BLACK);
        ui.interact(tag, ui.id().with(name), Sense::hover())
            .on_hover_text(format!("{}　{value}", label(&format!("tooltip_{name}_stat"))));
        y += 41.0;
    }
    let top = (y + 3.0).max(300.0);
    let mut target = None;
    skin::region(ui, at(26.0, top, 348.0, 535.0 - top), |ui| {
        egui::ScrollArea::vertical().id_salt(("detail", rec.job, &rec.id, page.source_order)).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                if view.owner == view.world.viewer && assets.ui.slots.contains_key("slot:workshop_output") {
                    use crate::ui_mods::slots::{self, Detail};
                    for &(kind, _) in &products {
                        slots::draw(ui, tex, assets, view.world, rec.job.index() as u32,
                            &view.world.resources.get(kind).uri, Detail {
                                slot: "slot:workshop_output", recipe: &rec.id, kind: "job", ..Default::default()
                            }, actions);
                    }
                }
                if let Some(order) = source {
                    let amount = match order.mode {
                        CraftOrderMode::Make(_) if order.awaiting_final_pickup() => lang::tr("ui.workshop.ready_pickup").to_owned(),
                        CraftOrderMode::Make(n) => lang::trf("ui.workshop.remaining_batch", &[format_args!("{}", n.saturating_sub(order.completed))]),
                        CraftOrderMode::Maintain(n) => lang::trf("ui.workshop.maintenance_items", &[format_args!("{n}")]),
                    };
                    ui.label(RichText::new(lang::trf("ui.workshop.worksheet", &[format_args!("{}", order.id), format_args!("{amount}")])).size(16.0).strong().color(INK));
                    super::outputs::on_bench(ui, view, order, INK);
                }
                if !source.is_some_and(CraftOrder::awaiting_final_pickup) {
                    let batch = source.and_then(|o| view.world.workshops[rec.job.index()].supply_batch(o.id));
                    let batches = super::supplies::batches(view, rec, page, source);
                    let title = lang::trf("ui.workshop.batch_inputs", &[format_args!("{batches}")]);
                    ui.label(RichText::new(title).size(19.0).color(INK));
                    target = ingredients(ui, tex, assets, view, rec, page, source, batches, actions);
                    if let Some(issue) = view.world.workshop_pickup_issue(rec, batch.or(source), view.sources)
                        && let Some(link) = pickup::notice(ui, &issue) {
                        target = Some(link);
                    }
                }
                ui.add_space(6.0);
                if products.len() > 1 || products.first().is_some_and(|(_, n)| *n > 1) || !rec.variable_yields.is_empty() {
                    ui.label(RichText::new(lang::trf("ui.workshop.each_output", &[format_args!("{product_text}")])).size(15.0).color(INK));
                }
                if let Some(text) = super::requirements::unattended_text(view.world, rec) {
                    ui.label(RichText::new(text).size(15.0).color(INK));
                }
                ui.label(RichText::new(&rec.description).size(16.0).color(INK));
                if !rec.flavor.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(&rec.flavor).size(15.0).italics().color(Color32::from_rgb(103, 78, 49)));
                }
            });
        });
    });
    target
}

//按剩余批数列出用量，整张订单已领取、已预订的原料只抵扣一次。
fn ingredients(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, view: &RecipeView<'_>, rec: &ResolvedRecipe,
    page: &WorkshopPage, source: Option<&CraftOrder>, batches: u32, actions: &mut crate::ui::UiActions,
) -> Option<RequirementLink> {
    let missing = view.world.batch_shortages(view.owner, &rec.ingredients, source, view.stock, batches);
    let immediate = view.world.batch_shortages(view.owner, &rec.ingredients, source, &view.sources.totals, batches);
    let waiting = Color32::from_rgb(140, 77, 0);
    let feedback = ui.id().with(("harvest_feedback", rec.job, &rec.id, page.source_order));
    let mut target = None;
    let mut has_multiple = false;
    for (line, row) in rec.ingredients.chunks(5).enumerate() {
        let (r, _) = ui.allocate_exact_size(vec2(65.0 * row.len() as f32, 75.0), Sense::hover());
        for (col, ing) in row.iter().enumerate() {
            let index = line * 5 + col;
            let slot = Rect::from_min_size(r.min + vec2(65.0 * col as f32, 0.0), vec2(65.0, 75.0));
            //同一件原料可能命中多行，缺料行只能显示它实际分得的数量。
            let needed = ing.amount.saturating_mul(batches);
            let count = if source.is_some() || missing[index] > 0 {
                needed.saturating_sub(missing[index])
            } else {
                view.world.ingredient_count(view.owner, ing, view.stock)
            };
            let color = if missing[index] > 0 { Color32::from_rgb(120, 25, 25) }
                else if immediate[index] > 0 { waiting } else { Color32::from_rgb(3, 98, 3) };
            let choices = ing.choices();
            let sources = view.supplier_count(rec, choices);
            has_multiple |= sources > 1 || choices.len() > 1;
            let path = ing.material_icon.as_deref().or_else(|| choices.iter().min_by_key(|id| std::cmp::Reverse(view.stock[id.0 as usize]))
                .and_then(|&id| view.world.resources.get(id).icon_path.as_deref()));
            let icon = Rect::from_center_size(slot.center_top() + vec2(0.0, 25.0), Vec2::splat(50.0));
            if let Some(texture) = path.and_then(|path| tex.get_or_load_icon(ui.ctx(), assets, path)) {
                skin::icon(ui, &texture, icon, Color32::WHITE);
            } else {
                ink(ui, icon, &ing.label, 15.0, INK);
            }
            if sources > 1 {
                let badge = Rect::from_min_size(slot.right_top() + vec2(-22.0, 2.0), vec2(20.0, 16.0));
                ui.painter().rect_filled(badge, 2.0, Color32::from_rgba_unmultiplied(45, 34, 20, 220));
                ui.painter().rect_stroke(badge, 2.0, (1.0, Color32::from_rgb(210, 172, 90)), egui::StrokeKind::Inside);
                let tag = if sources > 9 { "9+".to_owned() } else { sources.to_string() };
                ui.painter().text(
                    badge.center(),
                    Align2::CENTER_CENTER,
                    tag,
                    control_font(11.0),
                    Color32::from_rgb(255, 224, 130),
                );
            }
            let number = Rect::from_min_max(slot.min + vec2(0.0, 50.0), slot.max);
            let amount = if ing.currency { format!("{count}/{needed}g") } else { format!("{count}/{needed}") };
            ink(ui, number, &amount, 16.0, color);
            let key = ui.id().with(("ingredient", rec.job, &rec.id, index, page.source_order));
            let resp = ui.interact(slot, key, Sense::click());
            if !choices.is_empty() && resp.hovered() {
                ui.painter().rect_stroke(
                    slot.shrink(1.0),
                    3.0,
                    (1.5, Color32::from_rgb(138, 96, 36)),
                    egui::StrokeKind::Inside,
                );
            }
            //同一组原料可以同时有制作、种植和采集来源，模组配方不能挡住地图定位。
            let modifiers = ui.input(|i| i.modifiers);
            if !ing.currency && !choices.is_empty() && crate::ui_build_designer::list_clicked(&resp)
                && (sources == 0 || modifiers.shift || modifiers.ctrl || view.raw_herbs(choices)) {
                let location = if modifiers.ctrl {
                    view.sources.ingredient_pickup(choices).map(|(cell, item)| RequirementLink::Pickup(cell, item))
                        .ok_or_else(|| lang::tr("ui.workshop.no_pickup").to_owned())
                } else {
                    super::links::locate_ingredient(view.world, view.owner, choices).map(RequirementLink::Ingredient)
                };
                match location {
                    Ok(link) => {
                        target = Some(link);
                        ui.data_mut(|d| d.remove_temp::<(f64, String)>(feedback));
                    }
                    Err(reason) => {
                        let until = ui.input(|i| i.time) + 4.0;
                        let message = format!("{} · {reason}", ing.label);
                        ui.data_mut(|d| d.insert_temp(feedback, (until, message)));
                    }
                }
                continue;
            }
            let resp = if !choices.is_empty() { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
            if let Some(next) = view.ingredient_link(tex, assets, resp, rec, page, source, index, sources, actions) {
                target = Some(RequirementLink::Craft(next));
            }
        }
    }
    if immediate.iter().zip(&missing).any(|(now, after)| now > after) {
        ui.label(RichText::new(lang::tr("sim.work_supplies.waiting_delivery")).size(15.0).color(waiting));
    }
    if let Some((until, message)) = ui.data(|d| d.get_temp::<(f64, String)>(feedback))
        && ui.input(|i| i.time) < until {
        ui.label(RichText::new(message).size(14.0).color(Color32::from_rgb(120, 25, 25)));
    }
    if has_multiple {
        ui.label(
            RichText::new(lang::tr("ui.workshop.left_click_see_preferred_production"))
                .size(12.0)
                .color(Color32::from_rgb(103, 78, 49)),
        );
    }
    target
}
