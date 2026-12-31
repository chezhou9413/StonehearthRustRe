use sh_assets::i18n as lang;
mod controls;
mod groups;
mod links;
mod orders;
mod outputs;
mod paper;
mod preferences;
pub(crate) mod plan;
mod recipes;
mod requirements;
mod supplies;
mod workers;
pub(crate) use links::{ReturnPage, WorkshopTarget, locate_ingredient, planter_source};
pub(crate) use requirements::bench_status;
use requirements::RecipeView;
use crate::audio::SfxKind;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{WindowPosition, fitted_area, hover_sound, skin_tab};
use crate::ui_hud::skin;
use egui::{Align2, Color32, Context, Rect, Ui};
use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, JobId};

//工坊只在玩家点选需求后跳转。摆放和采集仍需玩家在地图上确认。
enum RequirementLink {
    Craft(WorkshopTarget),
    Place(sh_sim::ResourceId),
    Product(sh_sim::ResourceId, sh_sim::storage::ItemQuality),
    Ingredient(sh_sim::farming::IngredientSource),
    Worker(u32),
    Pickup(glam::IVec3, sh_sim::work_supplies::PickupTarget),
}

//工坊按钮和提示沿用当前语言的文案。
fn label(name: &str) -> String {
    sh_assets::i18n::t(&format!("stonehearth.ui.game.show_workshop.{name}"))
}

//入职即可制作的配方没有额外的等级要求。
fn level_requirement(level: u8) -> String {
    if level <= 1 { label("level_requirement_none") } else { lang::trf("ui.workshop.level", &[format_args!("{level}")]) }
}

//各职业的搜索、页签和下单条件在关窗及切换工坊后保留。
pub(crate) struct WorkshopPage {
    search: String,
    selected_recipe: Option<String>,
    source_order: Option<u32>,
    focus_recipe: bool,
    make_quantity: u32,
    maintain_quantity: u32,
    tab: u8,
    maintain: bool,
    list_maintain: bool,
    queue_anyway: bool,
    preview: Option<plan::Preview>,
    sorting: Option<orders::Sorting>,
}

impl Default for WorkshopPage {
    //初次打开工坊显示配方并定量制作一批。
    fn default() -> Self {
        Self { search: String::new(), selected_recipe: None, source_order: None, focus_recipe: false, make_quantity: 1, maintain_quantity: 1,
            tab: 0, maintain: false, list_maintain: false, queue_anyway: false, preview: None, sorting: None }
    }
}

impl UiState {
    //图鉴和工坊共用库存定位，镜头落在能实际领取的实物或箱柜上。
    pub(crate) fn focus_pickup(&mut self, cell: glam::IVec3, target: sh_sim::work_supplies::PickupTarget,
        mode: &mut crate::ui::ToolMode, actions: &mut UiActions) {
        use crate::ui::SelectedTarget;
        use sh_sim::work_supplies::PickupTarget;
        self.activate_tool(mode, crate::ui::ToolMode::Select);
        actions.focus_pos = Some(cell.as_vec3() + glam::Vec3::splat(0.5));
        actions.select_target = Some(match target {
            PickupTarget::Ground(id) => SelectedTarget::DroppedItem(id),
            PickupTarget::Container(id) => SelectedTarget::Furniture(id),
        });
        actions.clicked_ui = true;
        actions.sfx.push(SfxKind::WorkshopHighlight);
    }

    //仅从建造或转职直达指定配方时清空搜索并定位配方页。
    pub(crate) fn open_workshop(&mut self, job: JobId, recipe: Option<String>) {
        while !self.workshop_history.is_empty() { self.back_to_recipe(); }
        self.show_workshop_panel = true;
        self.workshop_job = job;
        if recipe.is_some() {
            let page = self.workshop_pages.entry(job).or_default();
            page.search.clear();
            page.tab = 0;
            page.select_recipe(recipe);
            page.focus_recipe = true;
        }
    }
}

impl WorkshopPage {
    //关窗和更换工坊时结束拖动，避免重开时继续操作旧订单。
    pub(crate) fn cancel_sorting(&mut self) {
        self.sorting = None;
    }

    //换配方时重置数量，点回已有订单时再按订单回填。
    fn select_recipe(&mut self, recipe: Option<String>) {
        self.selected_recipe = recipe;
        self.source_order = None;
        self.preview = None;
        self.focus_recipe = false;
        self.make_quantity = 1;
        self.maintain_quantity = 1;
        self.queue_anyway = false;
        self.maintain = false;
    }
}

//职业能否制作由配方表决定。木匠、扩展工匠和模组赋予制作能力的本体职业共用木匠图集。
fn workshop_art(job: JobId) -> (&'static str, &'static str) {
    match job {
        JobId::Mason => ("mason", "chisel"),
        JobId::Potter => ("potter", "knife"),
        JobId::Blacksmith => ("blacksmith", "hammer"),
        JobId::Weaver => ("weaver", "needles"),
        JobId::Cook => ("cook", "spoon"),
        JobId::Engineer => ("engineer", "wrench"),
        JobId::Herbalist => ("herbalist", "saw"),
        JobId::Geomancer => ("geomancer", "talisman"),
        _ => ("carpenter", "saw"),
    }
}

//与交货清单共用工坊宽度，ACE 的分组订单需要额外空间。
pub(crate) fn workshop_width(split: bool) -> f32 {
    if split { 1334.0 } else { 1258.0 }
}

//按职业图集的坐标绘制完整工作台，小窗口等比收缩。
pub fn draw_original_workshop_window(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    state: &mut UiState,
    owner: u8,
    selected: Option<crate::ui::SelectedTarget>,
    settings: &crate::settings::GameSettings,
    mode: &mut crate::ui::ToolMode,
    actions: &mut UiActions,
) {
    let visible = state.show_workshop_panel;
    let slide = ctx.animate_bool_with_time_and_easing(
        egui::Id::new("workshop_slide"), visible, if visible { 0.35 } else { 0.25 }, egui::emath::easing::bounce_out,
    );
    if slide <= 0.0 {
        if !visible {
            while !state.workshop_history.is_empty() { state.back_to_recipe(); }
            for page in state.workshop_pages.values_mut() { page.preview = None; }
        }
        return;
    }
    let job = state.workshop_job;
    use crate::ui_mods::panels;
    let panel = &assets.ui.panels["stonehearth:ui:workshop"];
    let subject = job.alias(&world.resources);
    if visible && let Some(open) = panels::takeover(ctx, tex, assets, world, &panel.id, job.index() as u32, subject, actions) {
        state.show_workshop_panel = open;
        return;
    }
    if panel.replaced { return; }
    let (directory, tool) = workshop_art(job);
    let atlas_path = format!("stonehearth/jobs/{directory}/skin/skin.png");
    let atlas = tex.get_or_load_icon(ctx, assets, &atlas_path);
    let tool_path = format!("stonehearth/jobs/{directory}/skin/{tool}.png");
    let mut open = true;
    let mut follow = None;
    let mut back = false;
    let mut switch = None;
    let height = match job {
        JobId::Blacksmith | JobId::Geomancer => 925.0,
        JobId::Mason | JobId::Potter => 915.0,
        _ => 900.0,
    };
    let split = world.ace_enabled();
    let size = egui::vec2(workshop_width(split), height);
    let delivery = state.active_quest_id.is_some_and(|id| world.campaigns.active_quests.iter().any(|q| {
        q.id == id && q.owner == owner && matches!(q.objective,
            sh_sim::QuestObjective::Deliver { .. } | sh_sim::QuestObjective::TownUpgradeTrial { .. })
    }));
    let position = if delivery {
        WindowPosition::LeftOf(crate::ui_quest_dialogs::DELIVERY_SIZE.x)
    } else { WindowPosition::Fixed(egui::Pos2::ZERO) };
    fitted_area(
        ctx,
        "stonehearth_team_workshop",
        size,
        position,
        |ui, r| {
            if !visible { ui.disable(); }
            let r = r.translate(egui::vec2(0.0, (slide - 1.0) * 1000.0));
            let at = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(r.min + egui::vec2(x, y), egui::vec2(w, h));
            if let Some(atlas) = &atlas {
                ui.painter().image(
                    atlas.id(),
                    at(0.0, 0.0, 1200.0, 900.0),
                    Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 0.90)),
                    Color32::WHITE,
                );
            }
            let title_rect = at(82.0, 38.0, 854.0, 62.0);
            skin::fitted_caption(
                ui,
                title_rect,
                Align2::LEFT_CENTER,
                &label("workshop_title").replace("[str(job_name)]", world.job_display_name(owner, job)),
                32.0,
                16.0,
                Color32::WHITE,
            );
            let tutorial = crate::ui_tutorial::step(world);
            let teaching = tutorial == sh_sim::tutorial::IntroTutorial::CraftBench;
            let bench_queued = teaching && crate::ui_tutorial::bench_queued(world);
            let teach_bench = teaching && job == JobId::Carpenter;
            let page = state.workshop_pages.entry(job).or_default();
            let close = at(946.0, 52.0, 44.0, 44.0);
            if crate::ui_shell_kit::sh_close_button(ui, tex, close) {
                open = false;
            }
            let queue = &world.workshops[job.index()];
            let orders: Vec<_> = queue.visible_orders(owner).collect();
            let source = page.refresh_source(&orders);
            let focus_order = page.focus_recipe && source.is_some();
            let groups = split.then(|| groups::split(&orders));
            if focus_order && let Some(order) = source { page.list_maintain = order.mode.is_maintain(); }
            if page.focus_recipe && visible { ui.ctx().move_to_top(ui.layer_id()); }
            let count = orders.len();
            if !visible || page.sorting.as_ref().is_some_and(|s| !s.valid(ui, &orders)) {
                page.cancel_sorting();
            }
            let tab_y = match job {
                JobId::Engineer => 831.0,
                JobId::Mason | JobId::Potter => 869.0,
                JobId::Blacksmith | JobId::Geomancer => 879.0,
                _ => 845.0,
            };
            skin::region(ui, at(48.0, tab_y, if state.workshop_history.is_empty() { 683.0 } else { 425.0 }, 46.0), |ui| {
                switch = tabs(ui, tex, assets, world, job, page, actions, teach_bench && !bench_queued, count);
            });
            if !state.workshop_history.is_empty() {
                skin::region(ui, at(482.0, tab_y, 240.0, 46.0), |ui| {
                    let btn = skin_tab(ui, tex, assets, lang::tr("ui.workshop.return_parent_recipe"), egui::vec2(240.0, 46.0), false);
                    hover_sound(&btn, actions);
                    back = btn.clicked();
                });
            }
            if let Some((_, tab)) = panels::tabs(panel, subject, 2).find(|(id, w)| *id == page.tab && w.native.is_none()) {
                let list = at(49.0, 136.0, 1100.0, 650.0);
                skin::well(ui, tex, assets, list);
                skin::region(ui, list.shrink(12.0), |ui| {
                    panels::content(ui, tex, assets, world, panel, Some(tab), job.index() as u32, subject, actions);
                });
                return;
            }
            let (staff, level) = world.job_staff_stats(owner, job);
            let (stock, placement) = world.workshop_panel_stock(owner);
            use crate::ui::SelectedTarget;
            let station = if world.ace_enabled() && settings.show_selected_workshop_crafting {
                match selected {
                    Some(SelectedTarget::Furniture(id)) => world.furniture.iter()
                        .find(|f| f.id == id && f.built && f.owner == owner && workbench_job_for_uri(world, &f.uri).is_some())
                        .map(|f| Some(f.uri.as_str())),
                    Some(SelectedTarget::Citizen(id)) if world.citizens.by_id(id).is_some_and(|c| c.owner == owner && c.job == job) => Some(None),
                    _ => None,
                }
            } else { None };
            let view = RecipeView {
                station_id: match selected { Some(SelectedTarget::Furniture(id)) if station.is_some() => Some(id), _ => None },
                station, search: if world.ace_enabled() { settings.recipe_search } else { [true, false, true] },
                world, owner, job, staff, level, stock: stock.including_transit(world), sources: &stock, placement: &placement,
                full: count >= world.resources.workshop_rules().max_orders,
            };
            //缺料、缺工匠或通路阻塞时保留工单诊断，不催促玩家关窗等待。
            if visible && matches!(tutorial, sh_sim::tutorial::IntroTutorial::ExplainPlacement | sh_sim::tutorial::IntroTutorial::PlaceBench) {
                crate::ui_tutorial::highlight(ui, close, lang::tr("ui.workshop.close_workshop"), lang::tr("ui.workshop.desk_ready_we_set_up"), 80.0);
            } else if visible && teach_bench && bench_queued && !crate::ui_tutorial::bench_paused(world) {
                let blocked = world.tutorial_bench_order().is_some_and(|o| {
                    o.paused || world.workshop_recipe(owner, job, &o.recipe_id).is_some_and(|r| world.order_status(o, r, &stock).1)
                });
                if !blocked {
                    crate::ui_tutorial::highlight(ui, close, lang::tr("ui.workshop.close_workshop"), lang::tr("ui.workshop.when_desk_arrives_we_set"), 80.0);
                }
            }
            if queue.paused(owner) || count > 0 {
                let sign = at(1025.0, 0.0, 175.0, 128.0);
                controls::sign(ui, tex, assets, sign, job, queue.paused(owner), actions);
                if teach_bench && crate::ui_tutorial::bench_paused(world) {
                    crate::ui_tutorial::highlight(ui, sign, lang::tr("ui.workshop.click_resume_creation_card"), lang::tr("ui.workshop.workstation_lined_up_carpenter_will"), 80.0);
                }
            }
            if page.tab == 1 {
                let mut list = at(49.0, 136.0, 1100.0, 650.0);
                let rows = if let Some(groups) = &groups {
                    groups::tabs(ui, tex, assets, &mut list, groups, page, actions);
                    &groups[page.list_maintain as usize]
                } else { &orders };
                ui.painter().rect_filled(list, 0.0, Color32::from_black_alpha(128));
                ui.painter().rect_stroke(list, 0.0, (2.0, Color32::BLACK), egui::StrokeKind::Inside);
                skin::region(ui, list.shrink(2.0), |ui| {
                    orders::order_list(ui, tex, assets, &view, rows, page, actions);
                });
            } else {
                if matches!(job, JobId::Weaver | JobId::Cook) {
                    let blanket = format!("stonehearth/jobs/{directory}/skin/{directory}Blanket.png");
                    skin::picture(ui, tex, assets, &blanket, at(740.0, 109.0, 431.0, 795.0));
                }
                let shift = if job == JobId::Geomancer { 7.0 } else { 0.0 };
                let mut search_changed = false;
                skin::region(ui, at(47.0 + shift, 140.0, 693.0, 50.0), |ui| {
                    search_changed = recipes::draw_search(ui, tex, page);
                });
                let recipes = recipes::matching(&view, page);
                if teach_bench && !bench_queued && !page.search.is_empty()
                    && !recipes.iter().any(|rec| world.tutorial_bench_recipe(rec)) {
                    crate::ui_tutorial::highlight(ui, at(45.0, 139.0, 689.0, 50.0), lang::tr("ui.workshop.empty_recipe_search_box"), lang::tr("ui.workshop.found_carpenter_workstations_workstations_facili"), 80.0);
                }
                let list = at(45.0 + shift, 201.0, 685.0, 500.0);
                ui.painter().rect_filled(list, 0.0, Color32::from_black_alpha(128));
                ui.painter().rect_stroke(list, 0.0, (2.0, Color32::BLACK), egui::StrokeKind::Inside);
                ui.painter().rect_filled(Rect::from_min_size(list.min, egui::vec2(list.width(), 5.0)), 0.0, Color32::BLACK);
                let inner = Rect::from_min_max(list.min + egui::vec2(14.0, 17.0), list.max - egui::vec2(14.0, 14.0));
                skin::region(ui, inner, |ui| {
                    let mut grid = egui::ScrollArea::vertical().id_salt(("recipes", job)).auto_shrink([false, false]);
                    if search_changed { grid = grid.vertical_scroll_offset(0.0); }
                    grid.show(ui, |ui| {
                        recipes::grid(ui, tex, assets, &atlas_path, &recipes, &view, page, actions)
                    });
                });
                if let Some(recipe) = page
                    .selected_recipe
                    .as_deref()
                    .and_then(|id| world.workshop_recipe(owner, job, id))
                {
                    let bench = view.requirements(ui, tex, assets, at(49.0 + shift, 716.0, 685.0, 82.0), recipe);
                    //备料计划独占原配方区域，底部数量框和工具按钮不能透过面板接收点击。
                    if page.preview.is_some() {
                        let preview = plan::preview(ui, at(744.0, 136.0, 410.0, 736.0), &view, page, actions);
                        follow = bench.or(preview);
                    } else {
                        let ingredient = paper::draw(ui, tex, assets, at(750.0, 136.0, 400.0, 555.0), &view,
                            recipe, page, source.filter(|o| Some(o.id) == page.source_order), actions);
                        let product = outputs::placement(ui, tex, assets, at(49.0 + shift, 800.0, 685.0, 29.0),
                            &view, recipe, actions);
                        follow = bench.or(ingredient).or(product);
                        controls::options(ui, tex, assets, at(744.0, 714.0, 410.0, 70.0), &tool_path,
                            &view, recipe, page, actions, teach_bench && !bench_queued);
                        plan::open(ui, at(758.0, 841.0, 202.0, 38.0), &view, recipe, page, actions);
                        preferences::draw(ui, at(966.0, 841.0, 170.0, 38.0), &view, recipe, actions);
                    }
                }
            }
            let strip = at(1188.0, 136.0, 70.0, 620.0);
            if let Some(groups) = &groups {
                groups::columns(ui, tex, assets, strip, &view, groups, page, focus_order, actions);
            } else {
                orders::sidebar(ui, tex, assets, strip, &view, &orders, page, focus_order, actions);
            }
        },
    );
    if !open {
        state.show_workshop_panel = false;
    } else if let Some(next) = switch {
        state.open_workshop(next, None);
        actions.sfx.push(SfxKind::WorkshopHighlight);
        actions.clicked_ui = true;
    } else if back {
        state.back_to_recipe();
        actions.sfx.push(SfxKind::WorkshopHighlight);
    } else if let Some(target) = follow {
        match target {
            RequirementLink::Craft(recipe) => {
                state.follow_requirement(recipe);
                actions.sfx.push(SfxKind::WorkshopHighlight);
            }
            RequirementLink::Product(id, quality) => {
                state.activate_tool(mode, crate::ui::ToolMode::Select);
                actions.place_stored_item = Some((id, sh_sim::installation::StockSelection::Quality(quality)));
                actions.clicked_ui = true;
            }
            RequirementLink::Place(id) => {
                state.activate_tool(mode, crate::ui::ToolMode::Select);
                state.show_furniture_panel = true;
                state.furniture_search.clear();
                crate::ui_build::filter_workbenches(ctx, id);
                actions.submenu_select = true;
                actions.clicked_ui = true;
            }
            RequirementLink::Ingredient(source) => state.focus_ingredient(world, source, mode, actions),
            RequirementLink::Worker(id) => {
                state.activate_tool(mode, crate::ui::ToolMode::Select);
                actions.focus_citizen(world, id);
                actions.clicked_ui = true;
            }
            RequirementLink::Pickup(cell, target) => state.focus_pickup(cell, target, mode, actions),
        }
    }
}

//读取工作台实体标明的职业，扩展工位与基础工位共用同一入口。
pub fn workbench_job_for_uri(world: &GameWorld, uri: &str) -> Option<JobId> {
    let id = world.resources.find(uri)?;
    let spec = world.resources.get(id).meta.furniture.as_ref()?;
    let Some(workshop) = &spec.workshop else { return world.filling_job(uri) };
    let alias = workshop.job_alias.as_str();
    JobId::by_alias(&world.resources, alias).filter(|j| j.is_crafter(&world.resources))
}

//工匠切换与配方、订单共用底栏，给扩展标签和返回配方留出空间。
fn tabs(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, job: JobId,
        state: &mut WorkshopPage, actions: &mut UiActions, teaching: bool, count: usize) -> Option<JobId> {
    use crate::ui_mods::panels;
    let panel = &assets.ui.panels["stonehearth:ui:workshop"];
    let tabs = panels::tabs(panel, job.alias(&world.resources), 2);
    let (first, _) = tabs.clone().next()?;
    if !tabs.clone().any(|(id, _)| state.tab == id) { state.tab = first; }
    let mut switch = None;
    ui.horizontal(|ui| {
        let gap = ui.spacing().item_spacing.x;
        let width = ((ui.available_width() + gap) / (tabs.clone().count() + 1) as f32 - gap).clamp(1.0, 182.0);
        let labels = [label("recipe_tab"), format!("{} ({count})", label("orders_tab"))];
        for (id, w) in tabs {
            let name = if w.title.is_empty() { labels[id as usize].as_str() } else { lang::label(&w.title) };
            let title = if w.icon.is_empty() { name } else { "" };
            let response = skin_tab(ui, tex, assets, title, egui::vec2(width, 46.0), id == state.tab).on_hover_text(name);
            panels::tab_icon(ui, tex, assets, response.rect, w);
            hover_sound(&response, actions);
            if teaching && id == 0 && state.tab != 0 {
                crate::ui_tutorial::highlight(ui, response.rect, lang::tr("ui.workshop.cutback_recipe_page"), lang::tr("ui.workshop.here_choose_what_want_make"), -250.0);
            }
            if response.clicked() {
                panels::click(assets, world, panel, w, job.index() as u32, actions);
                if state.tab != id {
                    state.tab = id;
                    state.preview = None;
                    state.cancel_sorting();
                    actions.sfx.push(SfxKind::WorkshopHighlight);
                }
            }
        }
        let id = ui.id().with("workshop_switch");
        let button = skin_tab(ui, tex, assets, lang::tr("ui.workshop.switch_crafter"),
            egui::vec2(width, 46.0), ui.memory(|m| m.is_popup_open(id)));
        hover_sound(&button, actions);
        if button.clicked() { ui.memory_mut(|m| m.toggle_popup(id)); }
        egui::popup_above_or_below_widget(ui, id, &button, egui::AboveOrBelow::Above,
            egui::PopupCloseBehavior::CloseOnClick, |ui| {
                egui::ScrollArea::vertical().max_height((ui.ctx().screen_rect().height() * 0.6).min(460.0)).show(ui, |ui| {
                    for next in JobId::crafters(&world.resources) {
                        if world.job_staff_stats(world.viewer, next).0 == 0 { continue; }
                        let name = world.job_display_name(world.viewer, next);
                        let row = skin_tab(ui, tex, assets, name, egui::vec2(200.0, 38.0), next == job);
                        hover_sound(&row, actions);
                        if row.clicked() && next != job { switch = Some(next); }
                    }
                });
            });
    });
    switch
}
