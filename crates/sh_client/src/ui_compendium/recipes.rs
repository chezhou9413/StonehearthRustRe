use super::*;
use super::details::{entry_link, heading, link};
use sh_sim::ResolvedRecipe;

//配方名直达工坊，原料和产物保留在图鉴内翻阅。
fn recipe_link(ui: &mut Ui, world: &GameWorld, rec: &ResolvedRecipe, jump: &mut Option<Jump>) {
    let label = lang::trf("ui.compendium.recipe", &[format_args!("{}", world.job_display_name(world.viewer, rec.job)),
        format_args!("{}", rec.min_level), format_args!("{}", rec.name)]);
    if link(ui, &label, lang::tr("ui.compendium.open_recipe")) {
        *jump = Some(Jump::Recipe(rec.job, rec.id.clone()));
    }
}

//材料组列出实际允许的替代品，不把木料等通用要求误指向第一件物品。
pub(super) fn make(ui: &mut Ui, world: &GameWorld, id: ResourceId) -> Option<Jump> {
    let mut jump = None;
    let mut producers = world.workshop_producers(world.viewer, id).peekable();
    if producers.peek().is_none() { ui.label(lang::tr("ui.compendium.no_recipe")); }
    for rec in producers {
        ui.push_id((rec.job, &rec.id), |ui| {
            recipe_link(ui, world, rec, &mut jump);
            if let Some(station) = rec.workshop_uri.as_deref().and_then(|uri| world.resources.find(uri)) {
                heading(ui, lang::tr("ui.compendium.workbench"));
                entry_link(ui, world, Entry::Item(station), &mut jump);
            }
            if !rec.ingredients.is_empty() { heading(ui, lang::tr("ui.compendium.materials")); }
            for (i, ing) in rec.ingredients.iter().enumerate() {
                let choices = ing.candidates.as_deref().unwrap_or(ing.exact_res.as_slice());
                match choices {
                    [] => { ui.label(format!("{} × {}", ing.label, ing.amount)); }
                    &[item] => {
                        let (name, uri, _) = Entry::Item(item).info(world);
                        if link(ui, &format!("{name} × {}", ing.amount), uri) {
                            jump = Some(Jump::Read(Entry::Item(item)));
                        }
                    }
                    _ => {
                        let label = lang::trf("ui.compendium.choices", &[format_args!("{}", ing.label),
                            format_args!("{}", ing.amount), format_args!("{}", choices.len())]);
                        egui::CollapsingHeader::new(egui::RichText::new(label).color(INK).size(16.0))
                            .id_salt(i).show(ui, |ui| {
                                for &item in choices { entry_link(ui, world, Entry::Item(item), &mut jump); }
                            });
                    }
                }
            }
            ui.add_space(5.0);
            ui.separator();
        });
    }
    jump
}

//常见材料可能对应数百种成品，按可见行加载图标和处理链接。
pub(super) fn uses(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, id: ResourceId) -> Option<Jump> {
    let owner = world.viewer;
    let rows: Vec<_> = world.workshop_consumers(owner, id).iter().flat_map(|&job| world.workshop_recipes(owner, job))
        .filter(|rec| rec.ingredients.iter().any(|ing| ing.candidates.as_deref().unwrap_or(ing.exact_res.as_slice()).contains(&id)))
        .flat_map(|rec| rec.produces.iter().map(move |&(product, _)| (rec, product))).collect();
    if rows.is_empty() {
        ui.label(lang::tr("ui.compendium.no_uses"));
        return None;
    }
    let mut jump = None;
    ui.spacing_mut().item_spacing.y = 4.0;
    ScrollArea::vertical().id_salt(("uses", id)).auto_shrink([false, false]).show_rows(ui, 76.0, rows.len(), |ui, range| {
        for &(rec, item) in &rows[range] {
            let entry = Entry::Item(item);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 76.0), Sense::hover());
            let icon = Rect::from_center_size(r.left_center() + vec2(26.0, 0.0), Vec2::splat(46.0));
            entry.icon(ui, tex, assets, world, icon);
            let text = r.with_min_x(r.left() + 60.0);
            skin::region(ui, text.with_max_y(r.center().y), |ui| entry_link(ui, world, entry, &mut jump));
            skin::region(ui, text.with_min_y(r.center().y), |ui| recipe_link(ui, world, rec, &mut jump));
            ui.painter().hline(r.x_range(), r.bottom(), (1.0, OCHRE.gamma_multiply(0.3)));
        }
    });
    jump
}
