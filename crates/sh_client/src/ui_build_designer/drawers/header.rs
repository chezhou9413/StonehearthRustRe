use sh_assets::i18n as lang;
use super::*;

//固定在格子上方的配件检索、当前物品定位和窗口控制。
pub(super) fn draw(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, state: &mut UiState, actions: &mut UiActions,
    tab_idx: u8, tab: &sh_assets::gameplay::FixtureTab, choices: &FixtureChoices, draft: &stock::DraftStock,
    active: Option<sh_sim::ResourceId>, quality: Option<u8>,
) -> (egui::Id, Option<results::Step>, bool) {
    let title = lang::label(&tab.title);
    let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), SEARCH_HEIGHT), Sense::hover());
    let close = header.with_min_x(header.right() - 28.0);
    let expanded = state.custom_build.expanded_drawer == Some(BuildDrawer::Fixtures(tab_idx));
    let expand = header.with_min_x(close.left() - 52.0).with_max_x(close.left() - 4.0);
    let stock_right = if expanded { header.right() } else { expand.left() - 4.0 };
    let stock_btn = header.with_min_x(stock_right - 68.0).with_max_x(stock_right);
    let title_size = ui.painter().layout_no_wrap(title.to_owned(), crate::ui_game_skin::blueprint_font(16.0), Color32::WHITE).size();
    let title_w = (title_size.x + 8.0).clamp(44.0, 83.0);
    let search = header.with_min_x(header.left() + title_w + 5.0).with_max_x(stock_btn.left() - 4.0);
    let query = &mut state.custom_build.fixture_search[tab_idx as usize];
    let stock_only = &mut state.custom_build.fixture_stock_only[tab_idx as usize];
    let target = active.and_then(|id| {
        let group = tab.groups.iter().position(|g| g.items.iter().any(|&(_, item)| item == id))?;
        let slot = sh_sim::storage::ItemQuality::from_u8(quality.unwrap_or(1)) as usize - 1;
        let stocked = choices.supply.counts()[id.0 as usize][slot] > 0;
        let allowed = stocked || (slot == 0 && choices.craftable[id.0 as usize]);
        Some((id, group, stocked, allowed))
    });
    let selected = target.map(|(id, _, _, allowed)| (assets.resources.get(id).display_name.as_str(), allowed));
    let locate_item = sections::title(ui, header.with_max_x(search.left() - 5.0), title, selected);
    if locate_item && let Some((id, group, stocked, _)) = target {
        if !stocked { *stock_only = false; }
        if !query.trim().is_empty() && !choices.group(assets, &tab.groups[group], draft,
            &query.trim().to_lowercase(), *stock_only, state.dev_god_mode).iter().any(|item| item.matches(id, quality)) {
            query.clear();
            let field = search::id(BuildDrawer::Fixtures(tab_idx));
            egui::TextEdit::store_state(ui.ctx(), field, Default::default());
        }
        actions.clicked_ui = true;
        actions.sfx.push(crate::audio::SfxKind::BuildButton);
    }
    let hint = if search.width() < 152.0 { lang::tr("ui.build_designer.search") } else if search.width() < 228.0 { lang::tr("ui.build_designer.name_quality") } else { lang::tr("ui.build_designer.name_quality_re_placeable_need") };
    let (search_id, step) = crate::ui_build_templates::paper_search(ui, tex, assets, search, query, hint,
        "stonehearth/ui/game/modes/build_mode/building_designer_3/fixture_list/images/search_icon.png",
        BuildDrawer::Fixtures(tab_idx));
    skin::region(ui, stock_btn, |ui| {
        let tip = if *stock_only { lang::tr("ui.build_designer.show_all_them_including_spare") } else { lang::tr("ui.build_designer.only_physical_accessories_shown_city") };
        if paper_btn(ui, lang::tr("ui.build_designer.inventory_only"), *stock_only, stock_btn.size()).on_hover_text(tip).clicked() {
            *stock_only = !*stock_only;
            actions.sfx.push(crate::audio::SfxKind::BuildButton);
        }
    });
    if !expanded {
        skin::region(ui, expand, |ui| {
            if paper_btn(ui, lang::tr("ui.build_designer.zoom"), false, expand.size()).on_hover_text(lang::tr("ui.build_designer.zoom_browsing_accessories_list")).clicked() {
                state.custom_build.expanded_drawer = Some(BuildDrawer::Fixtures(tab_idx));
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
                actions.clicked_ui = true;
            }
        });
        skin::region(ui, close, |ui| {
            if paper_btn(ui, "×", false, close.size()).on_hover_text(lang::tr("ui.build_designer.close_accessories_list")).clicked() {
                let drawer = BuildDrawer::Fixtures(tab_idx);
                state.custom_build.close_drawer(drawer);
                actions.sfx.push(drawer.sound());
            }
        });
    }
    (search_id, step, locate_item)
}
