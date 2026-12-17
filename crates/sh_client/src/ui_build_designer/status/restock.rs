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
            ui.strong(format!("合并 {} 座工地，暂无可追加的工单", plan.sites));
        } else {
            ui.strong("当前工地暂无可追加的定量工单");
        }
    } else {
        let title = if merge {
            format!("合并 {} 座工地缺口，追加 {} 张工单", plan.sites, plan.orders.len())
        } else {
            format!("按这座工地的缺口追加 {} 张工单", plan.orders.len())
        };
        ui.strong(title);
        for order in plan.orders.iter().take(order_cap) {
            let name = &world.resources.get(order.item).display_name;
            ui.label(format!("{} · {name} × {} 批", order.job.localized_label(), order.batches));
        }
        if plan.orders.len() > order_cap {
            ui.label(format!("另有 {} 项", plan.orders.len() - order_cap));
        }
    }
    if plan.incoming > 0 {
        ui.label(format!("定量单和已开工的维持批次预计可抵 {} 件", plan.incoming));
    }
    if plan.moving > 0 {
        ui.label(format!("台面成品、在途物资和余料已抵扣 {} 件", plan.moving));
    }
    if plan.manual + plan.paused > 0 {
        if plan.manual > 0 { ui.label(format!("另有 {} 件需自行采集、解锁配方或准备指定品质", plan.manual)); }
        if plan.paused > 0 { ui.label(format!("{} 件需恢复相应工坊后再补单", plan.paused)); }
        for gap in plan.shortfalls.iter().filter(|gap| gap.full.is_none()).take(manual_cap) {
            if let Some(job) = gap.paused {
                ui.label(format!("{}工坊已暂停 · {} × {} 件", job.localized_label(), gap.name, gap.count));
            } else {
                ui.label(format!("{} × {} 件", gap.name, gap.count));
            }
        }
        if manual_items > manual_cap {
            ui.label(format!("另有 {} 项", manual_items - manual_cap));
        }
    }
    if full_items > 0 {
        ui.colored_label(Color32::LIGHT_RED, format!("工坊队列已满，仍有 {} 件无法加入", full_total));
        for (job, gap) in plan.shortfalls.iter()
            .filter_map(|gap| gap.full.as_ref().map(|job| (job, gap)))
            .take(full_cap)
        {
            ui.label(format!("{} · {} × {} 件", job.localized_label(), gap.name, gap.count));
        }
        if full_items > full_cap {
            ui.label(format!("另有 {} 项", full_items - full_cap));
        }
    }
    ui.weak(if merge { "松开 Shift 只补当前工地。" } else { "按住 Shift 合并本城在建工地的需求。" });
    ui.weak("合并时保留当前工地，跳过其他暂停的工程、草图、免费建造和拆除。");
    ui.weak("成品按实际品质分配，未完成的工单只抵扣不限品质的需求。");
    ui.weak("全城共用物资。维持库存目标不计入预计产量。");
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
        let response = paper_btn(ui, "备料", false, rect.size());
        if response.on_hover_text("查看建材、家具和加工原料，追查已有工单的缺口。可切换至本城在建工地。").clicked() {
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
        let tip = if id == site.id { "等待房主确认当前工地的排单结果" } else { "正在等待另一座工地的补单结果" };
        child.add_enabled_ui(false, |ui| paper_btn(ui, "待确认", false, rect.size())).inner.on_disabled_hover_text(tip);
        return;
    }
    let label = if merge { "合并补单" } else { "缺料补单" };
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
        "工坊队列已满，请腾出工单位"
    } else if plan.paused > 0 { "请先恢复缺料明细中已暂停的工坊" }
    else if plan.manual > 0 { "剩余缺料需采集、解锁配方或准备指定品质" }
    else if plan.incoming > 0 { "已计入预计产量，可用“备料”检查已有工单" }
    else if plan.moving > 0 { "待交付物资已覆盖缺口" }
    else { "当前无需补单" };
    state.custom_build.notice = None;
    state.custom_build.restock_notice = Some((site.id, now + 3.0, message.to_owned()));
}
