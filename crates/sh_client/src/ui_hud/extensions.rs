use crate::{ui::UiActions, ui_assets::UiTextures, ui_game_skin::{WindowPosition, game_window}};
use egui::{Context, pos2, vec2};
use sh_assets::{AssetDatabase, fixtures::Extension};
use sh_sim::{GameWorld, PlacedFurniture, PlayerCommand};

//各段按设施自己的朝向显示，整段伸出时只向房主发送一次最终长度。
pub(super) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, w: &GameWorld,
                   f: &PlacedFurniture, owner: u8, rule: &Extension, actions: &mut UiActions) {
    let mut open = true;
    game_window(ctx, tex, assets, "fixture_extension", "调整伸展长度",
        vec2(358.0, 86.0 + rule.axes.len() as f32 * 38.0),
        WindowPosition::TitleDrag(pos2(20.0, 60.0)), &mut open, |ui, _| {
            for (i, spec) in rule.axes.iter().enumerate() {
                let dir = match spec.direction {
                    [0, 1, 0] => "向上", [0, -1, 0] => "向下", [-1, 0, 0] => "向左",
                    [1, 0, 0] => "向右", [0, 0, -1] => "向前", _ => "向后",
                };
                let axis = i as u8;
                let n = f.extensions[i];
                ui.horizontal(|ui| {
                    ui.label(format!("{dir}   {n} / {}", rule.max_length));
                    for (text, mut length) in [("−", n.saturating_sub(1)), ("＋", n + 1), ("收回", 0), ("伸至尽头", n + 1)] {
                        let problem = w.extension_problem(owner, f, axis, length);
                        let button = ui.add_enabled(problem.is_none(), egui::Button::new(text));
                        if let Some(reason) = problem {
                            button.on_disabled_hover_text(reason);
                        } else if button.clicked() {
                            if text == "伸至尽头" {
                                while length < rule.max_length && w.extension_problem(owner, f, axis, length + 1).is_none() {
                                    length += 1;
                                }
                            }
                            actions.player_commands.push(PlayerCommand::ExtendFixture { furniture_id: f.id, axis, length });
                        }
                    }
                });
                ui.separator();
            }
        });
    if !open { actions.clear_selection = true; actions.closed_menu = true; }
}
