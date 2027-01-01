use egui::{Rect, ScrollArea, Ui};
use sh_assets::i18n as lang;
use sh_sim::{PlayerCommand, ResolvedRecipe};

use super::{RecipeView, UiActions, skin};

//分类标题右侧直接切换接单人，保留一半标题宽度。完整名单仍在工匠分工菜单。
pub(super) fn category(ui: &mut Ui, mut header: Rect, tex: &mut crate::ui_assets::UiTextures,
    assets: &sh_assets::AssetDatabase, view: &RecipeView<'_>, recipe: &ResolvedRecipe, actions: &mut UiActions) -> Rect {
    if !ui.is_rect_visible(header) { return header; }
    let world = view.world;
    let limit = (header.width() / 56.0) as usize;
    for c in world.citizens.iter().filter(|c| c.owner == view.owner && c.job == view.job && c.golem.is_none()).take(limit) {
        let key = &recipe.category_key;
        let enabled = !world.town(view.owner).craft_exclusions.get(&c.id)
            .is_some_and(|(job, keys)| *job == c.job && keys.contains(key.as_str()));
        let rect = header.with_min_x(header.right() - 24.0);
        header.set_right(rect.left() - 4.0);
        let response = ui.interact(rect, ui.id().with(("specialty", key, c.id)), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let inner = crate::ui_game_skin::tools::face(ui, &response, enabled, true);
        let tint = if enabled { egui::Color32::WHITE } else { egui::Color32::from_white_alpha(110) };
        if let Some(portrait) = tex.get_or_render_member_portrait(ui.ctx(), assets, c.race, c.outfit_style,
            c.appearance_id, c.has_trait_uri("stonehearth:traits:magnificent_beard")) {
            skin::icon(ui, &portrait, inner, tint);
        }
        if response.clicked() {
            actions.player_commands.push(PlayerCommand::SetCraftSpecialty {
                citizen_id: c.id, job_idx: view.job.index(), category: Some(key.clone()), enabled: !enabled,
            });
        }
        response.on_hover_ui(|ui| {
            ui.strong(lang::trf("ui.workshop.levels", &[format_args!("{}", c.name), format_args!("{}", c.job_level),
                format_args!("{}", world.job_display_name(view.owner, c.job))]));
            if world.job_can_level(c) {
                let next = c.xp_to_next_level(&world.resources);
                ui.add(egui::ProgressBar::new(c.job_xp / next as f32).text(format!("{:.0} / {next}", c.job_xp)));
            }
            let tip = if enabled { "ui.workshop.disable_category" } else { "ui.workshop.enable_category" };
            ui.label(lang::trf(tip, &[format_args!("{}", recipe.category_name)]));
        });
    }
    header
}

//集中调整每位工匠接单的类别。
pub(super) fn draw(ui: &mut Ui, rect: Rect, view: &RecipeView<'_>, actions: &mut UiActions) {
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
                    let title = lang::trf("ui.workshop.levels", &[format_args!("{}", c.name), format_args!("{}", c.job_level), format_args!("{label}")]);
                    ui.push_id(c.id, |ui| ui.menu_button(title, |ui| {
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
        });
    });
}

//材料格的右键菜单按库存排列可替代原料，选择只影响当前配方的这一行。
pub(super) fn material(ui: &mut Ui, view: &RecipeView<'_>, recipe: &ResolvedRecipe, row: usize, actions: &mut UiActions) {
    let mut items = recipe.ingredients[row].choices().to_vec();
    let selected = view.world.town(view.owner).ingredient_preferences.get(&recipe.id)
        .and_then(|p| p.get(&row)).copied().filter(|k| items.contains(k));
    let auto = lang::tr("ui.workshop.recipe_order");
    let current = selected.map_or(auto, |id| view.world.resources.get(id).display_name.as_str());
    ui.menu_button(format!("{} · {current}", lang::tr("ui.workshop.material_priority")), |ui| {
        items.sort_by_key(|id| std::cmp::Reverse(view.stock[id.0 as usize]));
        ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            for kind in std::iter::once(None).chain(items.into_iter().map(Some)) {
                let label = kind.map_or_else(|| auto.to_owned(), |id| {
                    format!("{}  ×{}", view.world.resources.get(id).display_name, view.stock[id.0 as usize])
                });
                if ui.selectable_label(selected == kind, label).clicked() {
                    actions.player_commands.push(PlayerCommand::SetIngredientPreference {
                        job_idx: recipe.job.index(), recipe_id: recipe.id.clone(), row, kind,
                    });
                    ui.close_menu();
                }
            }
        });
    }).response.on_hover_text(lang::tr("ui.workshop.preferred_hint"));
}
