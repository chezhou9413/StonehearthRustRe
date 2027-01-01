use sh_assets::i18n as lang;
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

//维持目标先扣除全城成品及在制产量，查看工单还要保留本单已开工批次的原料需求。
pub(super) fn batches(view: &RecipeView<'_>, recipe: &ResolvedRecipe, page: &WorkshopPage, source: Option<&CraftOrder>) -> u32 {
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
fn level_summary(cand: &Supplier<'_>, job: &str) -> String {
    let level = super::level_requirement(cand.recipe.min_level);
    if cand.paused {
        lang::trf("ui.workshop.workshop_suspended", &[format_args!("{level}")])
    } else if cand.staff == 0 {
        lang::trf("ui.workshop.missing_2", &[format_args!("{level}"), format_args!("{job}")])
    } else if cand.staff_level < cand.recipe.min_level {
        lang::trf("ui.workshop.current_levels", &[format_args!("{level}"), format_args!("{}", cand.staff_level)])
    } else if !cand.active {
        lang::trf("ui.workshop.qualified_craftsmen_available_time_being", &[format_args!("{level}")])
    } else {
        level
    }
}

//存在同件直接消耗时明确标出净产量、总产出和消耗量。
fn yield_summary(cand: &Supplier<'_>) -> String {
    if cand.consumed > 0 {
        lang::trf("ui.workshop.net_production_producted_use", &[format_args!("{}", cand.net),
                    format_args!("{}", cand.gross),
                    format_args!("{}", cand.consumed)])
    } else {
        lang::trf("ui.workshop.each_batch_items", &[format_args!("{}", cand.net)])
    }
}

impl RecipeView<'_> {
    //指定草药和可替换的药草组都优先查采集点，制成的药品仍按普通配方处理。
    pub(super) fn raw_herbs(&self, choices: &[ResourceId]) -> bool {
        use sh_assets::vanilla::MaterialMask;
        !choices.is_empty() && choices.iter().all(|&id| {
            let meta = &self.world.resources.get(id).meta;
            meta.consumable_heal.is_none() && meta.material_mask.intersects(MaterialMask(MaterialMask::HERB))
        })
    }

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
            .filter(|r| (choices.len() == 1 || !r.ignore_recycling)
                && (r.job != parent.job || r.id != parent.id) && r.net_output(id) > 0).count()).sum()
    }

    //优先选能独立开工且工匠和工作台就绪的来源，候选的实际产量按净增量计算。
    fn suppliers(&self, parent: &ResolvedRecipe, choices: &[ResourceId]) -> Vec<Supplier<'_>> {
        let mut list = Vec::new();
        let mut crews = vec![None; self.world.workshops.len()];
        for &id in choices {
            for r in self.world.workshop_producers(self.owner, id) {
                //多种材料都能替代时，来源推荐和自动备料共同排除只适合手工指定的转化。
                if (r.job == parent.job && r.id == parent.id) || (choices.len() > 1 && r.ignore_recycling) { continue; }
                let gross = r.produced_units(id);
                let consumed = r.direct_input(id);
                let net = gross.saturating_sub(consumed);
                if net == 0 { continue; }
                let ((staff, staff_level), level) = *crews[r.job.index()].get_or_insert_with(|| (
                    self.world.job_staff_stats(self.owner, r.job), self.world.available_crafter_level(self.owner, r.job),
                ));
                let parent_cycle = parent.produces.iter().any(|&(pid, qty)| {
                    qty > 0 && r.ingredients.iter().any(|ing| ing.choices().contains(&pid))
                });
                let info = self.sources.bench_plan(self.world).overview(self.world, self.owner, r);
                let (bench_text, bench_ready) = bench_status(self.world, r, &info);
                list.push(Supplier {
                    recipe: r, item: id, item_name: self.world.resources.get(id).display_name.as_str(),
                    gross, consumed, net, staff, staff_level, bench_text, bench_ready,
                    active: level.is_some_and(|n| n >= r.min_level), paused: self.world.workshops[r.job.index()].paused_for(self.owner, false),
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
        let planned = self.world.projected_shortages(self.owner, rec, source, self.sources, n);
        let rows: Vec<_> = current.into_iter().zip(planned).collect();
        let (missing, extra) = rows[index];
        resp.ctx.data_mut(|d| d.insert_temp(key, (state, rows)));
        (n, missing, extra)
    }

    //占用量只提示给新单，已有工单的预约在本批用料中单列。
    pub(super) fn unavailable_hint(&self, ui: &mut Ui, ing: &ResolvedIngredient) {
        let held = self.sources.unavailable_units(self.world, ing);
        if held > 0 {
            ui.weak(lang::trf("ui.workshop.unavailable_ingredients", &[format_args!("{held}")]));
        }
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
        let count = self.world.ingredient_count(self.owner, ing, &self.sources.totals);
        ui.strong(lang::trf("ui.workshop.each_batch_items_accessible_items", &[format_args!("{}", ing.label), format_args!("{}", ing.amount), format_args!("{count}")]));
        let incoming = self.world.ingredient_count(self.owner, ing, self.stock) - count;
        if incoming > 0 {
            ui.colored_label(Color32::GOLD, lang::trf("ui.workshop.incoming_ingredients", &[format_args!("{incoming}")]));
        }
        if choices.len() > 1 {
            let mut kinds = choices.to_vec();
            kinds.sort_by_key(|id| std::cmp::Reverse(self.stock[id.0 as usize]));
            for &kind in kinds.iter().take(6) {
                let qty = self.stock[kind.0 as usize];
                ui.label(format!("{} ×{qty}", self.world.resources.get(kind).display_name));
            }
            if kinds.len() > 6 {
                ui.weak(lang::trf("ui.workshop.more_candidates", &[format_args!("{}", kinds.len() - 6)]));
            }
        }
        if n == 0 {
            ui.label(lang::tr("ui.workshop.s_need_anything_else_time"));
        } else if extra > missing {
            ui.label(lang::trf("ui.workshop.we_re_short_current_spot", &[format_args!("{n}"), format_args!("{missing}")]));
            ui.colored_label(Color32::LIGHT_RED, lang::trf("ui.workshop.after_deduction_other_individual_items", &[format_args!("{extra}")]));
        } else if missing > 0 {
            ui.colored_label(Color32::LIGHT_RED, lang::trf("ui.workshop.total_requirements_items_yet_available", &[format_args!("{n}"),
                format_args!("{}", n.saturating_mul(ing.amount)),
                format_args!("{missing}")]));
            if extra < missing {
                ui.label(lang::trf("ui.workshop.products_released_awaiting_storage_expected", &[format_args!("{}", missing - extra)]));
                ui.weak(lang::tr("ui.workshop.other_worksheets_have_deducted_work"));
            }
        } else {
            ui.label(lang::trf("ui.workshop.s_enough_batch", &[format_args!("{n}")]));
        }
        if ing.currency { return; }
        if let Some(first) = suppliers.first() {
            ui.separator();
            let yield_text = yield_summary(first);
            let job = self.world.job_display_name(self.owner, first.recipe.job);
            let title = if choices.len() > 1 || first.item_name != ing.label {
                lang::trf("ui.workshop.preferred_workshops", &[format_args!("{}", first.item_name),
                            format_args!("{job}"),
                            format_args!("{}", first.recipe.name),
                            format_args!("{yield_text}")])
            } else {
                lang::trf("ui.workshop.workshops_2", &[format_args!("{job}"), format_args!("{}", first.recipe.name), format_args!("{yield_text}")])
            };
            ui.strong(title);
            ui.label(format!("{} · {}", level_summary(first, job), first.bench_text));
            if first.parent_cycle {
                ui.colored_label(Color32::from_rgb(245, 175, 85), lang::tr("ui.workshop.note_formulation_mutually_reinforcing_current"));
            }
            if self.raw_herbs(choices) {
                ui.label(lang::tr("ui.workshop.left_click_find_agricultural_fields"));
            } else if first.paused {
                ui.weak(lang::tr("ui.workshop.left_click_workshop_confirm_number"));
            } else if extra > 0 {
                let qty = extra.div_ceil(first.net);
                ui.label(lang::trf("ui.workshop.expected_items_need_completed_batch", &[format_args!("{extra}"), format_args!("{qty}")]));
                ui.weak(lang::trf("ui.workshop.left_see_preferred_prefill_i", &[format_args!("{}", qty.min(99))]));
            } else {
                ui.weak(lang::tr("ui.workshop.expected_will_patches_left_key"));
            }
            if suppliers.len() > 1 {
                ui.colored_label(
                    Color32::from_rgb(255, 210, 90),
                    lang::trf("ui.workshop.common_active_production_method_right", &[format_args!("{}", suppliers.len())]),
                );
            } else {
                ui.weak(lang::tr("ui.workshop.right_key_source_grid_see"));
            }
        } else {
            ui.weak(lang::tr("ui.workshop.we_don_t_have_any"));
            if !choices.is_empty() {
                ui.label(lang::tr("ui.workshop.left_click_find_agricultural_fields"));
            }
        }
        if !choices.is_empty() {
            ui.label(lang::tr("ui.workshop.locate_shortcuts"));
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
        actions: &mut crate::ui::UiActions,
    ) -> Option<WorkshopTarget> {
        let ing = &rec.ingredients[index];
        let choices = ing.choices();
        let mut picked = None;
        let menu_open = if supplier_count > 0 || choices.len() > 1 {
            resp.context_menu(|ui| {
                if choices.len() > 1 {
                    super::preferences::material(ui, self, rec, index, actions);
                    if supplier_count == 0 { return; }
                    ui.separator();
                }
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
            if source.is_none() && missing > 0 {
                self.unavailable_hint(ui, ing);
            } else if let Some(batch) = source.and_then(|o| self.world.workshops[rec.job.index()].supply_batch(o.id)) {
                let committed = batch.committed_input(index);
                if committed > 0 {
                    ui.colored_label(Color32::LIGHT_GREEN, lang::trf("ui.workshop.committed_input", &[format_args!("{committed}")]));
                }
            }
            self.ingredient_tooltip(ui, ing, choices, &suppliers, n, missing, extra);
        });
        if clicked { preferred } else { None }
    }
}
