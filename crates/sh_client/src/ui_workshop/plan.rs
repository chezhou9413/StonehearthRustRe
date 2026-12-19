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
                format!("备料并制作 · {name}")
            }
            CraftRequest::Supply { job, order_id } => format!("{}工单 #{order_id} · 仅补原料", world.job_display_name(owner, *job)),
            CraftRequest::Feed { pasture_id } => {
                let name = world.pasture_zones.iter().find(|p| p.owner == owner && p.id == *pasture_id)
                    .and_then(|p| p.definition(&world.resources)).and_then(|d| d.feed_resource)
                    .map_or("饲料", |id| world.resources.get(id).display_name.as_str());
                format!("全城牧场备料 · {name}")
            }
            CraftRequest::Build { site_id, town } => {
                let name = world.buildings.iter().find(|s| s.id == *site_id && s.owner == owner)
                    .map_or("工地", |s| s.name.as_str());
                if *town { format!("本城合并备料 · 从「{name}」开始") } else { format!("工地备料 · {name}") }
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
            ui.colored_label(TEXT_WARN, format!("{}工坊空位不足，整组未下单。请腾出位置后刷新。", world.job_display_name(owner, *job)));
            return;
        }
        ui.colored_label(TEXT_MUTED, "已扣除其他工单的用料。暂停单、暂停工坊和维持单只计已开工的批次。预览不预留物资。");
        if plan.feed_bags > 0 {
            ui.label(format!("同类牧场待供 {} 袋，已有安排 {} 袋，还缺 {} 袋。",
                plan.feed_bags, plan.feed_bags - plan.feed_missing, plan.feed_missing));
            ui.colored_label(TEXT_MUTED, "按各栏饥饿牲畜数分别折算，已经扣除栏内剩料和牧羊人正在领取或运送的饲料。");
        }
        if plan.sites > 0 {
            ui.label(format!("共 {} 座工地，含建材、门窗、家具及所需原料。", plan.sites));
            ui.colored_label(TEXT_MUTED, "指定品质需有对应实物，普通工单无法保证成品品质。");
        }
        if plan.linked > 0 {
            ui.label(format!("已追查 {} 张已有工单，保留原单，只补缺少的原料。", plan.linked));
        }
        if matches!(self.request, CraftRequest::Queue { mode: CraftOrderMode::Maintain(_), .. }) {
            ui.colored_label(TEXT_MUTED, "维持单扣除现货和在制产量后，按剩余缺口备料一次。");
        }
        if !plan.missing.is_empty() {
            ui.add_space(10.0);
            ui.strong("仍需准备的物品");
            for (idx, gap) in plan.missing.iter().enumerate() {
                ui.horizontal(|ui| {
                    if !gap.choices.is_empty() && ui.button("找原料")
                        .on_hover_text("查看农田或野外采集点，定位不会提交工单或派工").clicked() {
                        *action = Action::Locate(idx);
                    }
                    ui.colored_label(TEXT_WARN, format!("{} × {}", gap.name, gap.count));
                });
                if let Some(job) = gap.paused {
                    ui.colored_label(TEXT_WARN, format!("{}工坊已暂停，请恢复后刷新计划。", world.job_display_name(owner, job)));
                }
                if let Some((row, reason)) = &self.blocked && *row == idx {
                    ui.colored_label(Color32::LIGHT_RED, reason);
                }
            }
        }
        ui.add_space(10.0);
        if self.rows.is_empty() {
            let message = if plan.missing.iter().any(|g| g.paused.is_some()) { "等待工坊恢复，未重复追加停工中的配方。" }
                else if plan.missing.is_empty() { "已备齐或已有工单在制作，无需补单。" }
                else { "剩余原料没有可直接安排的制作方式。" };
            ui.label(message);
            return;
        }
        ui.strong(format!("准备加入 {} 张工单", self.rows.len()));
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
    let recipe = world.workshop_recipe(owner, job, &order.recipe_id).expect("备料计划只含本城可用的配方");
    let target = match order.mode {
        CraftOrderMode::Make(n) => format!("{n} 批"),
        CraftOrderMode::Maintain(n) => format!("维持 {n} 件"),
    };
    let name = world.job_display_name(owner, job);
    let mut text = format!("{} · {name} · {target}", recipe.name);
    if let Some(before) = order.before { text.push_str(&format!(" · 排在 #{before} 前")); }
    let mut warnings = Vec::new();
    let (staff, level) = world.job_staff_stats(owner, job);
    if staff == 0 {
        warnings.push(format!("本城还没有{name}"));
    } else if level < recipe.min_level {
        warnings.push(format!("需要 {} 级工匠，当前最高 {level} 级", recipe.min_level));
    } else if !world.available_crafter_level(owner, job).is_some_and(|v| v >= recipe.min_level) {
        warnings.push("合格工匠暂时无法接单，请检查本职开关和健康状况".into());
    }
    let (bench, ready) = super::bench_status(world, recipe, &benches.overview(world, owner, recipe));
    if !ready { warnings.push(bench); }
    if world.workshops[job.index()].paused(owner) { warnings.push("工坊已暂停，恢复后才能开工".into()); }
    (text, warnings)
}

//普通配方加主单，点选现有工单时只补其余料。
pub(super) fn open(ui: &mut Ui, rect: Rect, view: &RecipeView<'_>, recipe: &ResolvedRecipe,
                   page: &mut WorkshopPage, actions: &mut UiActions) {
    if recipe.ingredients.is_empty() { return; }
    let queue = &view.world.workshops[view.job.index()];
    if page.source_order.is_some_and(|id| queue.visible_orders(view.owner).any(|o| o.id == id && queue.order_paused(o))) {
        let label = if queue.paused(view.owner) { "恢复工坊后可补料" } else { "恢复工单后可补料" };
        ui.put(rect, Button::new(RichText::new(label).size(16.0)).sense(egui::Sense::hover()).fill(BTN_FILL));
        return;
    }
    let (title, tip) = if page.source_order.is_some() {
        ("为这张工单补原料", "根据剩余批数安排中间制品，保留原工单")
    } else {
        ("预览备料并制作", "按上方数量和模式，查看需要一起制作的原料")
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

        let back_btn = Button::new(RichText::new("返回").color(TEXT_WARM).size(14.0))
            .fill(BTN_FILL)
            .min_size(vec2(side_w, btn_h));
        if ui.add(back_btn).clicked() {
            action = Action::Back;
        }

        let refresh_btn = Button::new(RichText::new("刷新").color(TEXT_WARM).size(14.0))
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
            RichText::new("确认下单")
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
        Err(_) => Some("配方或工单已失效"),
        Ok(plan) if !plan.full.is_empty() => Some("工坊空位不足，请先腾出位置"),
        Ok(plan) if plan.orders.is_empty() => Some("没有可提交的新增工单"),
        Ok(_) => None,
    }
}
