use egui::{Rect, ScrollArea, Ui};
use sh_assets::i18n as lang;
use sh_sim::{PlayerCommand, ResolvedRecipe};

use super::{RecipeView, UiActions, skin};

//选择工匠专做的配方类别，以及当前配方各行的首选原料。
pub(super) fn draw(ui: &mut Ui, rect: Rect, view: &RecipeView<'_>, recipe: &ResolvedRecipe, actions: &mut UiActions) {
    let world = view.world;
    let town = world.town(view.owner);
    let job_idx = view.job.index();
    skin::region(ui, rect, |ui| {
        ui.spacing_mut().interact_size = rect.size();
        ui.menu_button(lang::tr("ui.workshop.preferences"), |ui| {
            ui.spacing_mut().interact_size = egui::vec2(90.0, 26.0);
            ui.strong(lang::tr("ui.workshop.specialty"));
            let mut categories = std::collections::BTreeMap::new();
            for r in world.workshop_recipes(view.owner, view.job) {
                categories.entry(r.category_key.as_str()).or_insert(r.category_name.as_str());
            }
            ScrollArea::vertical().id_salt("specialties").max_height(220.0).show(ui, |ui| {
                for c in world.citizens.iter().filter(|c| c.owner == view.owner && c.job == view.job && c.golem.is_none()) {
                    let excluded = town.craft_exclusions.get(&c.id).filter(|(job, _)| *job == c.job)
                        .map(|(_, keys)| keys);
                    let accepts = |key: &str| excluded.is_none_or(|set| !set.contains(key));
                    let count = categories.keys().filter(|k| accepts(k)).count();
                    let all = lang::tr("ui.workshop.all_categories");
                    let label = if count == categories.len() { all.to_owned() } else { format!("{count}/{}", categories.len()) };
                    ui.push_id(c.id, |ui| ui.menu_button(format!("{}  ·  {label}", c.name), |ui| {
                        let mut checked = count == categories.len();
                        if ui.checkbox(&mut checked, all).changed() {
                            actions.player_commands.push(PlayerCommand::SetCraftSpecialty {
                                citizen_id: c.id, job_idx, category: None, enabled: checked,
                            });
                        }
                        ui.separator();
                        ScrollArea::vertical().id_salt(("categories", c.id)).max_height(280.0).show(ui, |ui| {
                            for (&key, &title) in &categories {
                                let mut enabled = accepts(key);
                                if ui.push_id(key, |ui| ui.checkbox(&mut enabled, title)).inner.changed() {
                                    actions.player_commands.push(PlayerCommand::SetCraftSpecialty {
                                        citizen_id: c.id, job_idx, category: Some(key.to_owned()), enabled,
                                    });
                                }
                            }
                        });
                    }));
                }
            });
            let prefs = town.ingredient_preferences.get(&recipe.id);
            ui.separator();
            ui.strong(lang::tr("ui.workshop.material_priority"));
            let mut any = false;
            for (row, ing) in recipe.ingredients.iter().enumerate().filter(|(_, i)| i.choices().len() > 1) {
                any = true;
                let selected = prefs.and_then(|p| p.get(&row)).copied().filter(|k| ing.choices().contains(k));
                let auto = lang::tr("ui.workshop.recipe_order");
                let label = selected.map_or(auto, |id| world.resources.get(id).display_name.as_str());
                ui.push_id(row, |ui| ui.menu_button(format!("{}  ·  {label}", ing.label), |ui| {
                    let mut items = ing.choices().to_vec();
                    items.sort_by_key(|id| std::cmp::Reverse(view.stock[id.0 as usize]));
                    ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        for kind in std::iter::once(None).chain(items.into_iter().map(Some)) {
                            let label = kind.map_or_else(|| auto.to_owned(), |id| {
                                format!("{}  ×{}", world.resources.get(id).display_name, view.stock[id.0 as usize])
                            });
                            if ui.selectable_label(selected == kind, label).clicked() {
                                actions.player_commands.push(PlayerCommand::SetIngredientPreference {
                                    job_idx, recipe_id: recipe.id.clone(), row, kind,
                                });
                                ui.close_menu();
                            }
                        }
                    });
                }));
            }
            ui.weak(lang::tr(if any { "ui.workshop.preferred_hint" } else { "ui.workshop.fixed_materials" }));
        });
    });
}
