use super::{GameWorld, ToolMode, UiActions, UiState, Ui, lang};

//预设只存款式顺序，品质和存货在本局重新检查。
pub(super) fn draw(ui: &mut Ui, world: &GameWorld, stock: &[[u32; 4]], state: &mut UiState,
    tool: &mut ToolMode, actions: &mut UiActions, settings: &mut crate::settings::GameSettings) {
    let name = |uri: &String| world.resources.find(uri)
        .map(|id| world.resources.get(id).display_name.as_str()).unwrap_or("?");
    let title = |pattern: &[String]| pattern.iter().map(name).collect::<Vec<_>>().join(" → ");
    ui.horizontal(|ui| {
        if ui.selectable_label(state.editing_fence, lang::tr("ace_pattern")).clicked() {
            state.editing_fence = !state.editing_fence;
            state.placing_fence = false;
            if *tool == ToolMode::PlaceFurniture { *tool = ToolMode::Select; }
        }
        if !settings.fence_presets.is_empty() {
            ui.menu_button(lang::tr("ace_presets"), |ui| {
                let mut remove = None;
                for (index, pattern) in settings.fence_presets.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button("×").clicked() { remove = Some(index); }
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
    let available = !pattern.is_empty() && pattern.iter().all(|uri| {
        world.resources.find(uri).is_some_and(|id| world.resources.get(id).meta.furniture.as_ref()
            .is_some_and(|s| s.fence.is_some()) && (state.dev_god_mode || stock[id.0 as usize].iter().any(|&n| n > 0)))
    });
    ui.horizontal(|ui| {
        if ui.add_enabled(available, egui::Button::new(lang::tr("ace_fence_place")))
            .on_disabled_hover_text(lang::tr("ace_fence_missing")).clicked() {
            state.selected_furniture_uri = pattern.first().cloned();
            state.selected_furniture_source = None;
            state.placement_rot_steps = 0;
            state.editing_fence = false;
            state.placing_fence = true;
            *tool = ToolMode::PlaceFurniture;
            actions.clear_selection = true;
        }
        if ui.add_enabled(!pattern.is_empty() && !settings.fence_presets.contains(pattern),
            egui::Button::new(lang::tr("ace_save_pattern"))).clicked() {
            settings.fence_presets.push(pattern.clone());
            actions.save_settings = true;
        }
        if ui.button(lang::tr("ace_clear")).clicked() { pattern.clear(); }
    });
}
