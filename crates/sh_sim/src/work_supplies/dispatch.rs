use sh_assets::vanilla::TaskGroupMask;
use super::pickup::Access;
use crate::crafting::{CraftOrder, CraftOrderMode, IngredientWait, ResolvedRecipe};
use crate::nav::FailureCooldowns;
use crate::building::PlacedFurniture;
use crate::scheduler::{adjacent_preferred_cells, try_push_stand_cell};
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
    let workshop = world.resources.find(&f.uri)
        .and_then(|id| world.resources.get(id).meta.furniture.as_ref())
        .and_then(|spec| spec.workshop.as_ref());
    let Some(workshop) = workshop else { return (adjacent_preferred_cells(&world.terrain, f.cell), None); };
    let mut cells = Vec::with_capacity(workshop.stands.iter().map(Vec::len).sum());
    let mut center = None;
    for side in &workshop.stands {
        let start = cells.len();
        for &offset in side {
            let p = f.cell + f.rotate_offset(offset);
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
        let f = world.furniture.iter().find(|f| f.id == id).expect("工位已通过存在性检查");
        bench_goals(world, f, Some(cell))
    } else {
        (super::placement::temporary_stands(world, bench.floor().as_ivec3()), None)
    }
}

//备料后优先回到计划工位，台面已有物品时只能使用原工位。
pub(super) fn workbench(
    world: &GameWorld, owner: u8, order: Option<&CraftOrder>, rec: &ResolvedRecipe, start: IVec3,
    plan: Option<&super::BenchPlan>, preferred: Option<Vec3>,
) -> Option<BenchChoice> {
    let Some(req) = &rec.workshop_uri else {
        //备料前尚无台面，出发格旁能否站人不能决定整片区域能否手工制作。
        let cell = if let Some(batch) = order.filter(|o| o.on_bench()) {
            let cell = batch.supply_cell?;
            if !super::placement::temporary_site(world, cell)
                || !world.topology.any_connected(start, &super::placement::temporary_stands(world, cell)) { return None; }
            cell
        } else {
            if world.topology.region_of(start) == 0 { return None; }
            start
        };
        let center = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        return Some(BenchChoice { id: None, pos: center, load: BenchLoad::Free });
    };
    let mut best = None;
    let mut rank = (BenchLoad::Busy, true, i32::MAX, u32::MAX);
    let fixed = order.filter(|o| o.on_bench());
    for f in world.workshop_fixtures(owner, req) {
        if fixed.is_some_and(|o| o.bench_id != Some(f.id)) { continue; }
        if fixed.is_none_or(|o| o.products.is_empty()) && !f.has_fuel(&world.resources) { continue; }
        if fixed.is_none() && world.bench_cooling(f.id) { continue; }
        let load = if f.reserved_by.is_some() {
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
    best
}

impl GameWorld {
    //工匠真正站定开工才启动设备，备料和赶路时保留台面状态。
    pub fn craft_time(&self, order: &CraftOrder) -> Option<f32> {
        let worker = order.assigned_to?;
        let c = self.citizens.iter().find(|c| c.id == worker)?;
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

    //条目从前往工位开始独占该台，离开时留有材料或产品的工位仍属于原订单。
    pub(crate) fn bench_claim(&self, id: u32, current: Option<u32>) -> Option<&CraftOrder> {
        self.workshops.iter().flat_map(|q| &q.orders).find(|o|
            o.bench_id == Some(id) && Some(o.id) != current
                && (o.assigned_to.is_some() || o.on_bench()))
    }

    //检查本城能否接手原工位。成品可以由低级工匠代收，未完成的配方仍需达到等级。
    pub(crate) fn craft_replacement(&self, job: JobId, order: &CraftOrder) -> bool {
        let Some(rec) = self.workshop_recipe(order.owner, job, &order.recipe_id) else { return false; };
        self.citizens.iter().enumerate().any(|(i, c)| {
            c.owner == order.owner && c.job == job && (!order.products.is_empty() || c.job_level >= rec.min_level)
                && Some(c.id) != order.assigned_to && !c.is_incapacitated()
                //个人或全城暂停只是暂时停工，不剥夺日后接手的资格。
                && c.working_for.is_none() && !self.on_expedition(c)
                && self.job_work(c).groups.has(TaskGroupMask::CRAFTING)
                && self.departure_cell(i).is_some_and(|start|
                    workbench(self, c.owner, Some(order), rec, start, None, None).is_some())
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
            if order.paused { return ("本单已暂停，恢复后继续制作".into(), false); }
            return self.batch_status(order, rec, stock);
        };
        let prefix = if order.paused { "本单已暂停，不再接新批次\n" } else { "" };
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
        (format!("{prefix}同时处理 {} 批\n{}", names.len(), names.join("\n")), blocked)
    }

    //暂停、等待空闲工位和库存达标都无需显示警告。
    fn batch_status(&self, order: &CraftOrder, rec: &ResolvedRecipe, stock: &super::WorkshopStock) -> (String, bool) {
        if let Some((_, until)) = order.unattended_period() {
            if order.seasonal_pause() { return ("当季停产，换季后自动继续加工".into(), false); }
            let left = super::search::minutes_left(self, until);
            let time = if left >= 1440 { format!("{} 天 {} 小时", left / 1440, left / 60 % 24) }
                else if left >= 60 { format!("{} 小时 {} 分", left / 60, left % 60) }
                else { format!("{left} 分钟") };
            let step = order.unattended_stage().unwrap();
            let total = rec.unattended_times.len();
            let next = if step < total { "到时自动进入下一阶段" } else { "到时由工匠收尾" };
            return (format!("工位自行加工 {step}/{total}　本段还需 {time}，{next}"), false);
        }
        if order.has_expired_items(self.tick_count) {
            return ("工位上的物品已过期，等待清理后再派工".into(), true);
        }
        let owner = order.owner;
        let received = order.supplies.len() + order.reserve_supplies.len();
        let needed: u32 = rec.ingredients.iter().map(|ing| ing.amount).sum();
        let paused = self.workshops[rec.job.index()].paused(owner) || !self.town(owner).work_enabled.job;
        if order.assigned_to.is_none() && !paused && !self.town(owner).town_alert
            && let Some(IngredientWait::Searching { deadline, .. }) = order.ingredient_wait
        {
            let materials = (order.products.is_empty() && !super::orders::inputs_ready(order, rec, self.tick_count))
                .then_some(stock);
            let reason = match self.craft_access(owner, rec, Some(order), materials) {
                Access::NoBench => Some("工匠无法到达原工位".to_owned()),
                Access::NoSupply => Some("原工位缺少可领取的材料".to_owned()),
                Access::Blocked(lack) => Some(format!("{}还有 {} 件取不到", rec.ingredients[lack.row].label, lack.shortage)),
                Access::Ready | Access::NoWorker | Access::Preparing | Access::Busy => None,
            };
            if let Some(reason) = reason {
                let action = if order.products.is_empty() { "退还材料" } else { "取下成品" };
                let time = super::search::minutes_left(self, deadline);
                return (format!("{reason}，{time} 游戏分钟后仍未恢复将{action}并腾出工位"), true);
            }
        }
        if !order.products.is_empty() {
            let status = if order.assigned_to.is_some() { "正在收取成品，剩余" }
                else if paused { "已暂停，台面尚有" }
                else { "等待收取成品" };
            return (format!("{status} {} 件", order.product_units()), false);
        }
        if order.assigned_to.is_none() && paused {
            if let Some(minutes) = order.remaining_minutes() {
                return (format!("已暂停　剩余 {minutes:.1} 游戏分钟"), false);
            }
            return (format!("已暂停　备料 {received}/{needed}　完成 {:.0}%", order.progress * 100.0), false);
        }
        if order.sealed && order.assigned_to.is_none() {
            return (format!("加工已完成，等待 {} 级或更高等级的工匠收尾", rec.min_level), false);
        }
        if let Some(id) = order.assigned_to {
            let worker = self.citizens.iter().find(|c| c.id == id);
            let name = worker.map_or("工匠", |c| c.name.as_str());
            let status = if let Some(IngredientWait::Searching { deadline, .. }) = order.ingredient_wait
                && worker.is_some_and(|c| matches!(c.task, crate::CitizenTask::CraftWork { .. })) {
                let time = super::search::minutes_left(self, deadline);
                return (format!("{name} 正在寻找可达的原料　备料 {received}/{needed}，还会寻找 {time} 游戏分钟"), true);
            } else if let Some(c) = worker && matches!(c.task, crate::CitizenTask::CraftHandling(_)) {
                format!("{name} 正在{}　{received}/{needed}", c.status_text(&self.resources))
            } else if received < needed as usize {
                format!("{name} 正在备料　{received}/{needed}")
            } else if rec.workshop_uri.is_some() && order.bench_id.is_none() {
                format!("{name} 已备齐材料，等待空闲工位")
            } else if let Some(minutes) = order.remaining_minutes() {
                let state = if self.craft_time(order).is_some() { "正在制作" } else { "正在返回工位" };
                format!("{name} {state}　剩余 {minutes:.1} 游戏分钟")
            } else {
                format!("{name} 正在前往工位")
            };
            return (status, false);
        }
        if !order.on_bench() && let CraftOrderMode::Maintain(n) = order.mode {
            let output = stock.output(self, rec);
            if output.available >= n { return ("库存已达标".into(), false); }
            if rec.maintenance_yield() == 0 {
                return ("主产物没有净增量，请改用定量制作".into(), true);
            }
            if output.additional_batches(rec, n) == 0 {
                return (format!("现有 {} 件，正在制作的 {} 件完成后即可达标", output.available, output.incoming), false);
            }
        }
        if order.ingredient_wait == Some(IngredientWait::Stuck) {
            return ("未找到可达的原料，已退料，优先处理其余订单".into(), true);
        }
        if let Some(IngredientWait::Deferred { until }) = order.ingredient_wait && self.tick_count < until {
            let time = super::search::minutes_left(self, until);
            return (format!("未找到可达的原料，已退料，{time} 游戏分钟后重新检查"), true);
        }
        if order.progress >= 1.0 {
            return ("未能生成成品，请检查配方对应的物品".into(), true);
        }
        let (count, level) = self.job_staff_stats(owner, rec.job);
        let mut reasons = Vec::new();
        if let Some(uri) = rec.workshop_uri.as_deref() && self.workshop_count(owner, uri) == 0 {
            let name = self.resources.find(uri).map_or(uri, |id| self.resources.get(id).display_name.as_str());
            reasons.push(format!("缺少{name}"));
        }
        if count == 0 {
            reasons.push(format!("本城没有在职{}", rec.job.localized_label()));
        } else if level < rec.min_level {
            reasons.push(format!("需要{} {} 级，本城最高 {level} 级", rec.job.localized_label(), rec.min_level));
        }
        //与派工共用可分配量，已备齐的份额及可替换材料不会重复报缺。
        let missing = self.ingredient_shortages(owner, &rec.ingredients, Some(order), &stock.totals);
        let shortage = rec.ingredients.iter().zip(missing).filter(|(_, lack)| *lack > 0)
            .map(|(ing, lack)| format!("{} {}/{}", ing.label, ing.amount - lack, ing.amount))
            .collect::<Vec<_>>();
        if !shortage.is_empty() { reasons.push(format!("原料不足　{}", shortage.join("、"))); }
        if !reasons.is_empty() { return (reasons.join("\n"), true); }
        if self.cooldowns.is_cooling(FailureCooldowns::pack_id(6, order.id), self.tick_count) {
            return ("暂时无法开工，请检查原料与工位之间的通路".into(), true);
        }
        match self.craft_access(owner, rec, Some(order), Some(stock)) {
            Access::Ready if let Some(minutes) = order.remaining_minutes() =>
                (format!("等待工匠接手　剩余 {minutes:.1} 游戏分钟"), false),
            Access::Ready => (format!("等待工匠　备料 {received}/{needed}"), false),
            Access::Preparing => ("可达工位已有工匠备料，等待空闲".into(), false),
            Access::Busy => ("可达工位已占用，等待空闲".into(), false),
            Access::NoWorker => ("暂无可工作的工匠，请检查本职开关和健康状况".into(), true),
            Access::NoBench => ("无法到达工位".into(), true),
            Access::NoSupply => ("无法领取原料，请检查营地和货源通路".into(), true),
            Access::Blocked(lack) => (format!("{}有库存，仍有 {} 件取不到\n打开配方可定位货源",
                rec.ingredients[lack.row].label, lack.shortage), true),
        }
    }
}
