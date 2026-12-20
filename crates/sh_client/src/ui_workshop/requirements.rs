use super::{RequirementLink, WorkshopTarget, label};
use crate::ui_assets::UiTextures;
use crate::ui_hud::skin;
use egui::{Align2, Color32, Rect, Ui};
use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, ResolvedRecipe, work_supplies::BenchOverview};
use crate::ui::SelectedTarget;

//工位等待不受工匠速度影响，配方详情和悬停提示显示独立的时长区间。
pub(super) fn unattended_text(world: &GameWorld, recipe: &ResolvedRecipe) -> Option<String> {
    if recipe.unattended_times.is_empty() { return None; }
    let mut low = 0.0;
    let mut high = 0.0;
    for stage in &recipe.unattended_times {
        let [base, extra] = stage.hours;
        let factor = stage.multiplier(world.biome, world.season, world.weather);
        if factor == 0.0 { return Some("当季停产，换季后自动继续加工。".into()); }
        low += base * factor;
        high += (base + extra) * factor;
    }
    let duration = |hours: f32| {
        let minutes = (hours * 60.0).ceil() as u32;
        match (minutes / 60, minutes % 60) {
            (0, m) => format!("{m} 分钟"),
            (h, 0) => format!("{h} 小时"),
            (h, m) => format!("{h} 小时 {m} 分钟"),
        }
    };
    let mut range = duration(low);
    if high > low { range.push_str(&format!("至{}", duration(high))); }
    Some(format!("工位分 {} 段自行加工，预计 {range}，期间工匠可以离开。", recipe.unattended_times.len()))
}

//保留各类工位数量，等待空台的配方仍可先排入队列。
pub(crate) fn bench_status(world: &GameWorld, recipe: &ResolvedRecipe, info: &BenchOverview) -> (String, bool) {
    let Some(uri) = recipe.workshop_uri.as_deref() else { return ("无需工作台".into(), true) };
    let name = world.resources.find(uri).map_or(uri, |id| world.resources.get(id).display_name.as_str());
    if info.total() == 0 { return (format!("缺少{name}　放置后可开工"), false); }
    let mut text = format!("{name}　空闲 {}/{}", info.free, info.total());
    if info.preparing > 0 { text.push_str(&format!(" · 备料 {}", info.preparing)); }
    if info.busy > 0 { text.push_str(&format!(" · 占用 {}", info.busy)); }
    if info.unfueled > 0 { text.push_str(&format!(" · 缺燃料 {}", info.unfueled)); }
    if info.unreachable > 0 { text.push_str(&format!(" · 暂不可达 {}", info.unreachable)); }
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

//配方格和详情使用同一帧的可领库存与本城工匠等级。
pub(super) struct RecipeView<'a> {
    pub world: &'a GameWorld,
    pub owner: u8,
    pub job: sh_sim::JobId,
    pub staff: usize,
    pub level: u8,
    pub stock: &'a [u32],
    pub placement: &'a [[u32; 4]],
    pub sources: &'a sh_sim::work_supplies::WorkshopStock,
    pub full: bool,
}

impl RecipeView<'_> {
    //格子只放最先阻碍开工的一项，完整需求在悬停和详情中列出。
    pub fn blocker(&self, recipe: &ResolvedRecipe, missing: &[u32]) -> Option<&'static str> {
        if self.staff == 0 { return Some("缺工匠"); }
        if self.level < recipe.min_level { return Some("等级不足"); }
        if let Some(uri) = recipe.workshop_uri.as_deref() && self.world.workshop_count(self.owner, uri) == 0 {
            return Some("缺工位");
        }
        missing.iter().any(|&n| n > 0).then_some("缺原料")
    }

    //原料与工位分别受限，允许条件不足的配方先排队。
    pub fn tooltip(&self, ui: &mut Ui, recipe: &ResolvedRecipe, missing: &[u32]) {
        ui.strong(&recipe.name);
        let job = self.world.job_display_name(self.owner, recipe.job);
        ui.label(format!("{job} {}　基础工时 {:.1} 游戏分钟", super::level_requirement(recipe.min_level),
            recipe.work_secs * 60.0 / sh_sim::calendar::SIM_SECONDS_PER_HOUR));
        if let Some(text) = unattended_text(self.world, recipe) { ui.label(text); }
        if self.staff == 0 {
            ui.colored_label(Color32::LIGHT_RED, format!("本城尚无{job}"));
        } else {
            let ink = if self.level >= recipe.min_level { Color32::LIGHT_GREEN } else { Color32::LIGHT_RED };
            ui.colored_label(ink, format!("本城 {} 人，最高 {} 级", self.staff, self.level));
        }
        let info = self.sources.bench_plan(self.world).overview(self.world, self.owner, recipe);
        let (bench, ready) = bench_status(self.world, recipe, &info);
        if ready {
            ui.label(bench);
        } else {
            let waiting = info.preparing + info.busy > 0;
            ui.colored_label(if waiting { Color32::GOLD } else { Color32::LIGHT_RED }, bench);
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
            ui.colored_label(Color32::LIGHT_RED, format!("缺少{} ×{lack}", row.label));
        }
        if self.full {
            ui.colored_label(Color32::LIGHT_RED, label("craft_queue_full"));
        } else if recipe.maintenance_yield() == 0 {
            ui.weak("右键制作一批，仅支持定量制作");
        } else {
            ui.weak("右键制作一批，Ctrl + 右键维持一件库存");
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
                    ui.label(format!("工匠　{}", worker.name));
                }
                if let Some(order) = self.world.bench_order(id) {
                    let phase = if order.products.is_empty() { "台面已有材料" } else { "成品待取" };
                    ui.label(format!("工单 #{}　{phase}", order.id));
                }
                if waiting { ui.weak("可以先下单，工位空闲后再备料"); }
                if info.unreachable > 0 { ui.weak("请检查工匠到工作台操作位置的通路"); }
                ui.weak("单击定位工作台，优先选择可达的空台");
            });
            return clicked.then_some(RequirementLink::Pickup(cell, Some(SelectedTarget::Furniture(id))));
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
            if stock > 0 { ui.label(format!("有 {stock} 件可用工位，左键选择品质和摆放位置")); }
            if let Some(rec) = producer {
                let action = if queued.is_some() { "查看已有工单" } else { "查看工作台配方" };
                let button = if stock > 0 { "右键" } else { "单击" };
                ui.weak(format!("{button}进入{}工坊，{action}", self.world.job_display_name(self.owner, rec.job)));
            }
        });
        if clicked && stock > 0 { return Some(RequirementLink::Place(id)); }
        if !clicked && !recipe_click { return None; }
        let rec = producer?;
        Some(RequirementLink::Craft(queued.map_or_else(|| WorkshopTarget::product(rec, id, 1),
            |o| WorkshopTarget::order(rec.job, o))))
    }
}
