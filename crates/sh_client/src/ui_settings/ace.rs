use super::{AssetDatabase, GameSettings, UiTextures, checkbox, lang};
use egui::Ui;

//只展示已挂载扩展可用的选项，城镇行为由房主同步，镜头和存档偏好只作用于本机。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, settings: &mut GameSettings) {
    let prefs = &mut settings.ace;
    ui.heading(lang::tr("ace_supply"));
    ui.horizontal_wrapped(|ui| {
        use sh_sim::shop::MarketNotice;
        ui.label(lang::tr("ui.hud.announcements_visits"));
        for (value, key) in [(MarketNotice::All, "ui.hud.all"), (MarketNotice::Exclusive, "ui.hud.only"), (MarketNotice::None, "ui.hud.close")] {
            ui.selectable_value(&mut prefs.merchant_notifications, value, lang::tr(key));
        }
    });
    checkbox(ui, tex, assets, lang::tr("ace_warn_ingredients"), &mut prefs.show_unreachable_ingredients_notification);
    checkbox(ui, tex, assets, lang::tr("ace_warn_food"), &mut prefs.show_food_unfindable_notification);
    checkbox(ui, tex, assets, lang::tr("ace_replace"), &mut prefs.auto_craft_killed_items);
    checkbox(ui, tex, assets, lang::tr("ace_party"), &mut prefs.issue_party_commands_when_job_disabled);
    checkbox(ui, tex, assets, lang::tr("ace_ladders"), &mut prefs.auto_remove_mining_zone_ladders);
    checkbox(ui, tex, assets, lang::tr("ace_storage"), &mut prefs.use_quest_storage);
    if prefs.use_quest_storage {
        checkbox(ui, tex, assets, lang::tr("ace_auto_storage"), &mut prefs.auto_enable_quest_storage);
    }
    checkbox(ui, tex, assets, lang::tr("ace_auto_craft_recipe_dependencies"), &mut prefs.auto_craft_recipe_dependencies);
    checkbox(ui, tex, assets, lang::tr("ace_update_maintain_orders"), &mut prefs.update_maintain_orders);
    ui.horizontal_wrapped(|ui| {
        ui.label(lang::tr("ace_recipe_scope"));
        for (i, key) in ["ace_search_name", "ace_search_description", "ace_search_ingredients"].iter().enumerate() {
            if ui.checkbox(&mut settings.recipe_search[i], lang::tr(key)).changed() && !settings.recipe_search.contains(&true) {
                settings.recipe_search[i] = true;
            }
        }
    });
    checkbox(ui, tex, assets, lang::tr("ace_station"), &mut settings.show_selected_workshop_crafting);
    checkbox(ui, tex, assets, lang::tr("ace_template_quality"), &mut settings.ignore_building_template_fixture_quality);
    checkbox(ui, tex, assets, lang::tr("ace_auto_queue_medicine"), &mut prefs.auto_queue_medicine);
    checkbox(ui, tex, assets, lang::tr("ace_show_legendary_craft_notification"), &mut prefs.show_legendary_craft_notification);
    ui.add_space(12.0);
    ui.heading(lang::tr("ace_farms"));
    checkbox(ui, tex, assets, lang::tr("ace_stump"), &mut prefs.auto_harvest_tree_stumps);
    ui.add(egui::Slider::new(&mut prefs.water_signal_update_frequency, 1..=10).text(lang::tr("ace_water_rate")));
    checkbox(ui, tex, assets, lang::tr("ace_enable_auto_harvest"), &mut prefs.enable_auto_harvest);
    checkbox(ui, tex, assets, lang::tr("ace_default_pasture_collect_strays"), &mut prefs.default_pasture_collect_strays);
    ui.horizontal_wrapped(|ui| {
        ui.label(lang::tr("ace_fertilizer"));
        for (id, label) in [(0, "ace_off"), (-1, "ace_low"), (1, "ace_high")] {
            ui.selectable_value(&mut prefs.default_fertilizer, id, lang::tr(label));
        }
    });
    ui.add_space(8.0);
    egui::Grid::new("ace_planter_defaults").spacing([24.0, 5.0]).show(ui, |ui| {
        for key in ["ace_pots", "ace_harvest", "ace_tend"] { ui.strong(lang::tr(key)); }
        ui.end_row();
        for (row, label) in prefs.planters.iter_mut().zip(["ace_decor", "ace_herb_pot", "ace_tree_pot", "ace_herbs", "ace_fungi"]) {
            ui.label(lang::tr(label));
            ui.checkbox(&mut row[0], "");
            ui.checkbox(&mut row[1], "");
            ui.end_row();
        }
    });
    ui.add_space(12.0);
    ui.heading(lang::tr("ace_titles"));
    checkbox(ui, tex, assets, lang::tr("ace_show_new_title_notification"), &mut prefs.show_new_title_notification);
    if prefs.show_new_title_notification {
        ui.horizontal_wrapped(|ui| {
            ui.label(lang::tr("ace_threshold"));
            for n in [0, 400, 900, 1500] { ui.selectable_value(&mut prefs.new_title_notification_threshold, n, n.to_string()); }
        });
    }
    checkbox(ui, tex, assets, lang::tr("ace_auto_select_new_titles"), &mut prefs.auto_select_new_titles);
    if prefs.auto_select_new_titles {
        checkbox(ui, tex, assets, lang::tr("ace_highest_renown"), &mut prefs.highest_renown);
    }
    ui.add_space(12.0);
    ui.heading(lang::tr("ace_display"));
    ui.horizontal_wrapped(|ui| {
        use sh_sim::quests::NetworkData;
        ui.label(lang::tr("ace_network"));
        for (value, key) in [(NetworkData::Unlimited, "ace_full"), (NetworkData::Limited, "ace_limited"),
            (NetworkData::VeryLimited, "ace_minimal")] {
            ui.selectable_value(&mut prefs.network_data, value, lang::tr(key));
        }
    });
    ui.horizontal_wrapped(|ui| {
        use crate::settings::Soundtrack;
        ui.label(lang::tr("ace_soundtrack"));
        for (value, key) in [(Soundtrack::Kingdom, "ace_kingdom"), (Soundtrack::Candledark, "ace_candledark"),
            (Soundtrack::Frostfeast, "ace_frostfeast")] {
            ui.selectable_value(&mut settings.soundtrack_override, value, lang::tr(key));
        }
    });
    checkbox(ui, tex, assets, lang::tr("ace_language"), &mut settings.english_backup);
    checkbox(ui, tex, assets, lang::tr("ace_filter"), &mut settings.graphics.enable_building_filter);
    checkbox(ui, tex, assets, lang::tr("ace_info"), &mut settings.show_component_info);
    checkbox(ui, tex, assets, lang::tr("ace_meter"), &mut settings.show_processing_meter);
    checkbox(ui, tex, assets, lang::tr("ace_dev_load"), &mut settings.show_debugtools_on_load);
    checkbox(ui, tex, assets, lang::tr("ace_job_button"), &mut settings.show_job_toggle_button);
    checkbox(ui, tex, assets, lang::tr("ace_vines"), &mut settings.graphics.highlight_entire_vine_on_select);
    checkbox(ui, tex, assets, lang::tr("ace_slice"), &mut settings.graphics.terrain_slice_buildings);
    ui.add(egui::Slider::new(&mut settings.building_grid_size, 1..=64).text(lang::tr("ace_grid")));
    checkbox(ui, tex, assets, lang::tr("ace_show_water"), &mut settings.show_farm_water_regions);
    checkbox(ui, tex, assets, lang::tr("ace_show_connectors"), &mut settings.show_connector_regions);
    checkbox(ui, tex, assets, lang::tr("ace_hide_weather"), &mut settings.graphics.disable_weather_effect_rendering);
    checkbox(ui, tex, assets, lang::tr("ace_pause"), &mut settings.load_paused);
    checkbox(ui, tex, assets, lang::tr("ace_autosave"), &mut settings.autosave_enabled);
    if settings.autosave_enabled {
        ui.add(egui::Slider::new(&mut settings.auto_save_interval, 1..=30).text(lang::tr("ace_minutes")));
        checkbox(ui, tex, assets, lang::tr("ace_rotate"), &mut settings.auto_save_unique_files);
        if settings.auto_save_unique_files {
            ui.add(egui::Slider::new(&mut settings.auto_save_max_files, 1..=30).text(lang::tr("ace_slots")));
        }
    }
}
