use sh_assets::i18n::{self as lang, ExpectText as _};
use sh_assets::vanilla::TaskGroupMask;
use super::pickup::Access;
use crate::crafting::{CraftOrder, CraftOrderMode, IngredientWait, ResolvedRecipe};
use crate::nav::FailureCooldowns;
use crate::building::PlacedFurniture;
use crate::scheduler::try_push_stand_cell;
use crate::{GameWorld, JobId};
use glam::{IVec3, Vec3};

//备料和实际占台都会阻止派发新批次，原订单仍可在原位交接。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum BenchLoad {
    Free,
    Expected,
    Busy,
}

//未指定设备的手工配方随后在空地上选择操作位。
pub(super) struct BenchChoice {
    pub id: Option<u32>,
    pub pos: Vec3,
    pub load: BenchLoad,
}

//保留操作区的方向分组。相邻两格都能站立时，放料前移动到这一侧的中点。
pub(crate) fn bench_goals(
    world: &GameWorld, f: &PlacedFurniture, standing: Option<IVec3>,
) -> (Vec<IVec3>, Option<Vec3>) {
    //没有专用操作区的模组设备也要从完整占地外缘作业，不能站进井身。
    let Some((spec, workshop)) = f.workshop_spec(&world.resources) else {
        return (world.installation_stands(f), None);
    };
    let work_cell = spec.work_cell_transform(f.yaw);
    let mut cells = Vec::with_capacity(workshop.stands.iter().map(Vec::len).sum());
    let mut center = None;
    for side in &workshop.stands {
        let start = cells.len();
        for &offset in side {
            let p = f.cell + work_cell(offset);
            try_push_stand_cell(&world.terrain, p.x, p.z, p.y, &mut cells);
        }
        let available = &cells[start..];
        if side.len() == 2 && let [a, b] = available && a.y == b.y
            && standing.is_some_and(|p| available.contains(&p))
        {
            center = Some((a.as_vec3() + b.as_vec3()) * 0.5 + Vec3::new(0.5, 0.0, 0.5));
        }
    }
    (cells, center)
}

//到站、放料、完工和收货均按同一组旋转后的操作位复核。
pub(super) fn order_goals(
    world: &GameWorld, order: &CraftOrder, bench: Vec3, cell: IVec3,
) -> (Vec<IVec3>, Option<Vec3>) {
    if let Some(id) = order.bench_id {
        let f = world.furniture.iter().find(|f| f.id == id).expect_text("sim.work_supplies.workspaces_have_checked_presence");
        bench_goals(world, f, Some(cell))
    } else {
        (super::placement::temporary_stands(world, bench.floor().as_ivec3()), None)
    }
}

//备料后优先回到计划工位，台面已有物品时只能使用原工位。
//同时返回“有没有连通但缺燃料的工位”，供界面区分缺燃料和真的走不到。
pub(super) fn workbench(
    world: &GameWorld, owner: u8, order: Option<&CraftOrder>, rec: &ResolvedRecipe, start: IVec3,
    plan: Option<&super::BenchPlan>, preferred: Option<Vec3>,
) -> (Option<BenchChoice>, bool) {
    let Some(req) = &rec.workshop_uri else {
        //备料前尚无台面，出发格旁能否站人不能决定整片区域能否手工制作。
        let cell = if let Some(batch) = order.filter(|o| o.on_bench()) {
            let Some(cell) = batch.supply_cell else { return (None, false); };
            if !super::placement::temporary_site(world, cell)
                || !world.topology.any_connected(start, &super::placement::temporary_stands(world, cell)) { return (None, false); }
            cell
        } else {
            if world.topology.region_of(start) == 0 { return (None, false); }
            start
        };
        let center = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        return (Some(BenchChoice { id: None, pos: center, load: BenchLoad::Free }), false);
    };
    let mut best = None;
    let mut dry_reachable = false;
    let mut rank = (BenchLoad::Busy, true, i32::MAX, u32::MAX);
    let fixed = order.filter(|o| o.requested_bench.is_some() || o.on_bench());
    for f in world.workshop_fixtures(owner, req) {
        if fixed.is_some_and(|o| o.station() != Some(f.id)) { continue; }
        if fixed.is_none_or(|o| o.products.is_empty()) && !f.has_fuel(&world.resources) {
            if !dry_reachable && world.topology.any_connected(start, &bench_goals(world, f, None).0) {
                dry_reachable = true;
            }
            continue;
        }
        //短时寻路冷却只挡新领料。带料工匠优先换台，仍连通却暂无空台时保留整批原料等候。
        let cooling = !fixed.is_some_and(CraftOrder::on_bench) && world.bench_cooling(f.id);
        if cooling && !(preferred.is_some() && order.is_some_and(CraftOrder::carrying_inputs)) { continue; }
        let load = if cooling || f.reserved_by.is_some() {
            BenchLoad::Busy
        } else if let Some(plan) = plan.filter(|_| fixed.is_none()) {
            plan.load(f)
        } else if let Some(other) = world.bench_claim(f.id, order.map(|o| o.id)) {
            //无人负责的半成品需先接手，不能让已领料的工匠原地等候。
            if other.assigned_to.is_none() { continue; }
            BenchLoad::Busy
        } else { BenchLoad::Free };
        let score = (load, preferred.is_some_and(|pos| pos != f.pos), (f.cell - start).length_squared(), f.id);
        if score >= rank { continue; }
        let (goals, _) = bench_goals(world, f, None);
        if world.topology.any_connected(start, &goals) {
            best = Some(BenchChoice { id: Some(f.id), pos: f.pos, load });
            rank = score;
        }
    }
    (best, dry_reachable)
}

impl GameWorld {
    //工匠真正站定开工才启动设备，备料和赶路时保留台面状态。
    pub fn craft_time(&self, order: &CraftOrder) -> Option<f32> {
        let worker = order.assigned_to?;
        let c = self.citizens.by_id(worker)?;
        match c.task {
            crate::CitizenTask::CraftWork { order_id, elapsed, .. }
                if order_id == order.id && elapsed > 0.0 && c.path.is_empty() => Some(c.anim_time),
            _ => None,
        }
    }

    //工位上的材料与工作进度供模型、声音和特效共用。
    pub fn bench_order(&self, id: u32) -> Option<&CraftOrder> {
        self.workshops.iter().flat_map(|q| &q.orders)
            .find(|o| o.bench_id == Some(id) && o.on_bench())
    }

    //指定设备的订单从下单时独占工位，其余订单从备齐原料后开始独占。
    pub(crate) fn bench_claim(&self, id: u32, current: Option<u32>) -> Option<&CraftOrder> {
        self.workshops.iter().flat_map(|q| &q.orders).find(|o|
            o.station() == Some(id) && Some(o.id) != current)
    }

    //检查本城能否接手原工位。成品可以由低级工匠代收，未完成的配方仍需达到等级。
    pub(crate) fn craft_replacement(&self, job: JobId, order: &CraftOrder) -> bool {
        let Some(rec) = self.workshop_recipe(order.owner, job, &order.recipe_id) else { return false; };
        self.citizens.iter().enumerate().any(|(i, c)| {
            c.owner == order.owner && c.job == job && rec.accepts_worker(self, c)
                && (!order.products.is_empty() || c.job_level >= rec.min_level)
                && Some(c.id) != order.assigned_to && !c.is_incapacitated()
                //个人或全城暂停只是暂时停工，不剥夺日后接手的资格。
                && c.working_for.is_none() && !self.on_expedition(c)
                && self.job_work(c).groups.has(TaskGroupMask::CRAFTING)
                && self.departure_cell(i).is_some_and(|start|
                    workbench(self, c.owner, Some(order), rec, start, None, None).0.is_some())
        })
    }

    //人员变动后也检查已被用餐、休息或暂停打断的批次，退料时可能同时移除并行批次。
    pub(crate) fn release_unstaffed_batches(&mut self, owner: u8, job: JobId) {
        if !job.is_crafter(&self.resources) || !self.workshops[job.index()].orders.iter()
            .any(|o| o.owner == owner && o.assigned_to.is_none() && o.on_bench()) { return; }
        self.topology.ensure_fresh(&mut self.terrain);
        let orphaned: Vec<_> = self.workshops[job.index()].orders.iter()
            .filter(|o| o.owner == owner && o.assigned_to.is_none() && o.on_bench()
                && o.unattended_period().is_none() && !self.craft_replacement(job, o))
            .map(|o| o.id).collect();
        for id in orphaned {
            super::return_supplies(self, job, id);
        }
    }

    //队列只展示一条工单，悬停时分批列出各个工位的进度和阻塞原因。
    pub fn order_status(&self, order: &CraftOrder, rec: &ResolvedRecipe, stock: &super::WorkshopStock) -> (String, bool) {
        let queue = &self.workshops[rec.job.index()];
        let mut running = queue.family(order.id).filter(|o| o.assigned_to.is_some() || o.on_bench());
        let Some(first) = running.next() else {
            if queue.order_paused(order) { return (lang::tr("sim.work_supplies.list_suspended_will_continue_produced").into(), false); }
            return self.batch_status(order, rec, stock);
        };
        let prefix = if queue.order_paused(order) { lang::tr("sim.work_supplies.list_suspended_new_batch_being") } else { "" };
        let Some(second) = running.next() else {
            let (mut status, blocked) = self.batch_status(first, rec, stock);
            status.insert_str(0, prefix);
            return (status, blocked);
        };
        let mut names = Vec::new();
        let mut blocked = false;
        for batch in [first, second].into_iter().chain(running) {
            let (status, issue) = self.batch_status(batch, rec, stock);
            names.push(status);
            blocked |= issue;
        }
        (lang::trf("sim.work_supplies.handle_simultaneously_batch", &[format_args!("{prefix}"),
                    format_args!("{}", names.len()),
                    format_args!("{}", names.join("\n"))]), blocked)
    }

    //暂停、等待空闲工位和库存达标都无需显示警告。
    pub fn batch_status(&self, order: &CraftOrder, rec: &ResolvedRecipe, stock: &super::WorkshopStock) -> (String, bool) {
        if let Some((_, until)) = order.unattended_period() {
            if order.seasonal_pause() { return (lang::tr("sim.work_supplies.s_closed_during_season_s").into(), false); }
            let left = super::search::minutes_left(self, until);
            let time = if left >= 1440 { lang::trf("sim.work_supplies.days_hours", &[format_args!("{}", left / 1440), format_args!("{}", left / 60 % 24)]) }
                else if left >= 60 { lang::trf("sim.work_supplies.hours_min", &[format_args!("{}", left / 60), format_args!("{}", left % 60)]) }
                else { lang::trf("sim.work_supplies.min", &[format_args!("{left}")]) };
            let step = order.unattended_stage().unwrap();
            let total = rec.unattended_times.len();
            let next = if step < total { lang::tr("sim.work_supplies.then_we_ll_automatically_move") } else { lang::tr("sim.work_supplies.then_craftsmen_will_finish") };
            return (lang::trf("sim.work_supplies.workspaces_self_processed_paragraph_also", &[format_args!("{step}"), format_args!("{total}"), format_args!("{time}"), format_args!("{next}")]), false);
        }
        if order.has_expired_items(self.tick_count) {
            return (lang::tr("sim.work_supplies.items_workspace_have_expired_await").into(), true);
        }
        let owner = order.owner;
        let received = order.supplies.len();
        let needed: u32 = if self.waive_materials(owner, Some(order)) { 0 } else { rec.ingredients.iter().filter(|ing| !ing.currency).map(|ing| ing.amount).sum() };
        let paused = self.workshops[rec.job.index()].paused(owner) || !self.town(owner).work_enabled.job;
        if order.assigned_to.is_none() && !paused && !self.town(owner).town_alert
            && let Some(IngredientWait::Searching { deadline, .. }) = order.ingredient_wait
        {
            let materials = (order.products.is_empty() && !super::orders::inputs_ready(order, rec, self.tick_count))
                .then_some(stock);
            let reason = match self.craft_access(owner, rec, Some(order), materials) {
                Access::NoBench => Some(lang::tr("sim.work_supplies.craftsmen_t_reach_their_original").to_owned()),
                Access::NoFuel => Some(lang::tr("ui.hud.fuel_shortage").to_owned()),
                Access::NoSupply => Some(lang::tr("sim.work_supplies.lack_available_materials_original_workplace").to_owned()),
                Access::Blocked(lack) => Some(lang::trf("sim.work_supplies.i_t_get", &[format_args!("{}", rec.ingredients[lack.row].label), format_args!("{}", lack.shortage)])),
                Access::Ready | Access::NoWorker | Access::Preparing | Access::Busy => None,
            };
            if let Some(reason) = reason {
                let action = if order.products.is_empty() { lang::tr("sim.work_supplies.return_materials") } else { lang::tr("sim.work_supplies.take_finished_product") };
                let time = super::search::minutes_left(self, deadline);
                return (lang::trf("sim.work_supplies.game_restored_after_minute_make", &[format_args!("{reason}"), format_args!("{time}"), format_args!("{action}")]), true);
            }
        }
        if !order.products.is_empty() {
            let status = if order.assigned_to.is_some() { lang::tr("sim.work_supplies.we_re_collecting_finished_products") }
                else if paused { lang::tr("sim.work_supplies.s_suspended_s_still_table") }
                else { lang::tr("sim.work_supplies.waiting_collect_finished_product") };
            return (lang::trf("sim.work_supplies.items", &[format_args!("{status}"), format_args!("{}", order.product_units())]), false);
        }
        if order.assigned_to.is_none() && paused {
            if let Some(minutes) = order.remaining_minutes() {
                return (lang::trf("sim.work_supplies.paused_remaining_game_minutes", &[format_args!("{minutes:.1}")]), false);
            }
            return (lang::trf("sim.work_supplies.paused_material_done", &[format_args!("{received}"),
                format_args!("{needed}"),
                format_args!("{:.0}", order.progress * 100.0)]), false);
        }
        if order.sealed && order.assigned_to.is_none() {
            return (lang::trf("sim.work_supplies.processing_completed_waiting_completion_tradesme", &[format_args!("{}", rec.min_level)]), false);
        }
        if let Some(id) = order.assigned_to {
            let worker = self.citizens.by_id(id);
            let name = worker.map_or(lang::tr("sim.work_supplies.crafter"), |c| c.name.as_str());
            let status = if let Some(IngredientWait::Searching { deadline, .. }) = order.ingredient_wait
                && worker.is_some_and(|c| matches!(c.task, crate::CitizenTask::CraftWork { .. })) {
                let time = super::search::minutes_left(self, deadline);
                return (lang::trf("sim.work_supplies.we_re_looking_material_accessed", &[format_args!("{name}"),
                    format_args!("{received}"),
                    format_args!("{needed}"),
                    format_args!("{time}")]), true);
            } else if let Some(c) = worker && matches!(c.task, crate::CitizenTask::CraftHandling(_)) {
                lang::trf("sim.work_supplies.process", &[format_args!("{name}"),
                            format_args!("{}", c.status_text(&self.resources)),
                            format_args!("{received}"),
                            format_args!("{needed}")])
            } else if received < needed as usize {
                lang::trf("sim.work_supplies.i_m_getting_ready", &[format_args!("{name}"), format_args!("{received}"), format_args!("{needed}")])
            } else if rec.workshop_uri.is_some() && order.bench_id.is_none() {
                lang::trf("sim.work_supplies.materials_ready_wait_free_work", &[format_args!("{name}")])
            } else if let Some(minutes) = order.remaining_minutes() {
                let state = if self.craft_time(order).is_some() { lang::tr("sim.work_supplies.s_being_produced") } else { lang::tr("sim.work_supplies.returning_position") };
                lang::trf("sim.work_supplies.remaining_game_minutes", &[format_args!("{name}"), format_args!("{state}"), format_args!("{minutes:.1}")])
            } else {
                lang::trf("sim.work_supplies.going_work", &[format_args!("{name}")])
            };
            return (status, false);
        }
        if !order.on_bench() && let CraftOrderMode::Maintain(n) = order.mode {
            let output = stock.output(self, rec);
            if output.available >= n { return (lang::tr("sim.work_supplies.inventory_achieved").into(), false); }
            if rec.maintenance_yield() == 0 {
                return (lang::tr("sim.work_supplies.net_increase_main_product_please").into(), true);
            }
            if output.additional_batches(rec, n) == 0 {
                return (lang::trf("sim.work_supplies.existing_s_being_produced_we", &[format_args!("{}", output.available), format_args!("{}", output.incoming)]), false);
            }
        }
        //搬运预约已从可领库存扣除，入库前只提示等待，不把同一件货再次派给工匠。
        let waived = self.waive_materials(owner, Some(order));
        let missing = if waived { Vec::new() } else {
            self.ingredient_shortages(owner, &rec.ingredients, Some(order), stock.including_transit(self))
        };
        let waiting = !waived && missing.iter().all(|&n| n == 0)
            && self.ingredient_shortages(owner, &rec.ingredients, Some(order), &stock.totals).iter().any(|&n| n > 0);
        if !waiting && order.ingredient_wait == Some(IngredientWait::Stuck) {
            return (lang::tr("sim.work_supplies.accessible_raw_materials_were_found").into(), true);
        }
        if !waiting && let Some(IngredientWait::Deferred { until }) = order.ingredient_wait && self.tick_count < until {
            let time = super::search::minutes_left(self, until);
            return (lang::trf("sim.work_supplies.material_available_retarded_recheck_game", &[format_args!("{time}")]), true);
        }
        if order.progress >= 1.0 {
            return (lang::tr("sim.work_supplies.finished_product_produced_check_formulation").into(), true);
        }
        let (count, level) = self.job_staff_stats(owner, rec.job);
        let mut reasons = Vec::new();
        if let Some(uri) = rec.workshop_uri.as_deref() && self.workshop_count(owner, uri) == 0 {
            let name = self.resources.find(uri).map_or(uri, |id| self.resources.get(id).display_name.as_str());
            reasons.push(lang::trf("sim.work_supplies.missing", &[format_args!("{name}")]));
        }
        if count == 0 {
            reasons.push(lang::trf("sim.work_supplies.s_job_town", &[format_args!("{}", rec.job.localized_label())]));
        } else if level < rec.min_level {
            reasons.push(lang::trf("sim.work_supplies.yes_highest_city_levels", &[format_args!("{}", rec.job.localized_label()),
                format_args!("{}", rec.min_level),
                format_args!("{level}")]));
        }
        if count > 0 && level >= rec.min_level && !self.town(owner).craft_specialties.is_empty()
            && !self.citizens.iter().any(|c| c.owner == owner && c.job == rec.job
                && c.job_level >= rec.min_level && rec.accepts_worker(self, c)) {
            reasons.push(lang::tr("ui.workshop.no_specialist").to_owned());
        }
        //与派工共用可分配量，已备齐的份额及可替换材料不会重复报缺。
        let shortage = rec.ingredients.iter().zip(missing).filter(|(_, lack)| *lack > 0)
            .map(|(ing, lack)| format!("{} {}/{}", ing.label, ing.amount - lack, ing.amount))
            .collect::<Vec<_>>();
        if !shortage.is_empty() { reasons.push(lang::trf("sim.work_supplies.inadequate_raw_materials", &[format_args!("{}", shortage.join(lang::tr("ui.common.list_separator")))])); }
        if !reasons.is_empty() { return (reasons.join("\n"), true); }
        if waiting { return (lang::tr("sim.work_supplies.waiting_delivery").into(), false); }
        if self.cooldowns.is_cooling(FailureCooldowns::pack_id(6, order.id), self.tick_count) {
            return (lang::tr("sim.work_supplies.t_start_work_while_check").into(), true);
        }
        match self.craft_access(owner, rec, Some(order), Some(stock)) {
            Access::Ready if let Some(minutes) = order.remaining_minutes() =>
                (lang::trf("sim.work_supplies.waiting_craftsman_take_over_remaining", &[format_args!("{minutes:.1}")]), false),
            Access::Ready => (lang::trf("sim.work_supplies.waiting_craftsman_material", &[format_args!("{received}"), format_args!("{needed}")]), false),
            Access::Preparing => (lang::tr("sim.work_supplies.workstations_ready_filled_craftsmen_waiting").into(), false),
            Access::Busy => (lang::tr("sim.work_supplies.workspace_occupied_waiting_free_time").into(), false),
            Access::NoWorker => (lang::tr("sim.work_supplies.trades_craftsmen_who_temporarily_unable").into(), true),
            Access::NoBench => (lang::tr("sim.work_supplies.i_t_reach_position").into(), true),
            Access::NoFuel => (lang::tr("ui.hud.fuel_shortage").into(), true),
            Access::NoSupply => (lang::tr("sim.work_supplies.unable_collect_raw_materials_check").into(), true),
            Access::Blocked(lack) => (lang::trf("sim.work_supplies.s_inventory_s_still_stock", &[format_args!("{}", rec.ingredients[lack.row].label), format_args!("{}", lack.shortage)]), true),
        }
    }
}
