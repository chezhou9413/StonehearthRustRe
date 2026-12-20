use sh_assets::i18n as lang;
use super::*;
use sh_sim::ConstructionSite;

//选中框与开局引导共用工地的缺料和分工摘要。
#[derive(Clone)]
pub(crate) struct SiteBill {
    id: u32,
    owner: u8,
    phase: ConstructionPhase,
    tick: u64,
    revision: u64,
    time: f64,
    pub(crate) staffing: Option<crew::WorkHelp>,
    pub(crate) gather: Option<BuildMaterial>,
    priority_activity: bool,
    first: Option<String>,
    arrival: Option<&'static str>,
    lines: String,
}

impl SiteBill {
    //切换工地或下单回执对应的世界状态到达时立即刷新，其余时间每半秒清点一次。
    pub(crate) fn selected(ctx: &Context, world: &GameWorld, site: &ConstructionSite) -> Self {
        let key = site_cost_id(site.owner, site.id).with(("building3_selected_bill", world.world_seed));
        let time = ctx.input(|input| input.time);
        if let Some(old) = ctx.data(|d| d.get_temp::<Self>(key))
            && (old.id, old.owner, old.phase) == (site.id, site.owner, site.phase)
            && old.revision == world.rev_world_state && old.tick <= world.tick_count && (0.0..0.5).contains(&(time - old.time)) {
            return old;
        }
        let mut gaps = Vec::new();
        let (stock, salvage) = world.building_material_stock(site.owner);
        let unpaid = world.site_materials(site).unpaid();
        let needs = world.resources.building_costs_after(&unpaid, &salvage);
        for mat in world.resources.building_materials() {
            let i = mat.slot();
            if needs[i] > stock[i] {
                let material = world.resources.building_resource(mat);
                let gather = material.auto_job.is_none().then_some(mat);
                gaps.push((material.name.to_string(), needs[i] - stock[i], Some(material.id), None, gather));
            }
        }
        let mut grouped = BTreeMap::new();
        if world.pending_fixtures(site, Some(&mut grouped)) > 0 {
            let inventory = world.fixture_supply(site.owner, Some(site.id));
            for (uri, amounts) in grouped {
                for i in [1, 2, 3, 4, 0] {
                    if amounts[i] == 0 { continue; }
                    let (item, quality, have, _) = costs::Costs::fixture_stock(
                        world, Some(&inventory), uri, &amounts, i, site.phase == ConstructionPhase::Designing,
                    );
                    if amounts[i] <= have { continue; }
                    let name = item.map_or(uri, |rid| world.resources.get(rid).display_name.as_str());
                    let grade = quality.map_or("", |q| q.label());
                    gaps.push((format!("{grade}{name}"), amounts[i] - have, item, quality, None));
                }
            }
        }
        //仅在可领库存不足时查到货预览，把尚未覆盖的缺口排在待交付物资之前。
        let plan = (!gaps.is_empty() && site.can_restock()).then(|| restock::quote(ctx, world, site, false, false));
        let mut missing = Vec::new();
        let mut waiting = Vec::new();
        let mut planned = false;
        let mut gather = None;
        for (name, count, item, grade, material) in gaps {
            let (moving, incoming) = plan.as_ref().zip(item).map_or((0, 0), |(p, id)| p.covered(id, grade));
            let extra = count.saturating_sub(moving + incoming);
            if extra > 0 {
                if missing.is_empty() { gather = material; }
                missing.push(format!("{name} ×{extra}"));
            }
            if moving > 0 { waiting.push(lang::trf("ui.build_designer.pending_delivery_2", &[format_args!("{name}"), format_args!("{moving}")])); }
            if incoming > 0 {
                planned = true;
                waiting.push(lang::trf("ui.build_designer.projection_work_orders", &[format_args!("{name}"), format_args!("{incoming}")]));
            }
        }
        let arrival = (missing.is_empty() && !waiting.is_empty()).then_some(if planned { lang::tr("ui.build_designer.other_organiser_2") } else { lang::tr("ui.build_designer.pending_delivery") });
        let primary = if missing.is_empty() { &waiting } else { &missing };
        let first = primary.first().map(|item| if primary.len() == 1 { item.clone() }
            else { lang::trf("ui.build_designer.wait_item", &[format_args!("{item}"), format_args!("{}", primary.len())]) });
        missing.extend(waiting);
        let mut lines = missing[..missing.len().min(6)].join("\n");
        if missing.len() > 6 { lines.push_str(&lang::trf("ui.build_designer.s_more_item_2", &[format_args!("{}", missing.len() - 6)])); }
        let staffing = crew::work_help(world, site);
        let priority_activity = site.phase == ConstructionPhase::Clearing
            || site.phase == ConstructionPhase::Paused || !site.unreachable_cells.is_empty();
        let bill = Self { id: site.id, owner: site.owner, phase: site.phase,
            tick: world.tick_count, revision: world.rev_world_state, time, staffing, gather, priority_activity, first, arrival, lines };
        ctx.data_mut(|d| d.insert_temp(key, bill.clone()));
        bill
    }

    //清障、暂停或断路时保留当前工序，建材缺口仍能从造价按钮查看。
    pub(crate) fn label<'a>(&'a self, activity: &'a str) -> &'a str {
        if self.priority_activity { activity } else { self.first.as_deref().unwrap_or(activity) }
    }

    //把尚缺的材料与已经在途的物资区分开，保留完整清单供悬停查看。
    pub(crate) fn supply_summary(&self) -> Option<(&str, &str, &str)> {
        Some((self.arrival.unwrap_or(lang::tr("ui.build_designer.missing_2")), self.first.as_deref()?, &self.lines))
    }

    //从引导卡或选中框进入同一座工地的造价抽屉，保留未提交的手绘草图。
    pub(crate) fn open(&self, ctx: &Context, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) {
        crate::ui_menu::activate(crate::ui_menu::Command::Panel(crate::ui::ManagementPanel::Build), state, tool, actions);
        actions.select_target = Some(crate::ui::SelectedTarget::Building(self.id));
        state.custom_build.open_drawer(BuildDrawer::Costs);
        let target = site_cost_id(self.owner, self.id);
        costs::CostFilterState::sync(ctx, target, false).set_only_missing(ctx, self.first.is_some());
        actions.sfx.push(BuildDrawer::Costs.sound());
        actions.clicked_ui = true;
    }

    //按工地编号绑定点击，使用原有的建造入口，保留手绘草图与撤销记录。
    pub(crate) fn draw(&self, ui: &mut egui::Ui, rect: Rect, activity: &str,
        state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) {
        let missing = self.first.is_some();
        let (title, color) = if let Some(status) = self.arrival { (status, Color32::from_rgb(149, 205, 225)) }
            else if missing { (lang::tr("ui.build_designer.check_missing_material"), Color32::from_rgb(255, 191, 92)) }
            else { (lang::tr("ui.build_designer.look_price"), Color32::from_rgb(149, 204, 92)) };
        let target = site_cost_id(self.owner, self.id);
        let response = ui.interact(rect, target.with("open"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let tag = Rect::from_center_size(egui::pos2(rect.left() + 29.0, rect.center().y), Vec2::new(58.0, 24.0));
        let fill = if response.hovered() { Color32::from_rgb(90, 74, 58) } else { Color32::from_black_alpha(105) };
        ui.painter().rect_filled(tag, 3.0, fill);
        skin::caption(ui, tag, Align2::CENTER_CENTER, title, 15.0, color);
        skin::fitted_caption(ui, rect.with_min_x(tag.right() + 6.0), Align2::LEFT_CENTER,
            self.label(activity), 15.0, 12.0, color);
        if response.on_hover_ui(|ui| {
            ui.label(activity);
            if missing {
                ui.colored_label(color, if self.arrival.is_some() { lang::tr("ui.build_designer.expected_completion_pending_delivery") } else { lang::tr("ui.build_designer.remaining_shortfalls_material_awaiting_delivery") });
                ui.label(&self.lines);
                ui.weak(lang::tr("ui.build_designer.click_see_missing_materials_correspondence"));
            } else {
                ui.weak(lang::tr("ui.build_designer.currently_stock_gap_click_see"));
            }
        }).clicked() {
            self.open(ui.ctx(), state, tool, actions);
        }
    }
}
