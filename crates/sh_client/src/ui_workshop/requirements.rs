use sh_assets::i18n as lang;
use super::{RequirementLink, WorkshopTarget, label};
use crate::ui_assets::UiTextures;
use crate::ui_hud::skin;
use egui::{Align2, Color32, Rect, Ui};
use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, ResolvedRecipe, work_supplies::BenchOverview};
use sh_sim::work_supplies::PickupTarget;

//工位等待不受工匠速度影响，配方详情和悬停提示显示独立的时长区间。
pub(super) fn unattended_text(world: &GameWorld, recipe: &ResolvedRecipe) -> Option<String> {
    if recipe.unattended_times.is_empty() { return None; }
    let mut low = 0.0;
    let mut high = 0.0;
    for stage in &recipe.unattended_times {
        let [base, extra] = stage.hours;
        let factor = stage.multiplier(world.biome, world.season, world.weather);
        if factor == 0.0 { return Some(lang::tr("ui.workshop.s_closed_during_season_s").into()); }
        low += base * factor;
        high += (base + extra) * factor;
    }
    let duration = |hours: f32| {
        let minutes = (hours * 60.0).ceil() as u32;
        match (minutes / 60, minutes % 60) {
            (0, m) => lang::trf("ui.workshop.min", &[format_args!("{m}")]),
            (h, 0) => lang::trf("ui.workshop.hours", &[format_args!("{h}")]),
            (h, m) => lang::trf("ui.workshop.hours_minutes", &[format_args!("{h}"), format_args!("{m}")]),
        }
    };
    let mut range = duration(low);
    if high > low { range.push_str(&lang::trf("ui.workshop.to", &[format_args!("{}", duration(high))])); }
    Some(lang::trf("ui.workshop.workspaces_self_processed_projected_craftsmen", &[format_args!("{}", recipe.unattended_times.len()), format_args!("{range}")]))
}

//保留各类工位数量，等待空台的配方仍可先排入队列。
pub(crate) fn bench_status(world: &GameWorld, recipe: &ResolvedRecipe, info: &BenchOverview) -> (String, bool) {
    let Some(uri) = recipe.workshop_uri.as_deref() else { return (lang::tr("ui.workshop.i_don_t_need_desk").into(), true) };
    let name = world.resources.find(uri).map_or(uri, |id| world.resources.get(id).display_name.as_str());
    if info.total() == 0 { return (lang::trf("ui.workshop.missing_start_work_when_re", &[format_args!("{name}")]), false); }
    let mut text = lang::trf("ui.workshop.free", &[format_args!("{name}"), format_args!("{}", info.free), format_args!("{}", info.total())]);
    if info.preparing > 0 { text.push_str(&lang::trf("ui.workshop.material", &[format_args!("{}", info.preparing)])); }
    if info.busy > 0 { text.push_str(&lang::trf("ui.workshop.occupation", &[format_args!("{}", info.busy)])); }
    if info.unfueled > 0 { text.push_str(&lang::trf("ui.workshop.fuel_shortage", &[format_args!("{}", info.unfueled)])); }
    if info.unreachable > 0 { text.push_str(&lang::trf("ui.workshop.yet", &[format_args!("{}", info.unreachable)])); }
    (text, info.free > 0)
}

//统计家具目录可安排摆放的本工位及等效工位库存。
fn bench_stock(world: &GameWorld, counts: &[[u32; 4]], uri: &str) -> u32 {
    let mut ids = Vec::new();
    let mut push = |target: &str| {
        let Some(id) = world.resources.find(target) else { return; };
        if ids.contains(&id) { return; }
        let meta = &world.resources.get(id).meta;
        if meta.open_loot || meta.furniture.as_ref().is_none_or(|f| f.hide_placement_ui) { return; }
        ids.push(id);
    };
    push(uri);
    if let Some(equivalents) = world.resources.vanilla.as_ref()
        .and_then(|v| v.recipes.workshop_equivalents.get(uri))
    {
        for eq in equivalents {
            push(eq);
        }
    }
    ids.into_iter().fold(0u32, |total, id| total.saturating_add(counts[id.0 as usize].iter().sum::<u32>()))
}

//配方格和详情共用含在途实物的库存，当前可领量单独从货源读取。
pub(super) struct RecipeView<'a> {
    pub world: &'a GameWorld,
    pub owner: u8,
    pub job: sh_sim::JobId,
    pub staff: usize,
    pub level: u8,
    pub stock: &'a [u32],
    pub placement: &'a [[u32; 4]],
    pub sources: &'a sh_sim::work_supplies::WorkshopStock,
    pub search: [bool; 3],
    //外层表示是否标注，内层空值表示选中工匠时的徒手配方。
    pub station: Option<Option<&'a str>>,
    pub full: bool,
}

impl RecipeView<'_> {
    //格子只放最先阻碍开工的一项，完整需求在悬停和详情中列出。
    pub fn blocker(&self, recipe: &ResolvedRecipe, missing: &[u32]) -> Option<&'static str> {
        if self.staff == 0 { return Some(lang::tr("ui.workshop.shortage_craftsmen")); }
        if self.level < recipe.min_level { return Some(lang::tr("ui.workshop.level_too_low")); }
        if let Some(uri) = recipe.workshop_uri.as_deref() && self.world.workshop_count(self.owner, uri) == 0 {
            return Some(lang::tr("ui.workshop.shortage_places"));
        }
        missing.iter().any(|&n| n > 0).then_some(lang::tr("ui.workshop.lack_raw_materials"))
    }

    //原料与工位分别受限，允许条件不足的配方先排队。
    pub fn tooltip(&self, ui: &mut Ui, recipe: &ResolvedRecipe, missing: &[u32]) {
        ui.strong(&recipe.name);
        let job = self.world.job_display_name(self.owner, recipe.job);
        ui.label(lang::trf("ui.workshop.basic_hours_game_minutes", &[format_args!("{job}"),
                            format_args!("{}", super::level_requirement(recipe.min_level)),
                            format_args!("{:.1}", recipe.work_secs * 60.0 / sh_sim::calendar::SIM_SECONDS_PER_HOUR)]));
        if let Some(text) = unattended_text(self.world, recipe) { ui.label(text); }
        if self.staff == 0 {
            ui.colored_label(Color32::LIGHT_RED, lang::trf("ui.workshop.town", &[format_args!("{job}")]));
        } else {
            let ink = if self.level >= recipe.min_level { Color32::LIGHT_GREEN } else { Color32::LIGHT_RED };
            ui.colored_label(ink, lang::trf("ui.workshop.city_people_highest_levels", &[format_args!("{}", self.staff), format_args!("{}", self.level)]));
        }
        let info = self.sources.bench_plan(self.world).overview(self.world, self.owner, recipe);
        let (bench, ready) = bench_status(self.world, recipe, &info);
        if ready {
            ui.label(bench);
        } else {
            let waiting = info.preparing + info.busy > 0;
            ui.colored_label(if waiting { Color32::GOLD } else { Color32::LIGHT_RED }, bench);
        }
        let immediate = self.world.ingredient_shortages(self.owner, &recipe.ingredients, None, &self.sources.totals);
        if immediate.iter().zip(missing).any(|(now, after)| now > after) {
            ui.colored_label(Color32::GOLD, lang::tr("sim.work_supplies.waiting_delivery"));
        }
        //相同原料跨多行时合并缺口，避免悬停提示重复列出。
        let mut lacks: Vec<(&sh_sim::ResolvedIngredient, u32)> = Vec::new();
        for (ing, &lack) in recipe.ingredients.iter().zip(missing) {
            if lack == 0 { continue; }
            if let Some((_, total)) = lacks.iter_mut().find(|(row, _)| row.exact_res == ing.exact_res
                && row.material == ing.material && row.candidates == ing.candidates && row.label == ing.label) {
                *total = total.saturating_add(lack);
            } else {
                lacks.push((ing, lack));
            }
        }
        for (row, lack) in lacks {
            ui.colored_label(Color32::LIGHT_RED, lang::trf("ui.workshop.missing", &[format_args!("{}", row.label), format_args!("{lack}")]));
            self.unavailable_hint(ui, row);
        }
        if self.full {
            ui.colored_label(Color32::LIGHT_RED, label("craft_queue_full"));
        } else if recipe.maintenance_yield() == 0 {
            ui.weak(lang::tr("ui.workshop.make_set_right_clicks_only"));
        } else {
            ui.weak(lang::tr("ui.workshop.right_click_make_batch_ctrl"));
        }
    }

    //左列工作台、右列等级，工位暂被占用不影响下单。
    pub fn requirements(
        &self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect, recipe: &ResolvedRecipe,
    ) -> Option<RequirementLink> {
        let color = |ready| if ready { Color32::from_rgb(120, 244, 96) } else { Color32::LIGHT_RED };
        let column = |x| Rect::from_min_size(rect.min + egui::vec2(x, 0.0), egui::vec2(340.0, 82.0));
        for (x, title) in [(0.0, "workshop_requirement_title"), (345.0, "level_requirement_title")] {
            let col = column(x);
            let head = Rect::from_min_max(col.min, col.right_center());
            skin::caption(ui, head, Align2::LEFT_CENTER, &label(title), 22.0, Color32::WHITE);
        }
        let left = column(0.0);
        let slot = Rect::from_min_max(left.left_center(), left.max);
        let mut bench = slot;
        let item = recipe.workshop_uri.as_deref().and_then(|uri| self.world.resources.find(uri));
        if let Some(id) = item
            && let Some(icon) = self.world.resources.get(id).icon_path.as_deref()
            && let Some(texture) = tex.get_or_load_icon(ui.ctx(), assets, icon)
        {
            skin::icon(ui, &texture, Rect::from_min_size(bench.min, egui::Vec2::splat(40.0)), Color32::WHITE);
            bench.min.x += 44.0;
        }
        let info = self.sources.bench_plan(self.world).overview(self.world, self.owner, recipe);
        let (text, ready) = bench_status(self.world, recipe, &info);
        let waiting = !ready && info.preparing + info.busy > 0;
        let ink = if waiting { Color32::GOLD } else { color(ready) };
        skin::fitted_caption(ui, bench, Align2::LEFT_CENTER, &text, 15.0, 12.0, ink);
        let sense = if recipe.workshop_uri.is_some() { egui::Sense::click() } else { egui::Sense::hover() };
        let response = ui.interact(slot, ui.id().with(("bench_tip", recipe.job, &recipe.id)), sense);
        if let Some(link) = self.worker_details(ui, column(345.0), recipe, color(self.staff > 0 && self.level >= recipe.min_level)) {
            return Some(link);
        }
        if !response.hovered() && !response.clicked() && !response.secondary_clicked() { return None; }
        if let Some((id, cell)) = info.target {
            let clicked = response.clicked();
            response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui(|ui| {
                ui.strong(text);
                if let Some(worker) = info.worker.and_then(|who| self.world.citizens.iter().find(|c| c.id == who)) {
                    ui.label(lang::trf("ui.workshop.trades_crafts", &[format_args!("{}", worker.name)]));
                }
                if let Some(order) = self.world.bench_order(id) {
                    let phase = if order.products.is_empty() { lang::tr("ui.workshop.materials_available_surface") } else { lang::tr("ui.workshop.ready_pickup") };
                    ui.label(lang::trf("ui.workshop.worksheet_2", &[format_args!("{}", order.id), format_args!("{phase}")]));
                }
                if waiting { ui.weak(lang::tr("ui.workshop.put_down_list_then_get")); }
                if info.unreachable > 0 { ui.weak(lang::tr("ui.workshop.please_check_trades_crafts_access")); }
                ui.weak(lang::tr("ui.workshop.click_locate_desk_give_priority"));
            });
            return clicked.then_some(RequirementLink::Pickup(cell, PickupTarget::Container(id)));
        }
        let Some(uri) = recipe.workshop_uri.as_deref() else {
            response.on_hover_text(text);
            return None;
        };
        let Some(id) = item else {
            response.on_hover_text(text);
            return None;
        };
        let producer = self.world.blueprint_recipe(self.owner, id, None)
            .filter(|r| r.job != recipe.job || r.id != recipe.id);
        let stock = bench_stock(self.world, self.placement, uri);
        let resp = if stock > 0 || producer.is_some() { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
        let clicked = resp.clicked();
        let recipe_click = resp.secondary_clicked();
        let queued = producer.and_then(|r| self.world.workshops[r.job.index()].visible_orders(self.owner)
            .filter(|o| o.recipe_id == r.id).min_by_key(|o| o.paused));
        resp.on_hover_ui(|ui| {
            ui.strong(text);
            if stock > 0 { ui.label(lang::trf("ui.workshop.yes_workspace_available_left_key", &[format_args!("{stock}")])); }
            if let Some(rec) = producer {
                let action = if queued.is_some() { lang::tr("ui.workshop.view_existing_worksheets") } else { lang::tr("ui.workshop.view_workbench_recipe") };
                let button = if stock > 0 { lang::tr("ui.workshop.right") } else { lang::tr("ui.workshop.click") };
                ui.weak(lang::trf("ui.workshop.enter_workshops", &[format_args!("{button}"),
                    format_args!("{}", self.world.job_display_name(self.owner, rec.job)),
                    format_args!("{action}")]));
            }
        });
        if clicked && stock > 0 { return Some(RequirementLink::Place(id)); }
        if !clicked && !recipe_click { return None; }
        let rec = producer?;
        Some(RequirementLink::Craft(queued.map_or_else(|| WorkshopTarget::product(rec, id, 1),
            |o| WorkshopTarget::order(rec.job, o))))
    }
}
