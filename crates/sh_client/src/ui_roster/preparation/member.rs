use super::*;
use egui::{ComboBox, TextEdit};
use sh_sim::{CitizenGender, CitizenRace, HumanAppearanceSpec as Look, OutfitStyle};
use crate::ui_character_sheet::{trait_description, trait_tooltip};
use crate::ui_roster::draw_light_blue_stepper;

//三维数值按基础属性编辑，肖像下方同时显示种族和模组修正后的结果。
pub(super) fn appearance(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, page: Rect, m: &mut RosterMember) {
    let data = &assets.vanilla;
    let port = Rect::from_min_size(page.min + vec2(0.0, 6.0), Vec2::splat(154.0));
    skin::picture(ui, tex, assets, "stonehearth/ui/shell/select_roster/images/portrait_bg.png", port);
    skin::region(ui, Rect::from_min_max(page.min + vec2(170.0, 6.0), page.right_top() + vec2(0.0, 164.0)), |ui| {
        ui.spacing_mut().interact_size.y = 32.0;
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.add_sized([ui.available_width(), 35.0], TextEdit::singleline(&mut m.name)
            .char_limit(40).hint_text(lang::tr("ui.roster.name")).font(egui::FontId::proportional(19.0)));
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("race").width(156.0).truncate().selected_text(m.race.label(data)).show_ui(ui, |ui| {
                for race in data.races.choices() {
                    if ui.selectable_label(m.race == race, race.label(data)).clicked() { m.set_race(race, data); }
                }
            });
            ui.add_enabled_ui(!m.race.female_only(data), |ui| {
                ComboBox::from_id_salt("gender").width(112.0).selected_text(m.gender.label()).show_ui(ui, |ui| {
                    for gender in [CitizenGender::Female, CitizenGender::Male] {
                        ui.selectable_value(&mut m.gender, gender, gender.label());
                    }
                });
            });
        });
        if !matches!(m.race, CitizenRace::Custom(_)) {
            ComboBox::from_id_salt("clothes").width(ui.available_width()).truncate()
                .selected_text(lang::trf("ui.roster.outfit", &[format_args!("{}", m.outfit_style.label())])).show_ui(ui, |ui| {
                    for style in OutfitStyle::ALL { ui.selectable_value(&mut m.outfit_style, style, style.label()); }
                });
        }
    });
    let female = m.gender == CitizenGender::Female;
    if female { m.face_hair = 0; }
    let mut hairs = if female { Look::FEMALE_HAIR_COUNT } else { Look::MALE_HAIR_COUNT };
    let custom = matches!(m.race, CitizenRace::Custom(_));
    if let CitizenRace::Custom(i) = m.race {
        hairs = usize::from(hairs).min(data.races.defs[i as usize].bodies.len()) as u8;
    }
    m.hair_style %= hairs;
    let hair = if custom { (m.hair_style + 1).to_string() }
        else if m.hair_style == 0 { lang::tr("ui.roster.none").to_owned() } else { m.hair_style.to_string() };
    step(ui, tex, assets, page, 0, if custom { "prepare_carefully.model" } else { "ui.roster.hairstyle" },
        &hair, &mut m.hair_style, hairs);
    if !custom {
        let eyes = ["prepare_carefully.blue", "prepare_carefully.brown", "prepare_carefully.green",
            "prepare_carefully.hazel", "prepare_carefully.aqua", "prepare_carefully.black"];
        for (i, key, options, value) in [
            (1, "ui.roster.hair_color", Look::HAIR_COLOR_LABELS.as_slice(), &mut m.hair_color),
            (2, "ui.roster.skin_tone", Look::SKIN_LABELS.as_slice(), &mut m.skin_color),
            (3, "prepare_carefully.eyes", eyes.as_slice(), &mut m.eye_color),
            (4, "ui.roster.facial_hair", Look::MALE_FACE_HAIR_LABELS.as_slice(), &mut m.face_hair),
        ] {
            if i == 4 && female { continue; }
            step(ui, tex, assets, page, i, key, lang::tr(options[*value as usize]), value, options.len() as u8);
        }
    }
    let stats = page.with_min_y(page.top() + 394.0);
    skin::region(ui, stats, |ui| {
        heading(ui, lang::tr("prepare_carefully.base"));
        ui.columns(3, |cols| {
            for (col, (label, value)) in cols.iter_mut().zip([
                ("ui.roster.mind", &mut m.mind), ("ui.roster.body", &mut m.body), ("ui.roster.spirit", &mut m.spirit),
            ]) {
                col.label(RichText::new(lang::tr(label)).size(16.0).color(INK));
                col.spacing_mut().slider_width = col.available_width() - 53.0;
                col.add(egui::Slider::new(value, 1..=6));
            }
        });
        let [mind, body, spirit] = m.initial_attributes(&assets.resources);
        ui.label(RichText::new(lang::trf("prepare_carefully.actual", &[format_args!("{mind}"), format_args!("{body}"),
            format_args!("{spirit}")])).size(15.0).strong().color(INK));
    });
    let beard = m.extra_traits.iter().any(|t| t == "stonehearth:traits:magnificent_beard");
    if let Some(image) = tex.get_or_render_member_portrait(ui.ctx(), assets, m.race, m.outfit_style, m.appearance_id(), beard) {
        paint_icon_contain(ui.painter(), port.shrink(5.0), &image, Color32::WHITE);
    }
}

//沿用名册的蓝色步进按钮，造型选项按当前模型数量循环。
#[allow(clippy::too_many_arguments)]
fn step(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, page: Rect, slot: usize,
    key: &'static str, text: &str, value: &mut u8, count: u8) {
    let width = (page.width() - 16.0) * 0.5;
    let at = page.min + vec2((slot % 2) as f32 * (width + 16.0), 170.0 + (slot / 2) as f32 * 74.0);
    let rect = Rect::from_min_size(at, vec2(width, 44.0));
    let change = draw_light_blue_stepper(ui, &ui.ctx().clone(), tex, assets, rect, 1.0, text, lang::tr(key), count > 1);
    *value = (i32::from(*value) + change).rem_euclid(i32::from(count)) as u8;
}

//已选特性始终可移除，所有待选项按性别、同组和双向互斥条件检查。
pub(super) fn traits(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, page: Rect, m: &mut RosterMember,
    search: &mut String, rules: EmbarkEditor) {
    skin::region(ui, page, |ui| {
        ui.horizontal(|ui| {
            heading(ui, lang::trf("prepare_carefully.traits", &[format_args!("{}", m.trait_keys().count()), format_args!("{}", rules.max_traits)]));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if skin_button_variant(ui, tex, assets, lang::tr("prepare_carefully.clear_traits"),
                    vec2(132.0, 34.0), SkinButtonStyle::Metal).clicked() {
                    m.traits.clear();
                    m.extra_traits.clear();
                }
            });
        });
        skin::search(ui, tex, search, lang::tr("prepare_carefully.filter_traits"), ui.available_width());
        let query = search.trim().to_lowercase();
        let mut choices: Vec<_> = assets.vanilla.traits_thoughts.traits.iter().filter_map(|entry| {
            let selected = m.trait_keys().any(|key| key == entry.uri);
            if !selected && !m.can_choose(entry) { return None; }
            if !query.is_empty() && !entry.display_name.to_lowercase().contains(&query)
                && !entry.description.to_lowercase().contains(&query) { return None; }
            Some((selected, entry))
        }).collect();
        choices.sort_by_key(|(selected, _)| !*selected);
        let scroll = egui::ScrollArea::vertical().id_salt(("traits", &query));
        scroll.show_rows(ui, 55.0, choices.len(), |ui, rows| {
            for &(selected, entry) in &choices[rows] {
                let enabled = selected || m.can_add_trait(&assets.vanilla, entry, rules);
                let (row, response) = ui.allocate_exact_size(vec2(ui.available_width(), 55.0),
                    if enabled { Sense::click() } else { Sense::hover() });
                let bg = if selected { SELECTED } else if enabled && response.hovered() { Color32::from_white_alpha(90) }
                    else { Color32::from_black_alpha(22) };
                ui.painter().rect_filled(row, 3.0, bg);
                if let Some(path) = &entry.icon_path && let Some(icon) = tex.get_or_load_icon(ui.ctx(), assets, path) {
                    paint_icon_contain(ui.painter(), Rect::from_min_size(row.min + vec2(5.0, 7.0), vec2(60.0, 40.0)), &icon, Color32::WHITE);
                }
                let label = row.with_min_x(row.left() + 73.0).with_max_x(row.right() - 39.0);
                row_label(ui, label.with_max_y(row.center().y), &entry.display_name);
                row_label(ui, label.with_min_y(row.center().y), &trait_description(&entry.description, &m.name));
                if enabled {
                    ui.painter().text(row.right_center() - vec2(18.0, 0.0), Align2::CENTER_CENTER,
                        if selected { "−" } else { "+" }, egui::FontId::proportional(27.0), INK);
                } else {
                    ui.painter().rect_filled(row, 3.0, Color32::from_rgba_unmultiplied(205, 193, 162, 135));
                }
                if response.clicked() { m.toggle_trait(&entry.uri); }
                trait_tooltip(response, &m.name, &entry.display_name, &entry.description);
            }
        });
    });
}
