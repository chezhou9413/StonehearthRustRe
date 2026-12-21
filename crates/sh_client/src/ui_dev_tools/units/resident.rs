use super::*;
use sh_assets::vanilla::VanillaData;
use sh_sim::{Citizen, CitizenRace, DevAttribute, TraitId};

impl UnitTools {
    //每帧读取当前居民，连续编辑时保留搜索词和两栏各自的滚动位置。
    pub(super) fn resident_editor(&mut self, ui: &mut egui::Ui, tex: &mut UiTextures, assets: &AssetDatabase,
        world: &GameWorld, c: &Citizen) -> Option<DevAction> {
        let mut submit = None;
        if let Some(reason) = world.dev_attribute_blocked(c) {
            ui.label(reason);
            if c.race == CitizenRace::Construct { return None; }
        } else {
            submit = attribute_controls(ui, tex, assets, c);
            if self.result.is_empty() { ui.label(lang::tr("ui.dev_tools.stats_hint")); }
        }
        self.feedback(ui);
        let Some(data) = world.resources.vanilla.as_ref() else {
            ui.label(lang::tr("sim.dev_ops.feature_directory_loaded"));
            return submit;
        };
        let query = self.search(ui);
        let catalog = &data.traits_thoughts;
        //按实际持有的标识列出左栏，定义被移除的扩展特性也允许清理。
        let owned = c.traits.iter().map(|t| t.uri()).chain(c.extra_traits.iter().map(String::as_str)
            .filter(|uri| !c.traits.iter().any(|t| t.uri() == *uri)));
        let held = owned.filter(|&uri| {
            let name = catalog.get_trait(uri).map_or(uri, |d| d.display_name.as_str());
            matches_search(&query, name, uri)
        }).collect::<Vec<_>>();
        let available = catalog.traits.iter().filter(|d| !c.has_trait_uri(&d.uri) && matches_search(&query, &d.display_name, &d.uri))
            .map(|d| d.uri.as_str()).collect::<Vec<_>>();
        ui.columns_const::<2, _>(|cols| {
            for (ui, (remove, list)) in cols.iter_mut().zip([(true, held), (false, available)]) {
                let title = if remove { lang::tr("ui.dev_tools.owned_traits") } else { lang::tr("ui.dev_tools.available_traits") };
                skin_section_bar(ui, tex, assets, title);
                let well = ui.available_rect_before_wrap();
                ui.allocate_rect(well, Sense::hover());
                skin::well(ui, tex, assets, well);
                skin::region(ui, well.shrink(8.0), |ui| {
                    if list.is_empty() {
                        ui.label(if remove && query.is_empty() { lang::tr("ui.dev_tools.no_traits") }
                            else { lang::tr("ui.dev_tools.eligible_options_found") });
                        return;
                    }
                    ScrollArea::vertical().id_salt(("dev_traits", c.id, remove, &query)).show_rows(ui, 34.0, list.len(), |ui, range| {
                        for &uri in &list[range] {
                            if trait_button(ui, tex, assets, data, c, uri, remove) {
                                submit = Some(if remove { DevAction::RemoveTrait(c.id, uri.to_owned()) }
                                    else { DevAction::AddTrait(c.id, uri.to_owned()) });
                            }
                        }
                    });
                });
            }
        });
        submit
    }
}

//冲突项显示禁用原因，移除伴宠特性前提示放生后果。
fn trait_button(ui: &mut egui::Ui, tex: &mut UiTextures, assets: &AssetDatabase, data: &VanillaData,
    c: &Citizen, uri: &str, remove: bool) -> bool {
    let def = data.traits_thoughts.get_trait(uri);
    let name = def.map_or(uri, |d| d.display_name.as_str());
    let reason = if remove { None } else { def.and_then(|d| c.trait_conflict(data, d)) };
    let companion = uri == TraitId::AnimalCompanion.uri() || def.is_some_and(|d| d.companion.is_some());
    let label = if let Some(reason) = reason { format!("{name} · {reason}") }
        else if remove && companion { format!("{name} · {}", lang::tr("ui.dev_tools.release_companion")) }
        else { name.to_owned() };
    let style = if remove { SkinButtonStyle::Red } else { SkinButtonStyle::Green };
    let response = ui.add_enabled_ui(reason.is_none(), |ui| {
        skin_button_variant(ui, tex, assets, &label, Vec2::new(ui.available_width(), 34.0), style)
    }).inner;
    let clicked = response.clicked();
    if let Some(reason) = reason {
        response.on_disabled_hover_text(reason);
    } else if let Some(def) = def {
        crate::ui_character_sheet::trait_tooltip(response, &c.name, &label, &def.description);
    }
    clicked
}

//沿用名册中的三维配色，数值两侧的按钮每次只调整一点。
fn attribute_controls(ui: &mut egui::Ui, tex: &mut UiTextures, assets: &AssetDatabase, c: &Citizen) -> Option<DevAction> {
    let mut submit = None;
    let attributes = [
        (DevAttribute::Mind, Color32::from_rgb(255, 208, 73)),
        (DevAttribute::Body, Color32::from_rgb(248, 103, 82)),
        (DevAttribute::Spirit, Color32::from_rgb(54, 200, 255)),
    ];
    ui.columns_const::<3, _>(|cols| {
        for (ui, (attribute, color)) in cols.iter_mut().zip(attributes) {
            ui.horizontal(|ui| {
                let size = Vec2::new(36.0, 34.0);
                let width = ui.available_width() - 2.0 * (size.x + ui.spacing().item_spacing.x);
                let mut button = |ui: &mut egui::Ui, step, text: &str, style| {
                    if ui.add_enabled_ui(attribute.can_adjust(c, step), |ui| {
                        skin_button_variant(ui, tex, assets, text, size, style)
                    }).inner.clicked() {
                        submit = Some(DevAction::AdjustAttribute(c.id, attribute, step));
                    }
                };
                button(ui, -1, "−", SkinButtonStyle::Red);
                let text = format!("{}  {}", attribute.label(), attribute.base(c));
                ui.add_sized(Vec2::new(width, size.y), egui::Label::new(RichText::new(text).strong().color(color).size(18.0)));
                button(ui, 1, "+", SkinButtonStyle::Green);
            });
        }
    });
    submit
}
