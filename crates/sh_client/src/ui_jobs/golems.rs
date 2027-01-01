use egui::{Align2, Color32, Rect, Sense, Ui, Vec2, vec2};
use sh_assets::{AssetDatabase, i18n as lang};
use sh_sim::GameWorld;
use crate::{audio::SfxKind, ui::{SelectedTarget, UiActions, UiState}, ui_assets::UiTextures,
    ui_game_skin::skin_tab, ui_hud::skin};

//名册只列出已唤醒的本城魔像。名额还包括待安装的雕像，不能拿来当作部署数量。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    owner: u8, selected: Option<SelectedTarget>, state: &mut UiState, actions: &mut UiActions) -> bool {
    let golems = world.citizens.iter().filter(|c| c.owner == owner)
        .filter_map(|c| c.golem.map(|item| (c, item.kind)));
    let count = golems.clone().count();
    let key = ui.id().with(("golem_roster", owner));
    let mut active = ui.data(|data| data.get_temp::<bool>(key)).unwrap_or(false);
    ui.horizontal(|ui| {
        let size = vec2(164.0, 36.0);
        let title = lang::trf("ui.jobs.golems", &[format_args!("{count}")]);
        for (tab, label) in [(false, lang::tr("ui.dock.citizens")), (true, title.as_str())] {
            if skin_tab(ui, tex, assets, label, size, tab == active).clicked() {
                active = tab;
                ui.data_mut(|data| data.insert_temp(key, active));
                actions.clicked_ui = true;
            }
        }
        if active && count > 0 { ui.weak(lang::tr("ui.jobs.locate_golem")); }
    });
    if !active { return false; }

    let area = ui.available_rect_before_wrap();
    skin::well(ui, tex, assets, area);
    if count == 0 {
        skin::caption(ui, area, Align2::CENTER_CENTER, lang::tr("ui.jobs.no_golems"), 19.0, Color32::WHITE);
        return true;
    }
    let mut rows: Vec<_> = golems.collect();
    rows.sort_unstable_by_key(|(c, kind)| (kind.0, c.id));
    skin::region(ui, area.shrink(10.0), |ui| {
        //表头与内容预留相同的滚动条间距。
        let width = ui.available_width() - 20.0;
        let columns = |r: Rect| {
            let x = |p| r.left() + width * p;
            [r.with_min_x(r.left() + 60.0).with_max_x(x(0.29)),
                r.with_min_x(x(0.29)).with_max_x(x(0.63)), r.with_min_x(x(0.63)).with_max_x(x(0.89)),
                r.with_min_x(x(0.89)).with_max_x(x(1.0))]
        };
        let (header, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
        let titles = ["ui.jobs.name", "ui.jobs.golem_tasks", "ui.jobs.current_activity", "ui.jobs.golem_health"];
        for (rect, title) in columns(header).into_iter().zip(titles) {
            skin::caption(ui, rect, Align2::LEFT_CENTER, lang::tr(title), 18.0, Color32::GOLD);
        }
        egui::ScrollArea::vertical().id_salt("golems").show_rows(ui, 56.0, rows.len(), |ui, range| {
            for &(c, kind) in &rows[range] {
                let (r, response) = ui.allocate_exact_size(vec2(width, 56.0), Sense::click());
                let chosen = matches!(selected, Some(SelectedTarget::Citizen(id)) if id == c.id);
                if chosen || response.hovered() {
                    let tint = if chosen { Color32::from_rgb(143, 120, 70) } else { Color32::from_rgba_unmultiplied(143, 120, 70, 77) };
                    ui.painter().rect_filled(r, 0.0, tint);
                }
                let def = world.resources.get(kind);
                if let Some(icon) = def.meta.furniture.as_ref().and_then(|s| tex.subject_icon(ui.ctx(), assets, &s.placed_qb)) {
                    skin::icon(ui, &icon, Rect::from_min_size(r.min + vec2(4.0, 4.0), Vec2::splat(48.0)), Color32::WHITE);
                }
                let duty = c.golem_spec(world).unwrap().job.description();
                let task = c.status_text(&world.resources);
                let hp = format!("{:.0}/{:.0}", c.hp, c.max_hp);
                for (rect, text) in columns(r).into_iter().zip([c.name.as_str(), duty, &task, &hp]) {
                    skin::fitted_caption(ui, rect.shrink(3.0), Align2::LEFT_CENTER, text, 17.0, 13.0, Color32::WHITE);
                }
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(duty).clicked() {
                    actions.select_target = Some(SelectedTarget::Citizen(c.id));
                    actions.focus_pos = Some(c.pos);
                    actions.extra_sfx.push(SfxKind::UiFocus);
                    state.show_citizens_panel = false;
                }
            }
        });
    });
    true
}
