use sh_assets::i18n as lang;
use super::{Choice, Zone, UiActions, UiState, UiTextures, skin};
use crate::ui_game_skin::{SkinButtonStyle, fitted_modal, skin_button_variant, window_content};
use egui::{Context, Rect, pos2, vec2};
use sh_assets::AssetDatabase;

//换养时记住原畜种，移除区域时不指定下一种动物。
pub(crate) struct Change {
    current: Option<u16>,
    next: Option<u16>,
}

impl Change {
    //具体损失在显示时重算，包含等待确认期间刚出生或捕获的动物。
    pub(super) fn new(zone: &Zone, next: Option<u16>) -> Self {
        Self { current: zone.current, next }
    }

    //确认前重新核对当前区域和目标定义，取消换养时回到选择列表。
    pub(super) fn confirm(self, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, zone: &Zone,
                          choices: &[Choice<'_>], state: &mut UiState, actions: &mut UiActions) {
        if zone.current != self.current { return; }
        let (question, action) = if let Some(next) = self.next {
            let Some(choice) = choices.iter().find(|c| c.value == next && !c.locked) else { return };
            (lang::trf("ui.animal_zones.make_sure_re_good_mood", &[format_args!("{}", choice.name)]), lang::tr("ui.animal_zones.replacement"))
        } else {
            (lang::trf("ui.animal_zones.confirm_remove_i_m_sure", &[format_args!("{}", zone.title)]), lang::tr("ui.animal_zones.remove"))
        };
        let size = vec2(468.0, 244.0);
        let (mut cancel, mut accept) = (false, false);
        let closed = fitted_modal(ctx, "animal_zone_change", size, |ui, _| {
            window_content(ui, tex, assets, &zone.title, size, false, |ui, tex| {
                let body = ui.available_rect_before_wrap();
                skin::region(ui, body.with_max_y(body.top() + 74.0), |ui| {
                    ui.vertical_centered(|ui| {
                        ui.label(question);
                        if let Some(loss) = &zone.loss { ui.colored_label(egui::Color32::GOLD, loss); }
                    });
                });
                let button = |x| Rect::from_min_size(pos2(body.center().x + x, body.bottom() - 44.0), vec2(142.0, 44.0));
                skin::region(ui, button(-148.0), |ui| {
                    cancel = skin_button_variant(ui, tex, assets, lang::tr("ui.animal_zones.cancel"), button(0.0).size(), SkinButtonStyle::Metal).clicked();
                });
                skin::region(ui, button(6.0), |ui| {
                    accept = skin_button_variant(ui, tex, assets, action, button(0.0).size(), SkinButtonStyle::Warn).clicked();
                });
            });
        });
        if closed || cancel {
            state.animal_palette = self.next.is_some();
            actions.closed_menu = true;
        } else if accept {
            actions.player_commands.push(zone.command(self.next.unwrap_or(0), self.next.is_none()));
            actions.clear_selection = self.next.is_none();
            actions.clicked_ui = true;
            actions.submenu_select = true;
        } else {
            state.animal_change = Some(self);
        }
    }
}
