use sh_assets::i18n as lang;
use super::{WorkshopPage, RecipeView, SfxKind, hover_sound, label};
use crate::ui::UiActions;
use crate::ui_assets::UiTextures;
use crate::ui_hud::skin;
use crate::ui_game_skin::tools::{self, ToolIcon};
use egui::{Align2, Color32, Rect, Sense, Ui, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::{CraftOrderMode, ResolvedRecipe};

//清空检索后仍可直接输入配方，搜索提示保留在放大镜上。
pub(super) fn draw_search(ui: &mut Ui, tex: &UiTextures, state: &mut WorkshopPage) -> bool {
    let rect = ui.max_rect().shrink2(egui::vec2(0.0, 4.0));
    let id = ui.id().with("recipe_search_input");
    let (changed, lens) = tools::search_with_clear(ui, tex, rect, id, &mut state.search, &label("placeholder"));
    lens.on_hover_text(lang::tr("ui.workshop.searchable_formulation_finished_product_material"));
    changed
}

//保留按词拆分的查询，中文名称直接匹配，英文资源标识忽略大小写。
fn matches_term(view: &RecipeView<'_>, rec: &ResolvedRecipe, term: &str) -> bool {
    let folded = term.chars().any(char::is_lowercase);
    let has = |s: &str| s.contains(term) || (folded && s.to_lowercase().contains(term));
    let item = |id| {
        let res = view.world.resources.get(id);
        has(&res.display_name) || has(&res.key) || has(&res.uri)
    };
    view.search[0] && (has(&rec.name) || has(&rec.id) || has(&rec.category_name) || has(rec.category.label())
        || rec.talisman_job.is_some_and(|job| has(view.world.job_display_name(view.owner, job))
            || has(job.alias(&view.world.resources)) || has(job.key()))
        || rec.produces.iter().any(|&(id, _)| item(id)))
        || view.search[1] && (has(&rec.description) || has(&rec.flavor))
        || view.search[2] && rec.ingredients.iter().any(|ing| {
            has(&ing.label) || ing.material.as_deref().is_some_and(has) || ing.matcher.items().iter().copied().any(item)
        })
}

//按分类顺序、等级和本地化名称排列，搜索过滤后再同步选中配方，避免右侧残留已隐藏配方。
pub(super) fn matching<'a>(view: &RecipeView<'a>, state: &mut WorkshopPage) -> Vec<&'a ResolvedRecipe> {
    let query = state.search.trim().to_lowercase();
    let mut recipes: Vec<_> = view.world.workshop_recipes(view.owner, view.job)
        .collect();
    recipes.sort_by(|a, b| (a.category_ordinal, &a.category_name, a.min_level, &a.name)
        .cmp(&(b.category_ordinal, &b.category_name, b.min_level, &b.name)));
    for term in query.split_whitespace() { recipes.retain(|r| matches_term(view, r, term)); }
    if !recipes.iter().any(|r| state.selected_recipe.as_deref() == Some(r.id.as_str())) {
        let first = recipes.iter().find(|r| r.min_level <= view.level).or_else(|| recipes.first());
        if state.selected_recipe.as_deref() != first.map(|r| r.id.as_str()) {
            state.select_recipe(first.map(|r| r.id.clone()));
        }
    }
    recipes
}

//配方图块直接取职业图集底部的两个状态，并叠加实际物品图标。
pub(super) fn grid(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    atlas_path: &str,
    recipes: &[&ResolvedRecipe],
    view: &RecipeView<'_>,
    state: &mut WorkshopPage,
    actions: &mut UiActions,
) {
    let query = state.search.trim().to_lowercase();
    let mut locked = false;
    if !query.is_empty() {
        for (rec, tier) in view.world.trial_recipes(view.owner, view.job) {
            if query.split_whitespace().all(|term| matches_term(view, rec, term)) {
                ui.colored_label(Color32::GOLD, lang::trf("ui.workshop.trial_unlock",
                    &[format_args!("{}", rec.name), format_args!("{tier}")]));
                locked = true;
            }
        }
    }
    if recipes.is_empty() {
        ui.add_space(12.0);
        if state.search.trim().is_empty() { ui.label(lang::tr("ui.workshop.workshop_unlocked_recipe")); }
        else {
            if !locked { ui.label(lang::tr("ui.workshop.eligible_formulations_try_shorter_finished")); }
            if ToolIcon::Clear.labeled(ui, tex, lang::tr("ui.workshop.empty_search"), false, egui::vec2(142.0, 32.0)).clicked() {
                state.search.clear();
                state.focus_recipe = true;
                actions.small_click = true;
            }
        }
        return;
    }
    let columns = (((ui.available_width() + 4.0) / 69.0).floor() as usize).max(1);
    for group in recipes.chunk_by(|a, b| a.category_ordinal == b.category_ordinal && a.category_name == b.category_name) {
        ui.add_space(10.0);
        let (header, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), Sense::hover());
        let title = super::preferences::category(ui, header, tex, assets, view, group[0], actions);
        skin::fitted_caption(ui, title, Align2::LEFT_CENTER, &group[0].category_name,
            16.0, 13.0, Color32::from_rgb(210, 172, 90));
        for row in group.chunks(columns) {
            let (_, strip) = ui.allocate_space(egui::vec2(ui.available_width(), 69.0));
            for (column, rec) in row.iter().enumerate() {
                let r = Rect::from_min_size(strip.min + egui::vec2(column as f32 * 69.0, 0.0), egui::vec2(65.0, 69.0));
                let resp = ui.interact(r, ui.id().with((view.job, &rec.id)), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let selected = state.selected_recipe.as_deref() == Some(rec.id.as_str());
                //转职和建筑界面指定的配方可能在屏幕外，只在跳转时定位一次。
                if selected && state.focus_recipe {
                    ui.scroll_to_rect(r, Some(egui::Align::Center));
                    state.focus_recipe = false;
                }
                if !ui.is_rect_visible(r) { continue; }
                hover_sound(&resp, actions);
                let missing = view.world.ingredient_shortages(view.owner, &rec.ingredients, None, view.stock);
                let blocked = view.blocker(rec, &missing);
                //等级锁定只灰化底板，保留金属锭等同形物品的识别色。
                let gray = if rec.min_level > view.level { 75 } else { 0 };
                let tint = if blocked.is_some() { Color32::from_white_alpha(128) } else { Color32::WHITE };
                if let Some(atlas) = tex.load_icon_variant(ui.ctx(), assets, atlas_path, gray) {
                    let x = if resp.hovered() { 66.0 } else { 0.0 };
                    let uv = Rect::from_min_max(egui::pos2(x / 1200.0, 0.93), egui::pos2((x + 65.0) / 1200.0, 0.999));
                    ui.painter().image(atlas.id(), r, uv, tint);
                }
                if !rec.icon_path.is_empty()
                    && let Some(ic) = tex.get_or_load_icon(ui.ctx(), assets, &rec.icon_path)
                {
                    skin::icon(ui, &ic, Rect::from_center_size(r.center(), Vec2::splat(46.0)), tint);
                }
                if selected {
                    crate::ui_game_skin::selection_frame(ui, r, true);
                }
                //右下角的勾表示可立即制作，右上角圆点只标记当前工位。
                if blocked.is_none() {
                    let mark = Rect::from_min_size(r.right_bottom() - Vec2::splat(22.0), Vec2::splat(17.0));
                    ui.painter().rect_filled(mark, 0.0, Color32::from_rgb(11, 37, 35));
                    ToolIcon::Check.paint(ui, tex, mark, Color32::LIGHT_GREEN);
                }
                if view.station.is_some_and(|bench| match (bench, rec.workshop_uri.as_deref()) {
                    (None, None) => true,
                    (Some(placed), Some(required)) => sh_sim::crafting::workshop_matches(placed, required, Some(&assets.vanilla.recipes)),
                    _ => false,
                }) {
                    ui.painter().circle_filled(r.right_top() + egui::vec2(-9.0, 9.0), 5.0, Color32::LIGHT_GREEN);
                }
                if !selected && view.world.tutorial_bench_recipe(rec)
                    && crate::ui_tutorial::step(view.world) == sh_sim::tutorial::IntroTutorial::CraftBench
                    && !crate::ui_tutorial::bench_queued(view.world) {
                    crate::ui_tutorial::highlight(ui, r, lang::tr("ui.workshop.select_carpenter_workstation_recipe"), "", 80.0);
                }
                let maintain = ui.input(|i| i.modifiers.ctrl);
                let cannot_maintain = maintain && rec.maintenance_yield() == 0;
                if resp.secondary_clicked() && !view.full && !cannot_maintain {
                    let order = if maintain {
                        CraftOrderMode::Maintain(1)
                    } else {
                        CraftOrderMode::Make(1)
                    };
                    actions.enqueue_craft = Some((rec.job, rec.id.clone(), order, ui.input(|i| i.modifiers.shift)));
                    actions.sfx.push(SfxKind::UiConfirm);
                }
                if resp
                    .on_hover_ui(|ui| {
                        view.tooltip(ui, rec, &missing);
                        if cannot_maintain { ui.colored_label(Color32::LIGHT_RED, lang::tr("ui.workshop.recipe_only_supports_quantitative_production")); }
                    })
                    .clicked()
                {
                    state.select_recipe(Some(rec.id.clone()));
                    actions.sfx.push(SfxKind::WorkshopHighlight);
                }
            }
        }
    }
}
