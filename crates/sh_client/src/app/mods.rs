use sh_assets::{AssetDatabase, AssetPaths};
use sh_assets::defs::CatalogKeys;
use sh_assets::mod_manager::{ ModIssueSeverity, create_sample_mod_scaffold, discover_all_mods, reconcile_config};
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
            format!("示例模组已生成，{}", path.display()));
    }
    let discovered = discover_all_mods(paths).map_err(|e| e.to_string())?;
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

//全部检查通过才保存和切换。失败时词典自动还原，当前世界仍引用原有资源。
pub(super) fn apply(state: &mut RunningState, assets: &mut AssetDatabase, loaded: super::loading::Loaded) -> Result<(), String> {
    let (db, locales) = loaded;
    super::loading::draw_reload(state, assets, 80, "检查世界与联机内容兼容性");
    if let Some(issue) = db.mod_issues.iter().find(|i| i.severity == ModIssueSeverity::Error) {
        return Err(issue.message.clone());
    }
    if state.remote_client.is_some() || state.host_server.is_some() {
        sh_net::SessionCatalog::capture(&state.world.resources, &state.world.crops)
            .check(&db.resources, &db.crops)
            .map_err(|err| format!("{err}。请结束联机后再应用。"))?;
    } else if state.screen == ScreenState::InGame || state.loader.is_some() {
        let current = CatalogKeys::capture(&state.world.resources, &state.world.crops);
        current.check(&db.resources, &db.crops)
            .map_err(|e| format!("{e}。请返回主菜单应用此模组组合。"))?;
    }
    let recipe_book = state.world.prepare_recipe_book(&db.resources)?;
    let scripts = ModRuntime::load(&db);
    super::loading::draw_reload(state, assets, 85, "加载模型与骨骼动画");
    let models = ModelCache::load(&state.renderer.device, &db)?;
    super::loading::draw_reload(state, assets, 91, "加载特效、界面与活动标记");
    let particles = crate::vfx::ParticleSystem::load(&state.renderer.device, &db, &models)?;
    let textures = UiTextures::load(&state.egui_ctx, &db)?;
    let activity_overlays = state.renderer.prepare_activity_overlays(&db)?;
    super::loading::draw_reload(state, assets, 97, "保存加载顺序并切换内容");
    db.mod_config.save(&state.project_root)?;
    locales.commit();

    //模板排序会随内容包变化，按标识重新定位，不能把原来的下标交给新目录。
    if let Some(index) = state.ui_state.selected_template_idx {
        let old = assets.building_templates.get(index);
        state.ui_state.selected_template_idx = old.and_then(|bp| db.building_templates.iter()
            .position(|next| next.id == bp.id && next.meta.mod_name == bp.meta.mod_name));
        if state.ui_state.selected_template_idx.is_none() && state.tool == crate::ui::ToolMode::PlaceTemplate {
            state.tool = crate::ui::ToolMode::Select;
            state.ui_state.custom_build.open_drawer(crate::ui_build::BuildDrawer::Templates);
        }
    }
    if state.screen != ScreenState::InGame {
        state.ui_state.workshop_pages.clear();
        state.ui_state.workshop_history.clear();
        state.ui_state.workshop_job = sh_sim::JobId::Carpenter;
        state.ui_state.promotion_selected_job = sh_sim::JobId::Worker;
    }
    state.ui_state.mod_windows.retain(|id| scripts.native.hooks(sh_assets::native::Point::Ui)
        .iter().any(|hook| hook.def.id == *id));
    state.ui_state.blueprint_problem = None;
    if state.embark.kingdom_profile.is_some() || state.embark.biome.slot >= 3 {
        state.embark.apply_kingdom(sh_sim::KingdomKind::Ascendancy, Some(&db.vanilla));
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
    state.world.replace_resources(assets.resources.clone(), assets.crops.clone(), recipe_book);
    state.world.ledger.mark_dirty();
    state.scripts = scripts;
    if state.screen == ScreenState::InGame && state.remote_client.is_none() {
        state.scripts.fire_world_loaded(&mut state.world);
    }
    state.ui_state.mod_reload_error = None;
    state.ui_state.custom_build.material_kingdom_synced = None;
    state.ui_state.mod_draft_config = Some(assets.mod_config.clone());
    state.ui_state.scanned_mods = None;
    state.ui_state.save_mod_review = None;
    log::info!(target: "mods", "[100%] 已应用模组配置");
    Ok(())
}
