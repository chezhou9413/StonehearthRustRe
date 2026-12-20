use sh_assets::i18n as lang;
use crate::{ui::UiActions, ui_assets::UiTextures, ui_game_skin::{WindowPosition, game_window}};
use egui::{Context, pos2, vec2};
use sh_assets::{AssetDatabase, fixtures::Extension};
use sh_sim::{GameWorld, PlacedFurniture, PlayerCommand};

//各段按设施自己的朝向显示，整段伸出时只向房主发送一次最终长度。
pub(super) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, w: &GameWorld,
                   f: &PlacedFurniture, owner: u8, rule: &Extension, actions: &mut UiActions) {
    let mut open = true;
    game_window(ctx, tex, assets, "fixture_extension", lang::tr("ui.hud.adjust_extension_length"),
        vec2(358.0, 86.0 + rule.axes.len() as f32 * 38.0),
        WindowPosition::TitleDrag(pos2(20.0, 60.0)), &mut open, |ui, _| {
            for (i, spec) in rule.axes.iter().enumerate() {
                let dir = match spec.direction {
                    [0, 1, 0] => lang::tr("ui.hud.up"), [0, -1, 0] => lang::tr("ui.hud.down"), [-1, 0, 0] => lang::tr("ui.hud.left"),
                    [1, 0, 0] => lang::tr("ui.hud.right"), [0, 0, -1] => lang::tr("ui.hud.forward"), _ => lang::tr("ui.hud.back"),
                };
                let axis = i as u8;
                let n = f.extensions[i];
                ui.horizontal(|ui| {
                    ui.label(format!("{dir}   {n} / {}", rule.max_length));
                    for (text, mut length, extend) in [("−", n.saturating_sub(1), false), ("＋", n + 1, false), (lang::tr("ui.hud.retract"), 0, false), (lang::tr("ui.hud.extend_fully"), n + 1, true)] {
                        let problem = w.extension_problem(owner, f, axis, length);
                        let button = ui.add_enabled(problem.is_none(), egui::Button::new(text));
                        if let Some(reason) = problem {
                            button.on_disabled_hover_text(reason);
                        } else if button.clicked() {
                            if extend {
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
