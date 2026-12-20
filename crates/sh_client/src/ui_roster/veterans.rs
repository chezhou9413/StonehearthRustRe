use sh_assets::i18n as lang;
use egui::{Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{ReEmbarkCitizen, TraitId};
use crate::ui_assets::UiTextures;
use crate::ui_hud::skin;

//卡片显示实际随行的居民，角色外观、职业和基础属性都取自同一份远征档案。
pub(super) fn card(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect, scale: f32, vet: &ReEmbarkCitizen) {
    let response = ui.allocate_rect(rect, Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    let ink = Color32::from_rgb(42, 33, 24);
    let accent = Color32::from_rgb(57, 73, 66);
    let paper = if response.hovered() { Color32::from_rgb(198, 181, 139) } else { Color32::from_rgb(180, 164, 126) };
    let area = |x, y, w, h| Rect::from_min_size(rect.min + vec2(x, y) * scale, vec2(w, h) * scale);
    painter.rect_filled(rect, 0.0, paper);
    painter.rect_stroke(rect, 0.0, Stroke::new((2.0 * scale).max(1.0), accent), StrokeKind::Inside);
    let portrait = area(12.0, 11.0, 122.0, 122.0);
    painter.rect_filled(portrait, 3.0 * scale, accent);
    let beard = vet.extra_traits.iter().any(|t| t == "stonehearth:traits:magnificent_beard");
    if let Some(image) = tex.get_or_render_member_portrait(ui.ctx(), assets, vet.race(), vet.outfit(), vet.appearance_id, beard) {
        skin::icon(ui, &image, portrait.shrink(3.0 * scale), Color32::WHITE);
    }
    let label = |r, align, text: &str, size: f32, color| {
        skin::fitted_caption(ui, r, align, text, size * scale, 14.0 * scale, color);
    };
    label(area(151.0, 9.0, 308.0, 42.0), Align2::LEFT_CENTER, &vet.name, 27.0, ink);
    let job = lang::trf("ui.roster.level", &[format_args!("{}", vet.job().localized_label()), format_args!("{}", vet.job_level)]);
    label(area(151.0, 51.0, 308.0, 32.0), Align2::LEFT_CENTER, &job, 20.0, accent);
    for (index, (name, stat)) in [(lang::tr("ui.roster.mind"), vet.mind), (lang::tr("ui.roster.body"), vet.body), (lang::tr("ui.roster.spirit"), vet.spirit)].into_iter().enumerate() {
        let slot = area(151.0 + index as f32 * 105.0, 92.0, 97.0, 39.0);
        painter.rect_filled(slot, 3.0 * scale, Color32::from_white_alpha(42));
        label(slot, Align2::CENTER_CENTER, &format!("{name} {stat}"), 18.0, ink);
    }
    let strip = area(2.0, 145.0, 472.0, 50.0);
    painter.rect_filled(strip, 0.0, accent);
    label(area(12.0, 145.0, 122.0, 50.0), Align2::CENTER_CENTER, lang::tr("ui.roster.expedition"), 20.0, Color32::from_rgb(255, 217, 124));
    let mut traits: Vec<_> = vet.traits.iter().filter_map(|&id| TraitId::ALL.get(id as usize).map(|t| t.label())).collect();
    if let Some(data) = &assets.resources.vanilla {
        traits.extend(vet.extra_traits.iter().filter_map(|uri| data.traits_thoughts.get_trait(uri).map(|t| t.display_name.as_str())));
    }
    let text = if traits.is_empty() { lang::tr("ui.roster.keep_job_equipment").to_owned() } else { traits.join(" · ") };
    label(area(151.0, 145.0, 308.0, 50.0), Align2::LEFT_CENTER, &text, 17.0, Color32::WHITE);
    response.on_hover_ui(|ui| {
        ui.strong(format!("{}　{job}", vet.name));
        ui.label(text);
        for item in vet.gear.slots.iter().flatten() { ui.label(format!("{} · {}", item.name, item.quality.label())); }
        ui.weak(lang::tr("ui.roster.joins_new_camp_stays_party"));
    });
}
