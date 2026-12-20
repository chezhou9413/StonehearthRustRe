use sh_assets::i18n as lang;
use super::*;
use sh_sim::{ConstructionSite, SiteRestock};

//按当前或合并范围预览可追加工单、已抵扣数量与无法下单明细。
fn preview(ui: &mut egui::Ui, world: &GameWorld, plan: &SiteRestock, merge: bool) {
    let (mut manual_items, mut full_items, mut full_total) = (0usize, 0usize, 0u32);
    for gap in &plan.shortfalls {
        if gap.full.is_some() {
            full_items += 1;
            full_total += gap.count;
        } else {
            manual_items += 1;
        }
    }
    //七行内同时显示能下单、需自备和队列已满的物品，余下空间留给未显示项最多的组。
    let counts = [plan.orders.len(), manual_items, full_items];
    let mut limits = counts.map(|n| usize::from(n > 0));
    for _ in limits.into_iter().sum::<usize>()..7 {
        let Some(best) = (0..3).rev().filter(|&i| limits[i] < counts[i]).max_by_key(|&i| counts[i] - limits[i]) else {
            break;
        };
        limits[best] += 1;
    }
    let [order_cap, manual_cap, full_cap] = limits;

    if plan.orders.is_empty() {
        if merge {
            ui.strong(lang::trf("ui.build_designer.merge_site_additional_work_orders", &[format_args!("{}", plan.sites)]));
        } else {
            ui.strong(lang::tr("ui.build_designer.quantities_currently_available_site"));
        }
    } else {
        let title = if merge {
            lang::trf("ui.build_designer.merge_gap_site_additional_sheet", &[format_args!("{}", plan.sites), format_args!("{}", plan.orders.len())])
        } else {
            lang::trf("ui.build_designer.add_shortfall_site_sheet", &[format_args!("{}", plan.orders.len())])
        };
        ui.strong(title);
        for order in plan.orders.iter().take(order_cap) {
            let name = &world.resources.get(order.item).display_name;
            ui.label(lang::trf("ui.build_designer.batch", &[format_args!("{}", order.job.localized_label()),
                format_args!("{name}"),
                format_args!("{}", order.batches)]));
        }
        if plan.orders.len() > order_cap {
            ui.label(lang::trf("ui.build_designer.s_more_item", &[format_args!("{}", plan.orders.len() - order_cap)]));
        }
    }
    if plan.incoming > 0 {
        ui.label(lang::trf("ui.build_designer.quantities_ongoing_maintenance_batches_expected", &[format_args!("{}", plan.incoming)]));
    }
    if plan.moving > 0 {
        ui.label(lang::trf("ui.build_designer.finished_surface_goods_transit_spares", &[format_args!("{}", plan.moving)]));
    }
    if plan.manual + plan.paused > 0 {
        if plan.manual > 0 { ui.label(lang::trf("ui.build_designer.s_more_material_needs_self", &[format_args!("{}", plan.manual)])); }
        if plan.paused > 0 { ui.label(lang::trf("ui.build_designer.we_ll_have_return_corresponding", &[format_args!("{}", plan.paused)])); }
        for gap in plan.shortfalls.iter().filter(|gap| gap.full.is_none()).take(manual_cap) {
            if let Some(job) = gap.paused {
                ui.label(lang::trf("ui.build_designer.workshop_suspended_items", &[format_args!("{}", job.localized_label()),
                    format_args!("{}", gap.name),
                    format_args!("{}", gap.count)]));
            } else {
                ui.label(lang::trf("ui.build_designer.items_3", &[format_args!("{}", gap.name), format_args!("{}", gap.count)]));
            }
        }
        if manual_items > manual_cap {
            ui.label(lang::trf("ui.build_designer.s_more_item", &[format_args!("{}", manual_items - manual_cap)]));
        }
    }
    if full_items > 0 {
        ui.colored_label(Color32::LIGHT_RED, lang::trf("ui.build_designer.workshop_s_full_s_still", &[format_args!("{}", full_total)]));
        for (job, gap) in plan.shortfalls.iter()
            .filter_map(|gap| gap.full.as_ref().map(|job| (job, gap)))
            .take(full_cap)
        {
            ui.label(lang::trf("ui.build_designer.items_2", &[format_args!("{}", job.localized_label()),
                format_args!("{}", gap.name),
                format_args!("{}", gap.count)]));
        }
        if full_items > full_cap {
            ui.label(lang::trf("ui.build_designer.s_more_item", &[format_args!("{}", full_items - full_cap)]));
        }
    }
    ui.weak(if merge { lang::tr("ui.build_designer.untie_shift_replace_current_site") } else { lang::tr("ui.build_designer.press_shift_merge_city_s") });
    ui.weak(lang::tr("ui.build_designer.retain_current_site_time_consolidation"));
    ui.weak(lang::tr("ui.build_designer.finished_product_distributed_according_actual"));
    ui.weak(lang::tr("ui.build_designer.common_supplies_city_maintenance_inventory"));
}

//选中栏、造价行与补单按钮共享半秒内的预览，点击时重新清点。
pub(super) fn quote(ctx: &egui::Context, world: &GameWorld, site: &ConstructionSite, merge: bool, clicked: bool)
    -> std::sync::Arc<SiteRestock> {
    let key = site_cost_id(site.owner, site.id).with(("restock", world.world_seed, merge));
    let now = ctx.input(|i| i.time);
    if !clicked && let Some((at, tick, rev, plan)) = ctx.data(|d| d.get_temp::<(f64, u64, u64, std::sync::Arc<SiteRestock>)>(key))
        && rev == world.rev_world_state && world.tick_count >= tick && (0.0..0.5).contains(&(now - at)) {
        return plan;
    }
    let plan = std::sync::Arc::new(if merge { world.town_restock(site) } else { world.site_restock(site) });
    ctx.data_mut(|d| d.insert_temp(key, (now, world.tick_count, world.rev_world_state, plan.clone())));
    plan
}

//完整备料先打开清单供玩家核对，快捷补单仍可直接追加成品单。
pub(super) fn supply(ui: &mut egui::Ui, rect: Rect, world: &GameWorld, site: &ConstructionSite,
    state: &mut UiState, actions: &mut UiActions) {
    skin::region(ui, rect, |ui| {
        let response = paper_btn(ui, lang::tr("ui.build_designer.material"), false, rect.size());
        if response.on_hover_text(lang::tr("ui.build_designer.switch_city_s_construction_site")).clicked() {
            let request = sh_sim::CraftRequest::Build { site_id: site.id, town: ui.input(|i| i.modifiers.shift) };
            let preview = crate::ui_workshop::plan::Preview::new(world, site.owner, request);
            state.build_confirmation = Some(BuildConfirmation::Supply(Box::new(preview)));
            actions.clicked_ui = true;
            actions.sfx.push(crate::audio::SfxKind::BuildButton);
        }
    });
}

//仅在悬停或点击时清点缺口，按住 Shift 切换全城合并补单。点击后由房主按实时库存结算。
pub(super) fn draw(ui: &mut egui::Ui, rect: Rect, world: &GameWorld, site: &ConstructionSite,
    state: &mut UiState, actions: &mut UiActions) {
    let key = site_cost_id(site.owner, site.id).with("restock");
    let merge = ui.input(|i| i.modifiers.shift);
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(key).max_rect(rect));
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    if let Some(id) = state.custom_build.pending_restock {
        let tip = if id == site.id { lang::tr("ui.build_designer.waiting_owner_confirm_results_current") } else { lang::tr("ui.build_designer.waiting_completion_another_site") };
        child.add_enabled_ui(false, |ui| paper_btn(ui, lang::tr("ui.build_designer.confirmed"), false, rect.size())).inner.on_disabled_hover_text(tip);
        return;
    }
    let label = if merge { lang::tr("ui.build_designer.consolidated_filling") } else { lang::tr("ui.build_designer.shortware_bills") };
    let response = paper_btn(&mut child, label, false, rect.size());
    let clicked = response.clicked();
    if !clicked && !response.hovered() { return; }
    let now = ui.input(|i| i.time);
    let plan = quote(ui.ctx(), world, site, merge, clicked);
    response.on_hover_ui(|ui| preview(ui, world, &plan, merge));
    if !clicked { return; }
    actions.clicked_ui = true;
    if !plan.orders.is_empty() {
        let op = if merge { 3 } else { 2 };
        actions.player_commands.push(PlayerCommand::BuildingControl { site_id: site.id, op });
        actions.sfx.push(crate::audio::SfxKind::BuildButton);
        return;
    }
    let message = if !plan.full.is_empty() {
        lang::tr("ui.build_designer.workshop_s_full_please_clear")
    } else if plan.paused > 0 { lang::tr("ui.build_designer.please_resume_work_suspended_unexpected") }
    else if plan.manual > 0 { lang::tr("ui.build_designer.rest_missing_material_needs_collected") }
    else if plan.incoming > 0 { lang::tr("ui.build_designer.worksheets_available_preparation_inspection_taki") }
    else if plan.moving > 0 { lang::tr("ui.build_designer.gaps_goods_delivered_were_covered") }
    else { lang::tr("ui.build_designer.currently_need_fill") };
    state.custom_build.notice = None;
    state.custom_build.restock_notice = Some((site.id, now + 3.0, message.to_owned()));
}
