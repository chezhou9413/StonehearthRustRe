use super::{RecipeView, WorkshopPage, WorkshopTarget, bench_status};
use crate::ui_assets::UiTextures;
use egui::{Color32, CursorIcon, Response, Ui};
use sh_assets::AssetDatabase;
use sh_sim::{CraftOrder, CraftOrderMode, ResolvedIngredient, ResolvedRecipe, ResourceId};

mod menu;

//单条可制作该原料的候选来源，已排除直接自耗且不净增产的配方。
struct Supplier<'a> {
    recipe: &'a ResolvedRecipe,
    item: ResourceId,
    item_name: &'a str,
    gross: u32,
    consumed: u32,
    net: u32,
    staff: usize,
    staff_level: u8,
    active: bool,
    paused: bool,
    bench_text: String,
    bench_ready: bool,
    byproduct: bool,
    parent_cycle: bool,
}

impl Supplier<'_> {
    //优先推荐未停工且有合格人手的工坊。
    fn staff_ready(&self) -> bool {
        self.active && !self.paused
    }
}

//精确原料和材质原料共用同一候选切片。
fn ing_choices(ing: &ResolvedIngredient) -> &[ResourceId] {
    ing.candidates.as_deref().unwrap_or(ing.exact_res.as_slice())
}

//维持目标先扣除全城成品及在制产量，查看工单还要保留本单已开工批次的原料需求。
fn batches(view: &RecipeView<'_>, recipe: &ResolvedRecipe, page: &WorkshopPage, source: Option<&CraftOrder>) -> u32 {
    let mode = source.map_or_else(|| {
        if page.maintain { CraftOrderMode::Maintain(page.maintain_quantity) }
        else { CraftOrderMode::Make(page.make_quantity) }
    }, |order| order.mode);
    match mode {
        CraftOrderMode::Make(n) => n.saturating_sub(source.map_or(0, |o| o.completed)),
        CraftOrderMode::Maintain(n) => view.sources.output(view.world, recipe)
            .supply_batches(view.world, recipe, n, source),
    }
}

//汇总候选工坊的等级门槛与本城工匠现状。
fn level_summary(cand: &Supplier<'_>) -> String {
    let job = cand.recipe.job.localized_label();
    if cand.paused {
        format!("Lv.{}（工坊暂停）", cand.recipe.min_level)
    } else if cand.staff == 0 {
        format!("Lv.{}（缺{job}）", cand.recipe.min_level)
    } else if cand.staff_level < cand.recipe.min_level {
        format!("Lv.{}（当前 {} 级）", cand.recipe.min_level, cand.staff_level)
    } else if !cand.active {
        format!("Lv.{}（合格工匠暂不可用）", cand.recipe.min_level)
    } else {
        format!("Lv.{}", cand.recipe.min_level)
    }
}

//存在同件直接消耗时明确标出净产量、总产出和消耗量。
fn yield_summary(cand: &Supplier<'_>) -> String {
    if cand.consumed > 0 {
        format!("净产 {} 件/批（产 {} 耗 {}）", cand.net, cand.gross, cand.consumed)
    } else {
        format!("每批 {} 件", cand.net)
    }
}

impl RecipeView<'_> {
    //暂停的来源已有同配方工单时直接定位，方便恢复生产。
    fn supplier_target(&self, supplier: &Supplier<'_>, extra: u32) -> WorkshopTarget {
        let recipe = supplier.recipe;
        if supplier.paused && let Some(order) = self.world.workshops[recipe.job.index()].visible_orders(self.owner)
            .find(|order| order.recipe_id == recipe.id && !order.awaiting_final_pickup()) {
            return WorkshopTarget::order(recipe.job, order);
        }
        WorkshopTarget::product(recipe, supplier.item, extra)
    }

    //数量角标只查询这些物品对应的配方，不在每个原料格遍历整份目录。
    pub(super) fn supplier_count(&self, parent: &ResolvedRecipe, choices: &[ResourceId]) -> usize {
        choices.iter().map(|&id| self.world.workshop_producers(self.owner, id)
            .filter(|r| (r.job != parent.job || r.id != parent.id) && r.net_output(id) > 0).count()).sum()
    }

    //优先选能独立开工且工匠和工作台就绪的来源，候选的实际产量按净增量计算。
    fn suppliers(&self, parent: &ResolvedRecipe, choices: &[ResourceId]) -> Vec<Supplier<'_>> {
        let mut list = Vec::new();
        let mut crews = vec![None; self.world.workshops.len()];
        for &id in choices {
            for r in self.world.workshop_producers(self.owner, id) {
                if r.job == parent.job && r.id == parent.id { continue; }
                let gross = r.produced_units(id);
                let consumed = r.direct_input(id);
                let net = gross.saturating_sub(consumed);
                if net == 0 { continue; }
                let ((staff, staff_level), level) = *crews[r.job.index()].get_or_insert_with(|| (
                    self.world.job_staff_stats(self.owner, r.job), self.world.available_crafter_level(self.owner, r.job),
                ));
                let parent_cycle = parent.produces.iter().any(|&(pid, qty)| {
                    qty > 0 && r.ingredients.iter().any(|ing| ing_choices(ing).contains(&pid))
                });
                let info = self.sources.bench_plan(self.world).overview(self.world, self.owner, r);
                let (bench_text, bench_ready) = bench_status(self.world, r, &info);
                list.push(Supplier {
                    recipe: r, item: id, item_name: self.world.resources.get(id).display_name.as_str(),
                    gross, consumed, net, staff, staff_level, bench_text, bench_ready,
                    active: level.is_some_and(|n| n >= r.min_level), paused: self.world.workshops[r.job.index()].paused(self.owner),
                    byproduct: r.produces[0].0 != id, parent_cycle,
                });
            }
        }
        list.sort_by(|a, b| {
            (
                a.paused, a.parent_cycle,
                !a.staff_ready(),
                !a.bench_ready,
                a.byproduct,
                a.recipe.min_level,
                std::cmp::Reverse(a.net),
                a.item_name,
                a.recipe.job.index(),
                a.recipe.name.as_str(),
                a.recipe.id.as_str(),
            )
            .cmp(&(
                b.paused, b.parent_cycle,
                !b.staff_ready(),
                !b.bench_ready,
                b.byproduct,
                b.recipe.min_level,
                std::cmp::Reverse(b.net),
                b.item_name,
                b.recipe.job.index(),
                b.recipe.name.as_str(),
                b.recipe.id.as_str(),
            ))
        });
        list
    }

    //悬停时同一模拟步共用整张配方的差额，切换数量、顺序、暂停状态或点击后重新计算。
    fn shortage_estimate(
        &self, rec: &ResolvedRecipe, page: &WorkshopPage, source: Option<&CraftOrder>, index: usize, resp: &Response,
    ) -> (u32, u32, u32) {
        let n = batches(self, rec, page, source);
        if n == 0 { return (0, 0, 0); }
        let key = egui::Id::new(("workshop_inputs", self.world.world_seed, self.owner, rec.job, &rec.id, source.map(|o| o.id), n));
        let state = (self.world.tick_count, self.world.rev_world_state);
        if !resp.clicked() && let Some((at, rows)) = resp.ctx.data(|d| d.get_temp::<((u64, u64), Vec<(u32, u32)>)>(key))
            && at == state {
            return (n, rows[index].0, rows[index].1);
        }
        let current = self.world.batch_shortages(self.owner, &rec.ingredients, source, self.stock, n);
        let planned = self.world.projected_shortages(self.owner, rec, source, self.stock, n);
        let rows: Vec<_> = current.into_iter().zip(planned).collect();
        let (missing, extra) = rows[index];
        resp.ctx.data_mut(|d| d.insert_temp(key, (state, rows)));
        (n, missing, extra)
    }

    //悬停原料格显示整单缺口、首选制作方式及右键手动选择提示。
    #[allow(clippy::too_many_arguments)]
    fn ingredient_tooltip(
        &self,
        ui: &mut Ui,
        ing: &ResolvedIngredient,
        choices: &[ResourceId],
        suppliers: &[Supplier<'_>],
        n: u32,
        missing: u32,
        extra: u32,
    ) {
        let count = self.world.ingredient_count(self.owner, ing, self.stock);
        ui.strong(format!("{}　每批 {} 件 · 可领 {count} 件", ing.label, ing.amount));
        if choices.len() > 1 {
            for &kind in choices {
                let qty = self.stock[kind.0 as usize];
                if qty > 0 { ui.label(format!("{} ×{qty}", self.world.resources.get(kind).display_name)); }
            }
        }
        if n == 0 {
            ui.label("当前无需另行备料");
        } else if extra > missing {
            ui.label(format!("{n} 批按当前现货还缺 {missing} 件"));
            ui.colored_label(Color32::LIGHT_RED, format!("先扣除其他工单用料并计入待产和在途成品后，还缺 {extra} 件"));
        } else if missing > 0 {
            ui.colored_label(Color32::LIGHT_RED, format!("{n} 批共需 {} 件 · 尚缺 {missing} 件", n.saturating_mul(ing.amount)));
            if extra < missing {
                ui.label(format!("已排产和待入库的成品预计可补 {} 件", missing - extra));
                ui.weak("已扣除其他工单用料，停工和维持单只计已开工批次。");
            }
        } else {
            ui.label(format!("{n} 批用料已够"));
        }
        if let Some(first) = suppliers.first() {
            ui.separator();
            let yield_text = yield_summary(first);
            let title = if choices.len() > 1 || first.item_name != ing.label {
                format!("首选：{} · {}工坊 · {} · {yield_text}",
                    first.item_name, first.recipe.job.localized_label(), first.recipe.name)
            } else {
                format!("{}工坊 · {} · {yield_text}",
                    first.recipe.job.localized_label(), first.recipe.name)
            };
            ui.strong(title);
            ui.label(format!("{} · {}", level_summary(first), first.bench_text));
            if first.parent_cycle {
                ui.colored_label(Color32::from_rgb(245, 175, 85), "注意：该配方与当前配方互为原料");
            }
            if first.paused {
                ui.weak("左键查看工坊，恢复生产后再确认需要补做的批数");
            } else if extra > 0 {
                let qty = extra.div_ceil(first.net);
                ui.label(format!("预计还缺 {extra} 件 · 需补 {qty} 批"));
                ui.weak(format!("左键查看首选并预填 {} 批，确认后才下单", qty.min(99)));
            } else {
                ui.weak("预计无需补单，左键查看首选制作配方");
            }
            if suppliers.len() > 1 {
                ui.colored_label(
                    Color32::from_rgb(255, 210, 90),
                    format!("共有 {} 种可用制作方式，右键原料格手动选择", suppliers.len()),
                );
            } else {
                ui.weak("右键原料格可查看候选详情");
            }
        } else {
            ui.weak("本城暂时没有可用的制作配方");
            if !choices.is_empty() {
                ui.label("左键查找原料所在的农田或野外采集点。");
            }
        }
    }

    //在悬停或右键的原料格中预估整单缺口，左键进入首选，右键手动挑选候选配方。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ingredient_link(
        &self,
        tex: &mut UiTextures,
        assets: &AssetDatabase,
        resp: Response,
        rec: &ResolvedRecipe,
        page: &WorkshopPage,
        source: Option<&CraftOrder>,
        index: usize,
        supplier_count: usize,
    ) -> Option<WorkshopTarget> {
        let ing = &rec.ingredients[index];
        let choices = ing_choices(ing);
        let mut picked = None;
        let menu_open = if supplier_count > 0 {
            resp.context_menu(|ui| {
                let (n, missing, extra) = self.shortage_estimate(rec, page, source, index, &resp);
                let suppliers = self.suppliers(rec, choices);
                picked = self.supplier_menu(ui, tex, assets, ing, choices, &suppliers, n, missing, extra);
            })
            .is_some()
        } else {
            false
        };
        if picked.is_some() {
            return picked;
        }
        if menu_open || (!resp.hovered() && !resp.clicked()) {
            return None;
        }
        let (n, missing, extra) = self.shortage_estimate(rec, page, source, index, &resp);
        let suppliers = if supplier_count > 0 { self.suppliers(rec, choices) } else { Vec::new() };
        let preferred = suppliers.first().map(|s| self.supplier_target(s, extra));
        let resp = if preferred.is_some() { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
        let clicked = resp.clicked();
        resp.on_hover_ui(|ui| {
            self.ingredient_tooltip(ui, ing, choices, &suppliers, n, missing, extra);
        });
        if clicked { preferred } else { None }
    }
}
