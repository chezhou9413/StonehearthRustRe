use super::*;
use crate::settings::{GameSettings, RosterPresetMember};

impl RosterPresetMember {
    //属性方案保留名册生成的特性，完整方案也能明确保存空特性。
    fn capture(member: &RosterMember, stats_only: bool) -> Self {
        let stats = [member.mind, member.body, member.spirit];
        if stats_only { Self::Stats(stats) } else {
            Self::Full { stats, traits: member.trait_keys().map(str::to_owned).collect() }
        }
    }

    //读取原始三维供预览和套用。
    fn stats(&self) -> [u8; 3] {
        match self { Self::Stats(stats) | Self::Full { stats, .. } => *stats }
    }

    //先在副本上检查性别、特性冲突和模组上限，整队可用才允许套用。
    fn restore(&self, mut member: RosterMember, assets: &AssetDatabase) -> Option<RosterMember> {
        [member.mind, member.body, member.spirit] = self.stats();
        let rules = assets.resources.embark_editor?;
        if let Self::Full { traits, .. } = self {
            member.traits.clear();
            member.extra_traits.clear();
            for key in traits {
                let entry = assets.vanilla.traits_thoughts.get_trait(key)?;
                if !member.can_add_trait(&assets.vanilla, entry, rules) { return None; }
                member.toggle_trait(key);
            }
        }
        member.valid_choices(&assets.vanilla, rules).then_some(member)
    }
}

//选中的方案先存在书页草稿里，确认才改动其他成员，关闭书页即可放弃。
#[derive(Default)]
pub(crate) struct Selection {
    pending: Vec<RosterMember>,
    stats_only: bool,
    selected: Option<usize>,
    saved: Option<usize>,
}

impl Selection {
    //确认后才锁定整队，当前页的草稿由编辑器写回。
    pub(super) fn apply(self, roster: &mut [RosterMember]) {
        for (member, next) in roster.iter_mut().zip(self.pending) {
            *member = next;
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
                    egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                    if save {
                        ui.checkbox(&mut self.stats_only, lang::tr("ui.roster.preset_stats_only"));
                    }
                    for (n, slot) in settings.roster_presets.iter_mut().enumerate() {
                        let restored = if save || slot.len() != roster.len() { None } else {
                            slot.iter().enumerate().map(|(i, entry)| {
                                let member = if i == index { &*draft } else { &roster[i] };
                                entry.restore(member.clone(), assets)
                            }).collect::<Option<Vec<_>>>()
                        };
                        let key = if slot.is_empty() { "ui.roster.empty_preset" } else if save {
                            "ui.roster.replace_preset"
                        } else { "ui.roster.preset_size" };
                        let label = lang::trf(key, &[format_args!("{}", n + 1), format_args!("{}", slot.len())]);
                        let button = ui.add_enabled_ui(save || restored.is_some(), |ui| {
                            skin_button_variant(ui, tex, assets, &label, vec2(196.0, 34.0), SkinButtonStyle::Metal)
                        }).inner.on_disabled_hover_text(lang::tr("ui.roster.preset_size_hint"));
                        if !slot.is_empty() && button.hovered() {
                            button.clone().on_hover_ui(|ui| {
                                for (row, entry) in slot.iter().enumerate() {
                                    let [mind, body, spirit] = entry.stats();
                                    ui.label(format!("{}   {mind} / {body} / {spirit}", row + 1));
                                    if let RosterPresetMember::Full { traits, .. } = entry {
                                        ui.small(traits.iter().map(|k| assets.vanilla.traits_thoughts.get_trait(k)
                                            .map_or(k.as_str(), |t| t.display_name.as_str())).collect::<Vec<_>>().join(" / "));
                                    }
                                }
                            });
                        }
                        if !button.clicked() { continue; }
                        if save {
                            let party = if self.pending.is_empty() { roster } else { &self.pending };
                            *slot = party.iter().enumerate().map(|(i, member)| {
                                RosterPresetMember::capture(if i == index { draft } else { member }, self.stats_only)
                            }).collect();
                            self.saved = Some(n);
                            actions.save_settings = true;
                        } else if let Some(party) = restored {
                            draft.clone_from(&party[index]);
                            self.pending = party;
                            self.selected = Some(n);
                            self.saved = None;
                        }
                        ui.memory_mut(|m| m.close_popup());
                        actions.small_click = true;
                    }
                });
            });
        }
    }
}
