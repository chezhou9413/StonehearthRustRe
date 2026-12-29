use sh_assets::i18n as lang;
use sh_assets::{AssetDatabase, AssetPaths};
use sh_assets::defs::CatalogKeys;
use sh_assets::mod_manager::{check_mod_errors, create_sample_mod_scaffold, discover_all_mods, reconcile_config};
use sh_mods::ModRuntime;

use super::RunningState;
use crate::model_cache::ModelCache;
use crate::ui::ScreenState;
use crate::ui_assets::UiTextures;

//扫描只更新草稿和可选清单。存档页与管理器读同一份结果，不重建世界和模型。
pub(super) fn scan(
    state: &mut RunningState, assets: &AssetDatabase, paths: &AssetPaths, create_sample: bool,
) -> Result<(), String> {
    if create_sample {
        let path = create_sample_mod_scaffold(&state.project_root.join("mods"))?;
        sh_assets::logger::push_log(sh_assets::logger::LogLevel::Info, "mods",
            lang::trf("client.app.example_mod_generated", &[format_args!("{}", path.display())]));
    }
    let discovered = discover_all_mods(paths).map_err(|e| e.to_string())?;
    lang::refresh_mod_info(&discovered, &assets.vfs);
    let ui = &mut state.ui_state;
    if ui.show_mods_panel {
        let draft = ui.mod_draft_config.as_ref().unwrap_or(&assets.mod_config);
        let mut next = reconcile_config(&discovered, draft);
        if create_sample {
            let ns = sh_assets::mod_manager::SAMPLE_MOD;
            next.disabled.retain(|id| id != ns);
            if !next.active_order.iter().any(|id| id == ns) {
                next.active_order.push(ns.to_owned());
            }
            ui.mod_selected_ns = Some(ns.to_owned());
            ui.mod_detail_tab = 0;
            ui.mod_search.clear();
        } else if !discovered.iter().any(|m| Some(&m.namespace) == ui.mod_selected_ns.as_ref()) {
            ui.mod_selected_ns = next.active_order.first().cloned();
        }
        ui.mod_draft_config = Some(next);
        ui.mod_reload_error = None;
    }
    if ui.save_mod_review.is_some() {
        ui.save_feedback = None;
        ui.save_mod_review = state.save_slots.iter()
            .find(|m| ui.selected_save_slot.as_ref() == Some(&m.slot_id))
            .map(|slot| crate::ui_save::ModReview::new(slot, &discovered, assets));
    }
    ui.scanned_mods = Some(discovered);
    Ok(())
}

//扫描和应用失败时保留错误，原有模组配置和世界不被替换。
pub(super) fn feedback(state: &mut RunningState, result: Result<(), String>) {
    use crate::audio::SfxKind;
    match result {
        Ok(()) => state.audio.play_ui(SfxKind::UiConfirm),
        Err(err) => {
            sh_assets::logger::push_log(sh_assets::logger::LogLevel::Error, "mods", err.clone());
            if state.ui_state.show_mods_panel {
                state.ui_state.mod_reload_error = Some(err);
                state.ui_state.mod_detail_tab = 1;
            } else {
                state.ui_state.save_feedback = Some(err);
            }
            state.audio.play_ui(SfxKind::UiCancel);
        }
    }
}

//模板排序会随内容和语言变化，按标识重新选中原来的模板。
fn restore_template(state: &mut RunningState, assets: &AssetDatabase, db: &AssetDatabase) {
    if let Some(index) = state.ui_state.selected_template_idx {
        let old = assets.building_templates.get(index);
        state.ui_state.selected_template_idx = old.and_then(|bp| db.building_templates.iter()
            .position(|next| next.id == bp.id && next.meta.mod_name == bp.meta.mod_name));
        if state.ui_state.selected_template_idx.is_none() && state.tool == crate::ui::ToolMode::PlaceTemplate {
            state.tool = crate::ui::ToolMode::Select;
            state.ui_state.custom_build.open_drawer(crate::ui_build::BuildDrawer::Templates);
        }
    }
}

//全部检查通过才保存和切换。失败时词典自动还原，当前世界仍引用原有资源。
pub(super) fn apply(state: &mut RunningState, assets: &mut AssetDatabase, loaded: super::loading::Loaded, language_only: bool) -> Result<(), String> {
    let (db, locales) = loaded;
    super::loading::draw_reload(state, assets, 80, lang::tr("client.app.checking_world_multiplayer_compatibility"));
    check_mod_errors(&db.mod_issues)?;
    if language_only || state.remote_client.is_some() || state.host_server.is_some() {
        sh_net::SessionCatalog::capture(&state.world.resources, &state.world.crops)
            .check(&db.resources, &db.crops)
            .map_err(|err| lang::trf("client.app.re_done_online_application_please", &[format_args!("{err}")]))?;
    } else if state.screen == ScreenState::InGame || state.loader.is_some() {
        let current = CatalogKeys::capture(&state.world.resources, &state.world.crops);
        current.check(&db.resources, &db.crops)
            .map_err(|e| lang::trf("client.app.please_return_main_menu_apply", &[format_args!("{e}")]))?;
    }
    if state.screen == ScreenState::InGame {
        state.world.mod_state.check_maps(&db.resources)?;
    }
    let recipe_book = state.world.prepare_recipe_book(&db.resources)?;
    //切换语言仅替换带译文的目录，保留地图选项、模组状态和正在进行的世界事件。
    if language_only {
        restore_template(state, assets, &db);
        state.world.mod_catalog = Default::default();
        state.world.resources = db.resources.clone();
        state.world.crops = db.crops.clone();
        state.world.recipe_book = recipe_book;
        state.scripts.native = db.resources.native.clone();
        state.brush_cache = db.brushes.cache();
        *assets = db;
        locales.commit();
        state.settings.language = lang::current_language();
        state.settings.save(&state.project_root);
        return Ok(());
    }
    install(state, assets, (db, locales), Some(recipe_book), true)
}

//先准备所有图形和脚本资源。读档时新世界自带配方和索引，不能用新编号刷新即将退出的旧世界。
pub(super) fn install(state: &mut RunningState, assets: &mut AssetDatabase, loaded: super::loading::Loaded,
    recipe_book: Option<sh_sim::crafting::RecipeBook>, persist: bool) -> Result<(), String> {
    let (db, locales) = loaded;
    let scripts = ModRuntime::load(&db);
    super::loading::draw_reload(state, assets, 85, lang::tr("client.app.loading_models_skeletal_animations"));
    let models = ModelCache::load(&state.renderer.device, &db)?;
    super::loading::draw_reload(state, assets, 91, lang::tr("client.app.loading_effects_interface_activity_markers"));
    let particles = crate::vfx::ParticleSystem::load(&state.renderer.device, &db, &models)?;
    let textures = UiTextures::load(&state.egui_ctx, &db)?;
    let activity_overlays = state.renderer.prepare_activity_overlays(&db)?;
    super::loading::draw_reload(state, assets, 97, lang::tr("client.app.saving_load_order_applying_content"));
    if persist { db.mod_config.save(&state.project_root)?; }
    locales.commit();

    restore_template(state, assets, &db);
    //重载后物品、作物和特性的目录编号可能已变，旧书签不能指向新目录。
    state.ui_state.compendium = Default::default();
    if state.screen != ScreenState::InGame {
        state.ui_state.workshop_pages.clear();
        state.ui_state.workshop_history.clear();
        state.ui_state.workshop_job = sh_sim::JobId::Carpenter;
        state.ui_state.promotion_selected_job = sh_sim::JobId::Worker;
    }
    state.ui_state.mod_windows.retain(|id| scripts.native.hooks(sh_assets::native::Point::Ui)
        .iter().any(|hook| hook.def.id == *id));
    state.ui_state.blueprint_problem = None;
    state.ui_state.preparation = None;
    if state.embark.supplies.is_some() || state.embark.roster.iter().any(|m| m.prepared) {
        state.embark = sh_sim::EmbarkConfig::new(state.embark.world_seed, state.settings.default_colony_scale, &db.vanilla);
        state.ui_state.selected_roster_idx = 0;
    } else if state.embark.kingdom_profile.is_some() || state.embark.biome.slot >= 3 {
        state.embark.select_kingdom(sh_sim::KingdomKind::Ascendancy as usize, &db.vanilla, false);
    } else if db.vanilla.loadout(state.embark.kingdom as u8, None, &state.embark.loadout_key).is_none() {
        //只有重载移除了当前物资包时才重选，保留已选王国和名册。
        let pack = &db.vanilla.loadouts(state.embark.kingdom as u8, None)[0];
        log::warn!(target: "mods", "模组重载移除了物资包 {}，已选择 {}", state.embark.loadout_key, pack.key);
        state.embark.set_loadout(&pack.key);
    }
    state.ui_state.mp_join_kingdom = 0;
    state.embark.map_options.clear();
    state.map_cache = Default::default();
    state.ui_state.settlement_pinned = false;
    *assets = db;
    state.audio.reload_work_sounds(assets);
    state.renderer.activity_overlays = activity_overlays;
    state.models = models;
    state.particles = particles;
    state.renderer.scene = Default::default();
    state.ui_textures = textures;
    state.brush_cache = assets.brushes.cache();
    state.removal_preview = None;
    state.template_preview = None;
    if let Some(recipe_book) = recipe_book {
        state.world.replace_resources(assets.resources.clone(), assets.crops.clone(), recipe_book);
        state.world.ledger.mark_dirty();
    }
    state.scripts = scripts;
    if state.screen == ScreenState::InGame && state.remote_client.is_none() {
        state.scripts.fire_world_loaded(&mut state.world);
    }
    state.ui_state.mod_reload_error = None;
    state.ui_state.custom_build.material_kingdom_synced = None;
    state.ui_state.mod_draft_config = Some(assets.mod_config.clone());
    state.ui_state.scanned_mods = None;
    state.ui_state.save_mod_review = None;
    log::info!(target: "mods", "{}", lang::tr("client.app.mod_configuration_applied"));
    Ok(())
}
