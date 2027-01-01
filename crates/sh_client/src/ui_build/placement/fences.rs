use super::{GameWorld, ResolvedRecipe, StockSelection, ToolIcon, ToolMode, UiActions, UiState, UiTextures, Ui, lang, tools};
use egui::{Vec2, vec2};

//预设只存款式顺序，品质和存货在本局重新检查。
pub(super) fn draw(ui: &mut Ui, tex: &UiTextures, world: &GameWorld, stock: &[[u32; 4]], links: &[Option<&ResolvedRecipe>], state: &mut UiState,
    tool: &mut ToolMode, actions: &mut UiActions, settings: &mut crate::settings::GameSettings) {
    let name = |uri: &String| world.resources.find(uri)
        .map(|id| world.resources.get(id).display_name.as_str()).unwrap_or("?");
    let title = |pattern: &[String]| pattern.iter().map(name).collect::<Vec<_>>().join(" → ");
    ui.horizontal(|ui| {
        if tools::text_button(ui, lang::tr("ace_pattern"), state.editing_fence, vec2(94.0, 26.0)).clicked() {
            state.editing_fence = !state.editing_fence;
            state.placing_fence = false;
            if *tool == ToolMode::PlaceFurniture { *tool = ToolMode::Select; }
        }
        if !settings.fence_presets.is_empty() {
            ui.menu_button(lang::tr("ace_presets"), |ui| {
                let mut remove = None;
                for (index, pattern) in settings.fence_presets.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ToolIcon::Delete.button(ui, tex, Vec2::splat(24.0), false, true, lang::tr("ui.build_designer.delete")).clicked() { remove = Some(index); }
                        if ui.add(egui::Button::new(title(pattern)).wrap()).clicked() {
                            state.fence_pattern.clone_from(pattern);
                            state.editing_fence = true;
                            state.placing_fence = false;
                            *tool = ToolMode::Select;
                            ui.close_menu();
                        }
                    });
                }
                if let Some(index) = remove {
                    settings.fence_presets.remove(index);
                    actions.save_settings = true;
                }
            });
        }
        if state.placing_fence {
            ui.label(lang::tr("ace_fence_drag")).on_hover_text(title(&state.fence_pattern));
        }
    });
    if !state.editing_fence { return; }
    if state.fence_pattern.is_empty() {
        ui.weak(lang::tr("ace_pick_fence"));
        return;
    }
    let pattern = &mut state.fence_pattern;
    egui::ScrollArea::horizontal().id_salt("fence_sequence").show(ui, |ui| {
        let mut remove = None;
        ui.horizontal(|ui| {
            for (index, uri) in pattern.iter().enumerate() {
                if ui.small_button(format!("{} ×", name(uri))).clicked() { remove = Some(index); }
            }
        });
        if let Some(index) = remove { pattern.remove(index); }
    });
    let craft = |id: sh_sim::ResourceId| {
        let recipe = links.get(id.0 as usize).copied().flatten()?;
        Some(StockSelection::Craft { job_idx: recipe.job.index(), recipe: recipe.source_id.0 })
    };
    let available = !pattern.is_empty() && pattern.iter().all(|uri| {
        world.resources.find(uri).is_some_and(|id| world.resources.get(id).meta.furniture.as_ref()
            .is_some_and(|s| s.fence.is_some()) && (state.dev_god_mode || stock[id.0 as usize].iter().any(|&n| n > 0)
                || craft(id).is_some()))
    });
    ui.horizontal(|ui| {
        let size = vec2(((ui.available_width() - 2.0 * ui.spacing().item_spacing.x - 28.0) * 0.5).floor(), 28.0);
        if ui.add_enabled_ui(available, |ui| ToolIcon::Build.labeled(ui, tex, lang::tr("ace_fence_place"), false, size)).inner
            .on_disabled_hover_text(lang::tr("ace_fence_missing")).clicked() {
            state.selected_furniture_uri = pattern.first().cloned();
            state.fence_crafts = pattern.iter().filter_map(|uri| {
                Some((uri.clone(), craft(world.resources.find(uri)?)?))
            }).collect();
            state.selected_furniture_source = None;
            state.placement_rot_steps = 0;
            state.editing_fence = false;
            state.placing_fence = true;
            *tool = ToolMode::PlaceFurniture;
            actions.clear_selection = true;
        }
        let save = !pattern.is_empty() && !settings.fence_presets.contains(pattern);
        if ui.add_enabled_ui(save, |ui| ToolIcon::Save.labeled(ui, tex, lang::tr("ace_save_pattern"), false, size)).inner.clicked() {
            settings.fence_presets.push(pattern.clone());
            actions.save_settings = true;
        }
        if ToolIcon::Clear.button(ui, tex, Vec2::splat(28.0), false, !pattern.is_empty(), lang::tr("ace_clear")).clicked() { pattern.clear(); }
    });
}
