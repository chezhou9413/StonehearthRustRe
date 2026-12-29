use sh_assets::i18n::{self as lang, ExpectText as _};
use super::{RecipeView, WorkshopPage, hover_sound};
use crate::audio::SfxKind;
use crate::ui::UiActions;
use crate::ui_hud::skin;
use egui::{Button, Color32, Rect, RichText, ScrollArea, Ui, vec2};
use sh_sim::work_supplies::BenchPlan;
use sh_sim::{CraftOrderMode, CraftPlan, CraftRequest, GameWorld, PlannedCraft, ResolvedRecipe};

const TEXT_WARM: Color32 = Color32::from_rgb(242, 234, 220);
const TEXT_MUTED: Color32 = Color32::from_rgb(196, 186, 168);
const TEXT_WARN: Color32 = Color32::from_rgb(240, 194, 88);

const BTN_FILL: Color32 = Color32::from_rgb(56, 50, 44);
const BTN_SUBMIT_FILL: Color32 = Color32::from_rgb(84, 70, 44);
const BTN_DISABLED_FILL: Color32 = Color32::from_rgb(40, 37, 34);

//工坊备料预览面板的按钮操作结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    None,
    Back,
    Refresh,
    Submit,
    Locate(usize),
}

//预览保留玩家看到的工单和条件，只有显式刷新才会改变内容。
pub(crate) struct Preview {
    pub(crate) request: CraftRequest,
    plan: Result<CraftPlan, String>,
    heading: String,
    rows: Vec<(String, Vec<String>)>,
    blocked: Option<(usize, String)>,
}

impl Preview {
    //每次打开或刷新时查一次人员、工位和队列状态，滚动时复用文字。
    pub(crate) fn new(world: &GameWorld, owner: u8, request: CraftRequest) -> Self {
        let plan = world.craft_plan(owner, &request);
        let heading = match &request {
            CraftRequest::Queue { job, recipe_id, .. } => {
                let name = world.workshop_recipe(owner, *job, recipe_id)
                    .map_or(recipe_id.as_str(), |r| r.name.as_str());
                lang::trf("ui.workshop.material_prepared_produced", &[format_args!("{name}")])
            }
            CraftRequest::Supply { job, order_id } => lang::trf("ui.workshop.worksheet_feeding_material_only", &[format_args!("{}", world.job_display_name(owner, *job)), format_args!("{order_id}")]),
            CraftRequest::Feed { pasture_id } => {
                let name = world.pasture_zones.iter().find(|p| p.owner == owner && p.id == *pasture_id)
                    .and_then(|p| p.definition(&world.resources)).and_then(|d| d.feed_resource)
                    .map_or(lang::tr("ui.workshop.feed"), |id| world.resources.get(id).display_name.as_str());
                lang::trf("ui.workshop.all_city_ranch_supplies", &[format_args!("{name}")])
            }
            CraftRequest::Build { site_id, town } => {
                let name = world.building(*site_id).filter(|s| s.owner == owner)
                    .map_or(lang::tr("ui.workshop.sites"), |s| s.name.as_str());
                if *town { lang::trf("ui.workshop.city_combines_supplies_start", &[format_args!("{name}")]) } else { lang::trf("ui.workshop.site_materials", &[format_args!("{name}")]) }
            }
        };
        let benches = BenchPlan::collect(world);
        let rows = plan.iter().flat_map(|p| &p.orders).map(|o| describe(world, owner, o, &benches)).collect();
        Self { request, plan, heading, rows, blocked: None }
    }

    //玩家点选后才查询地图，找不到可达货源时保留预览和具体受阻原因。
    pub(crate) fn locate(&mut self, world: &GameWorld, owner: u8, row: usize) -> Option<sh_sim::farming::IngredientSource> {
        let gap = &self.plan.as_ref().ok()?.missing[row];
        match super::links::locate_ingredient(world, owner, &gap.choices) {
            Ok(source) => Some(source),
            Err(reason) => {
                self.blocked = Some((row, reason));
                None
            }
        }
    }

    //各处只提交玩家确认过的清单，服务器重新计算后再决定是否入队。
    pub(crate) fn submit(self, actions: &mut UiActions) {
        if let Ok(plan) = self.plan {
            actions.craft_plan = Some((self.request, plan.orders));
            actions.sfx.push(SfxKind::UiConfirm);
        }
    }

    //标题与确认键均在滚动区外，长配方名和缺口清单只占正文。
    pub(crate) fn draw(&self, ui: &mut Ui, rect: Rect, world: &GameWorld, owner: u8) -> Action {
        ui.painter().rect_filled(rect, 4.0, Color32::from_rgb(32, 28, 23));
        let inner = rect.shrink(14.0);
        let header = inner.with_max_y(inner.top() + 36.0);
        let footer = inner.with_min_y(inner.bottom() - 52.0);
        let list = inner.with_min_y(header.bottom() + 6.0).with_max_y(footer.top() - 6.0);
        skin::fitted_caption(ui, header, egui::Align2::LEFT_CENTER, &self.heading, 18.0, 14.0, TEXT_WARM);
        ui.interact(header, ui.id().with("plan_heading"), egui::Sense::hover()).on_hover_text(&self.heading);
        let mut action = Action::None;
        skin::region(ui, list, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            ui.visuals_mut().override_text_color = Some(TEXT_WARM);
            ScrollArea::vertical().id_salt(("workshop_plan", &self.heading))
                .auto_shrink([false, false]).show(ui, |ui| self.body(ui, &mut action, world, owner));
        });
        skin::region(ui, footer, |ui| {
            let button = draw_footer(ui, submit_block_reason(&self.plan));
            if button != Action::None { action = button; }
        });
        action
    }

    //队列满时整组无法提交，缺少采集品仍可排单等料。
    fn body(&self, ui: &mut Ui, action: &mut Action, world: &GameWorld, owner: u8) {
        let plan = match &self.plan {
            Ok(plan) => plan,
            Err(reason) => { ui.colored_label(TEXT_WARN, reason); return; }
        };
        if let Some(job) = plan.full.first() {
            ui.colored_label(TEXT_WARN, lang::trf("ui.workshop.workshop_space_insufficient_entire_group", &[format_args!("{}", world.job_display_name(owner, *job))]));
            return;
        }
        ui.colored_label(TEXT_MUTED, lang::tr("ui.workshop.schedule_does_reserve_materials"));
        if plan.feed_bags > 0 {
            ui.label(lang::trf("ui.workshop.same_range_supplied_bag_s", &[format_args!("{}", plan.feed_bags),
                format_args!("{}", plan.feed_bags - plan.feed_missing),
                format_args!("{}", plan.feed_missing)]));
            ui.colored_label(TEXT_MUTED, lang::tr("ui.workshop.based_number_hungry_animals_each"));
        }
        if plan.sites > 0 {
            ui.label(lang::trf("ui.workshop.total_sites_containing_building_materials", &[format_args!("{}", plan.sites)]));
            ui.colored_label(TEXT_MUTED, lang::tr("ui.workshop.specified_quality_needs_physical_normal"));
        }
        if plan.linked > 0 {
            ui.label(lang::trf("ui.workshop.traced_zhang_work_order_keeps", &[format_args!("{}", plan.linked)]));
        }
        if matches!(self.request, CraftRequest::Queue { mode: CraftOrderMode::Maintain(_), .. }) {
            ui.colored_label(TEXT_MUTED, lang::tr("ui.workshop.maintenance_bill_net_spot_once"));
        }
        if !plan.missing.is_empty() {
            ui.add_space(10.0);
            ui.strong(lang::tr("ui.workshop.items_still_prepared"));
            for (idx, gap) in plan.missing.iter().enumerate() {
                ui.horizontal(|ui| {
                    if !gap.choices.is_empty() && ui.button(lang::tr("ui.workshop.looking_raw_materials"))
                        .on_hover_text(lang::tr("ui.workshop.check_agricultural_fields_field_collection")).clicked() {
                        *action = Action::Locate(idx);
                    }
                    ui.colored_label(TEXT_WARN, format!("{} × {}", gap.name, gap.count));
                });
                if let Some(job) = gap.paused {
                    ui.colored_label(TEXT_WARN, lang::trf("ui.workshop.workshop_suspended_please_resume_update", &[format_args!("{}", world.job_display_name(owner, job))]));
                }
                if let Some((row, reason)) = &self.blocked && *row == idx {
                    ui.colored_label(Color32::LIGHT_RED, reason);
                }
            }
        }
        ui.add_space(10.0);
        if self.rows.is_empty() {
            let message = if plan.missing.iter().any(|g| g.paused.is_some()) { lang::tr("ui.workshop.waiting_workshop_resume_without_adding") }
                else if plan.missing.is_empty() { lang::tr("ui.workshop.worksheets_have_prepared_already_production") }
                else { lang::tr("ui.workshop.direct_production_options_remaining_raw") };
            ui.label(message);
            return;
        }
        ui.strong(lang::trf("ui.workshop.ready_join_sheet", &[format_args!("{}", self.rows.len())]));
        for (index, (text, warnings)) in self.rows.iter().enumerate() {
            ui.separator();
            ui.label(RichText::new(format!("{}. {text}", index + 1)).strong().size(15.0));
            for warning in warnings { ui.colored_label(TEXT_WARN, warning); }
            ui.add_space(4.0);
        }
    }
}

//按工单列出工作台、等级和暂停条件，等待中的工坊也允许提前排单。
fn describe(world: &GameWorld, owner: u8, order: &PlannedCraft, benches: &BenchPlan) -> (String, Vec<String>) {
    let job = order.job;
    let recipe = world.workshop_recipe(owner, job, &order.recipe_id).expect_text("ui.workshop.reserve_plan_contains_only_formulas");
    let target = match order.mode {
        CraftOrderMode::Make(n) => lang::trf("ui.workshop.batch", &[format_args!("{n}")]),
        CraftOrderMode::Maintain(n) => lang::trf("ui.workshop.maintenance_items", &[format_args!("{n}")]),
    };
    let name = world.job_display_name(owner, job);
    let mut text = format!("{} · {name} · {target}", recipe.name);
    if let Some(before) = order.before { text.push_str(&lang::trf("ui.workshop.line_up_front", &[format_args!("{before}")])); }
    let mut warnings = Vec::new();
    let (staff, level) = world.job_staff_stats(owner, job);
    if staff == 0 {
        warnings.push(lang::trf("ui.workshop.town_yet", &[format_args!("{name}")]));
    } else if level < recipe.min_level {
        warnings.push(lang::trf("ui.workshop.yes_class_trades_crafts_current", &[format_args!("{}", recipe.min_level), format_args!("{level}")]));
    } else if !world.available_crafter_level(owner, job).is_some_and(|v| v >= recipe.min_level) {
        warnings.push(lang::tr("ui.workshop.please_check_functional_switch_health").into());
    }
    let (bench, ready) = super::bench_status(world, recipe, &benches.overview(world, owner, recipe));
    if !ready { warnings.push(bench); }
    if world.workshops[job.index()].paused_for(owner, order.mode.is_maintain()) {
        warnings.push(lang::tr("ui.workshop.workshop_suspended_so_we_t").into());
    }
    (text, warnings)
}

//普通配方加主单，点选现有工单时只补其余料。
pub(super) fn open(ui: &mut Ui, rect: Rect, view: &RecipeView<'_>, recipe: &ResolvedRecipe,
                   page: &mut WorkshopPage, actions: &mut UiActions) {
    if recipe.ingredients.is_empty() { return; }
    let queue = &view.world.workshops[view.job.index()];
    if page.source_order.is_some_and(|id| queue.visible_orders(view.owner).any(|o| o.id == id && queue.order_paused(o))) {
        let label = if queue.paused(view.owner) { lang::tr("ui.workshop.i_ll_make_up_when_2") } else { lang::tr("ui.workshop.i_ll_make_up_when") };
        ui.put(rect, Button::new(RichText::new(label).size(16.0)).sense(egui::Sense::hover()).fill(BTN_FILL));
        return;
    }
    let (title, tip) = if page.source_order.is_some() {
        (lang::tr("ui.workshop.sheet"), lang::tr("ui.workshop.arrange_intermediates_based_remaining_batches"))
    } else {
        (lang::tr("ui.workshop.preview_production_materials"), lang::tr("ui.workshop.see_raw_materials_need_made"))
    };
    let button = Button::new(RichText::new(title).size(16.0).color(TEXT_WARM)).fill(BTN_FILL);
    let response = ui.put(rect, button).on_hover_text(tip);
    hover_sound(&response, actions);
    if response.clicked() {
        let job = recipe.job;
        let request = match page.source_order {
            Some(order_id) => CraftRequest::Supply { job, order_id },
            None => {
                let mode = if page.maintain { CraftOrderMode::Maintain(page.maintain_quantity) }
                    else { CraftOrderMode::Make(page.make_quantity) };
                CraftRequest::Queue { job, recipe_id: recipe.id.clone(), mode }
            }
        };
        page.preview = Some(Preview::new(view.world, view.owner, request));
        actions.sfx.push(SfxKind::WorkshopHighlight);
    }
}

//只有确认时才发送请求，返回与刷新都不会影响队列。
pub(super) fn preview(ui: &mut Ui, rect: Rect, view: &RecipeView<'_>, page: &mut WorkshopPage, actions: &mut UiActions)
    -> Option<super::RequirementLink> {
    let mut preview = page.preview.take()?;
    match preview.draw(ui, rect, view.world, view.owner) {
        Action::None => page.preview = Some(preview),
        Action::Refresh => {
            page.preview = Some(Preview::new(view.world, view.owner, preview.request));
            actions.sfx.push(SfxKind::WorkshopAdjust);
        }
        Action::Back => actions.sfx.push(SfxKind::WorkshopHighlight),
        Action::Submit => preview.submit(actions),
        Action::Locate(row) => {
            if let Some(source) = preview.locate(view.world, view.owner, row) {
                return Some(super::RequirementLink::Ingredient(source));
            }
            page.preview = Some(preview);
        }
    }
    None
}

//渲染底部固定按钮栏并返回本次点击的操作。
fn draw_footer(ui: &mut Ui, block_reason: Option<&str>) -> Action {
    let mut action = Action::None;
    ui.separator();
    ui.add_space(7.0);

    let gap = 8.0;
    let total_w = ui.available_width() - gap * 2.0;
    let side_w = 86.0;
    let submit_w = total_w - side_w * 2.0;
    let btn_h = 30.0;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;

        let back_btn = Button::new(RichText::new(lang::tr("ui.workshop.back")).color(TEXT_WARM).size(14.0))
            .fill(BTN_FILL)
            .min_size(vec2(side_w, btn_h));
        if ui.add(back_btn).clicked() {
            action = Action::Back;
        }

        let refresh_btn = Button::new(RichText::new(lang::tr("ui.workshop.refresh")).color(TEXT_WARM).size(14.0))
            .fill(BTN_FILL)
            .min_size(vec2(side_w, btn_h));
        if ui.add(refresh_btn).clicked() {
            action = Action::Refresh;
        }

        let can_submit = block_reason.is_none();
        let submit_text_color = if can_submit { TEXT_WARM } else { TEXT_MUTED };
        let submit_fill = if can_submit {
            BTN_SUBMIT_FILL
        } else {
            BTN_DISABLED_FILL
        };
        let submit_btn = Button::new(
            RichText::new(lang::tr("ui.workshop.confirm_order"))
                .color(submit_text_color)
                .size(14.0)
                .strong(),
        )
        .fill(submit_fill)
        .min_size(vec2(submit_w, btn_h));
        let mut resp = ui.add_enabled(can_submit, submit_btn);
        if let Some(reason) = block_reason {
            resp = resp.on_disabled_hover_text(reason);
        }
        if resp.clicked() {
            action = Action::Submit;
        }
    });

    action
}

//检查当前备料结果是否禁止确认下单并返回原因。
fn submit_block_reason(plan: &Result<CraftPlan, String>) -> Option<&'static str> {
    match plan {
        Err(_) => Some(lang::tr("ui.workshop.recipe_worksheet_valid")),
        Ok(plan) if !plan.full.is_empty() => Some(lang::tr("ui.workshop.s_enough_space_workshop_please")),
        Ok(plan) if plan.orders.is_empty() => Some(lang::tr("ui.workshop.additional_work_orders_submit")),
        Ok(_) => None,
    }
}
