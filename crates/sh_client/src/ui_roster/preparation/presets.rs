use super::*;
use crate::settings::GameSettings;

//选中的方案先存在书页草稿里，确认才改动其他成员，关闭书页即可放弃。
#[derive(Default)]
pub(crate) struct Selection {
    pending: Vec<[u8; 3]>,
    selected: Option<usize>,
    saved: Option<usize>,
}

impl Selection {
    //只套用名册同一位置的基础三维，姓名、种族、特性和装束保留当前设置。
    pub(super) fn apply(self, roster: &mut [RosterMember]) {
        for (member, stats) in roster.iter_mut().zip(self.pending) {
            [member.mind, member.body, member.spirit] = stats;
            member.prepared = true;
            member.locked = true;
        }
    }

    //使用和保存都从书页底部向上展开，覆盖前显示槽位、人数和各成员的点数。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect,
        roster: &[RosterMember], index: usize, draft: &mut RosterMember, settings: &mut GameSettings, actions: &mut UiActions) {
        for save in [true, false] {
            let (text, style, x) = if save {
                let label = self.saved.map_or_else(|| lang::tr("ui.roster.save_preset").to_owned(),
                    |n| lang::trf("ui.roster.saved_preset", &[format_args!("{}", n + 1)]));
                (label, SkinButtonStyle::Metal, 0.0)
            } else {
                let label = self.selected.map_or_else(|| lang::tr("ui.roster.use_preset").to_owned(),
                    |n| lang::trf("ui.roster.using_preset", &[format_args!("{}", n + 1)]));
                (label, SkinButtonStyle::Blue, 218.0)
            };
            let area = Rect::from_min_size(rect.min + vec2(x, 0.0), vec2(206.0, 48.0));
            skin::region(ui, area, |ui| {
                let response = skin_button_variant(ui, tex, assets, &text, area.size(), style)
                    .on_hover_text(lang::tr("ui.roster.preset_hint"));
                let id = ui.id().with(("roster_preset", save));
                if response.clicked() { ui.memory_mut(|m| m.toggle_popup(id)); }
                egui::popup_above_or_below_widget(ui, id, &response, egui::AboveOrBelow::Above,
                    egui::PopupCloseBehavior::CloseOnClick, |ui| {
                    for (n, slot) in settings.roster_presets.iter_mut().enumerate() {
                        let usable = slot.len() == roster.len() && slot.iter().flatten().all(|v| (1..=6).contains(v));
                        let key = if slot.is_empty() { "ui.roster.empty_preset" } else if save {
                            "ui.roster.replace_preset"
                        } else { "ui.roster.preset_size" };
                        let label = lang::trf(key, &[format_args!("{}", n + 1), format_args!("{}", slot.len())]);
                        let button = ui.add_enabled_ui(save || usable, |ui| {
                            skin_button_variant(ui, tex, assets, &label, vec2(196.0, 34.0), SkinButtonStyle::Metal)
                        }).inner.on_disabled_hover_text(lang::tr("ui.roster.preset_size_hint"));
                        if !slot.is_empty() && button.hovered() {
                            button.clone().on_hover_ui(|ui| {
                                for (row, [mind, body, spirit]) in slot.iter().enumerate() {
                                    ui.label(format!("{}   {mind} / {body} / {spirit}", row + 1));
                                }
                            });
                        }
                        if !button.clicked() { continue; }
                        if save {
                            *slot = if self.pending.is_empty() {
                                roster.iter().map(|m| [m.mind, m.body, m.spirit]).collect()
                            } else { self.pending.clone() };
                            slot[index] = [draft.mind, draft.body, draft.spirit];
                            self.saved = Some(n);
                            actions.save_settings = true;
                        } else {
                            self.pending.clone_from(slot);
                            [draft.mind, draft.body, draft.spirit] = slot[index];
                            self.selected = Some(n);
                            self.saved = None;
                        }
                        actions.small_click = true;
                    }
                });
            });
        }
    }
}
