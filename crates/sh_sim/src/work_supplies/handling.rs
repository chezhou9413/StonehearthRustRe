use sh_assets::i18n as lang;
use super::{CraftDelivery, orders};
use crate::scheduler::{drop_carried_for, interrupt_citizen_task};
use crate::{AnimState, Citizen, CitizenTask, GameWorld, JobId, ResourceCatalog, ResourceId};
use glam::{IVec3, Vec3};

//取放动作首尾间隔为 36 帧，人物动画每秒 30 帧。
pub(crate) const TRANSFER_TIME: f32 = 36.0 / 30.0;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
enum Step {
    Gather,
    Lay,
    Take { table: bool },
}

//物品只在订单或背包中记一次，手部显示沿用这件物品的编号。
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CraftHandling {
    pub(crate) job: JobId,
    pub(crate) order_id: u32,
    bench: Vec3,
    kind: ResourceId,
    step: Step,
}

//按物品与工匠脚下的高度差选取地面、中层和高处动作。
pub(crate) fn carry_animation(height: i32, pickup: bool) -> AnimState {
    match (pickup, height) {
        (true, 1) => AnimState::CarryPickupMid,
        (true, 2) => AnimState::CarryPickupHigh,
        (true, _) => AnimState::CarryPickup,
        (false, 1) => AnimState::CarryPutdownMid,
        (false, 2) => AnimState::CarryPutdownHigh,
        (false, _) => AnimState::CarryPutdown,
    }
}

//只向与工人连通的作业站位寻路，已经站到位时无需再搜索。
pub(crate) fn site_route(w: &GameWorld, start: IVec3, mut goals: Vec<IVec3>) -> Option<Vec<IVec3>> {
    if goals.contains(&start) { return Some(Vec::new()); }
    goals.retain(|&g| w.topology.are_connected(start, g));
    if goals.is_empty() { return None; }
    crate::pathfinder::find_path_to_any(&w.terrain, start, &goals)
}

//栽培、改装和施工在确认预约和返程路线后才从货源扣除实物。
pub(crate) fn collect_for_site(
    w: &mut GameWorld, i: usize, budget: &mut usize, (source, kind): (super::Source, ResourceId),
    next: CitizenTask, goals: impl FnOnce(&GameWorld) -> Vec<IVec3>,
) {
    let c = &w.citizens[i];
    let (who, feet) = (c.id, c.cell_pos());
    let Some(pos) = source.contact(w, c.owner, feet) else { return interrupt_citizen_task(w, i, false) };
    if c.anim_state != AnimState::CarryPickup {
        face(&mut w.citizens[i], pos);
        w.citizens[i].set_anim(AnimState::CarryPickup, true);
        return;
    }
    if c.anim_time < w.resources.animal_work.pickup_seconds || *budget == 0 { return; }
    *budget -= 1;
    if let super::Source::Container(id, q) = source && !w.reserved_unit_in_box(c, id, kind, q) {
        return interrupt_citizen_task(w, i, false);
    }
    let Some(path) = site_route(w, feet, goals(w)) else { return interrupt_citizen_task(w, i, false) };
    let Some(item) = super::take_unit(w, source, kind, who) else { return interrupt_citizen_task(w, i, false) };
    let c = &mut w.citizens[i];
    crate::hauling::hold(c, item);
    c.task = next;
    c.path = path.into();
    c.set_anim(AnimState::CarryIdle, true);
    w.events.push(crate::SimEvent::ItemPickedUp { pos: c.pos });
}

//面向实际交接位置，地面物品和设备可能处于不同楼层。
pub(crate) fn face(c: &mut Citizen, target: Vec3) {
    let d = target - c.pos;
    if d.x.abs() + d.z.abs() > 0.01 {
        c.yaw = d.x.atan2(d.z);
    }
}

impl CraftHandling {
    //取走货源中的一件物资后，先播放拾取动作，再决定下一处货源。
    pub(super) fn gather(c: &mut Citizen, job: JobId, order_id: u32, bench: Vec3, kind: ResourceId, pos: Vec3) {
        let anim = carry_animation(pos.y.floor() as i32 - c.cell_pos().y, true);
        Self { job, order_id, bench, kind, step: Step::Gather }.start(c, anim, pos);
    }

    //到达工位之后先逐件放料，已生产过的批次直接收取台面成品。
    pub(super) fn at_workshop(c: &mut Citizen, job: JobId, order: &crate::CraftOrder, bench: Vec3) -> bool {
        let table = order.bench_id.is_some();
        let (step, kind, anim) = if let Some(item) = order.products.first() {
            let anim = if table { AnimState::PickupFromTable } else { AnimState::CarryPickup };
            (Step::Take { table }, item.resource_id(), anim)
        } else if let Some((_, item)) = order.supplies.get(order.laid) {
            let anim = if table { AnimState::PutdownOnTable }
                else { carry_animation(bench.y.floor() as i32 - c.cell_pos().y, false) };
            (Step::Lay, item.resource_id(), anim)
        } else {
            return false;
        };
        Self { job, order_id: order.id, bench, kind, step }.start(c, anim, bench);
        true
    }

    //连续取放相同的物品时也要从动作首帧开始。
    fn start(self, c: &mut Citizen, anim: AnimState, target: Vec3) {
        face(c, target);
        c.held_tool = None;
        c.task = CitizenTask::CraftHandling(self);
        c.set_anim(anim, true);
    }

    //桌面拾取动作在结束时才拿走成品，地面拾取从首帧就绑定物品。
    pub(crate) fn held_item(self) -> Option<ResourceId> {
        (!matches!(self.step, Step::Take { table: true })).then_some(self.kind)
    }

    //已经到台面交接的批次直接由工位占用判断。
    pub(super) fn gathering_for(self) -> Option<Vec3> {
        matches!(self.step, Step::Gather).then_some(self.bench)
    }

    //放料完成前物品仍由工匠保管，收取成品则按实际进入背包的时刻计算。
    pub(crate) fn carrying_inputs(self) -> bool {
        matches!(self.step, Step::Gather | Step::Lay)
    }

    //居民信息框显示正在操作的具体物品。
    pub(crate) fn status(self, resources: &ResourceCatalog) -> String {
        let verb = match self.step {
            Step::Gather => lang::tr("sim.work_supplies.collecting_raw_materials"),
            Step::Lay => lang::tr("sim.work_supplies.drop_raw_materials"),
            Step::Take { .. } => lang::tr("sim.work_supplies.collection_finished_products"),
        };
        format!("{verb}　{}", resources.get(self.kind).display_name)
    }

    //临时工位上的第一件成品已随手移动，无需再在原地画一次。
    pub fn lifting(self, order: u32) -> bool {
        self.order_id == order && self.step == Step::Take { table: false }
    }

    //每个动作只在终帧结算一次。中途存档保留当前动作和未转移的物品。
    pub(crate) fn advance(self, world: &mut GameWorld, i: usize) {
        if world.citizens[i].anim_time < TRANSFER_TIME { return; }
        let worker = &world.citizens[i];
        let q = &world.workshops[self.job.index()];
        let Some(index) = q.orders.iter().position(|o| o.id == self.order_id
            && o.assigned_to == Some(worker.id) && o.owner == worker.owner) else {
            interrupt_citizen_task(world, i, false);
            return;
        };
        //只在交接动作结束时检查工位，避免逐帧搜遍所有家具。
        let order = &q.orders[index];
        if order.has_expired_items(world.tick_count) {
            interrupt_citizen_task(world, i, false);
            return;
        }
        if !matches!(self.step, Step::Gather) && ready_at_bench(world, i, self.job, index, self.bench).is_none() {
            return;
        }
        let c = &mut world.citizens[i];
        let order = &mut world.workshops[self.job.index()].orders[index];
        match self.step {
            Step::Gather => {}
            Step::Lay => {
                if order.supplies.get(order.laid).is_some_and(|(_, item)| item.resource_id() == self.kind) {
                    order.laid += 1;
                }
            }
            Step::Take { .. } => {
                if order.products.first().is_some_and(|item| item.resource_id() == self.kind) {
                    c.craft_pack.push(order.products.remove(0));
                }
                if order.products.is_empty() {
                    finish_batch(world, i, self.job, self.order_id);
                    return;
                }
            }
        }
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
        c.task = order.craft_task(self.job, self.bench);
    }
}

//只有动作结束时仍站在可用操作位的工匠才能交接。改走另一侧时原料和进度保留在台面。
fn ready_at_bench(world: &mut GameWorld, i: usize, job: JobId, index: usize, bench: Vec3)
    -> Option<std::sync::Arc<crate::crafting::ResolvedRecipe>>
{
    let order = &world.workshops[job.index()].orders[index];
    let id = order.id;
    let Some(recipe) = world.workshop_recipe(order.owner, job, &order.recipe_id).cloned() else {
        interrupt_citizen_task(world, i, false);
        return None;
    };
    if !orders::bench_exists(world, order, bench, recipe.workshop_uri.as_deref()) {
        let started = order.on_bench();
        orders::station_lost(world, i, job, id, started);
        return None;
    }
    let c = &world.citizens[i];
    let cell = c.cell_pos();
    let (goals, _) = super::dispatch::order_goals(world, order, bench, cell);
    if c.job != job || (order.products.is_empty() && c.job_level < recipe.min_level)
        || (order.on_bench() && !goals.contains(&cell) && !world.topology.any_connected(cell, &goals))
    {
        crate::scheduler::stop_current_job(world, i);
        return None;
    }
    if goals.contains(&cell) { return Some(recipe); }
    world.citizens[i].task = order.craft_task(job, bench);
    orders::reroute_bench(world, i, job, id);
    None
}

//制作结束才消耗原料、生成各件成品、计次并奖励经验。恢复收货时不再执行这些步骤。
pub(crate) fn complete_work(world: &mut GameWorld, i: usize, job: JobId, id: u32, bench: Vec3) {
    let c = &world.citizens[i];
    let owner = c.owner;
    let q = &world.workshops[job.index()];
    let Some(idx) = q.orders.iter().position(|o| o.id == id && o.owner == owner && o.assigned_to == Some(c.id)) else {
        interrupt_citizen_task(world, i, false);
        return;
    };
    let Some(recipe) = ready_at_bench(world, i, job, idx, bench) else { return };
    let order = &world.workshops[job.index()].orders[idx];
    let bench_id = order.bench_id;
    if !orders::inputs_ready(order, &recipe, world.tick_count) {
        interrupt_citizen_task(world, i, false);
        return;
    }
    let Some(products) = world.create_craft_products(&recipe, bench_id, bench, i) else {
        world.cooldowns.mark_failed(crate::nav::FailureCooldowns::pack_id(6, id), world.tick_count);
        interrupt_citizen_task(world, i, false);
        return;
    };
    let fuel = world.burn_station_fuel(bench_id);
    //按批次通知配方熟练度等逻辑，多件产出和换人收货都不重复计次。
    let point = sh_assets::native::Point::CraftBatchCompleted;
    if !world.resources.native.hooks(point).is_empty() {
        let c = &world.citizens[i];
        world.mod_state.notices.push(crate::mod_combat::Notice {
            point, subject: recipe.id.clone(), actor: c.id, owner, pos: bench.to_array(),
            input: products.len() as f64,
            args: [bench_id.unwrap_or(0).into(), fuel.into(), id.into(), c.job_level.into()],
        });
    }
    crate::world_gameplay::traits::crafted(world, i);
    if !world.resources.titles.population.is_empty() {
        let job_key = format!("job_crafts/{}", job.alias(&world.resources));
        world.record_stat(i, "totals/crafts", products.len() as u32);
        world.record_stat(i, &job_key, products.len() as u32);
        if !recipe.unattended_times.is_empty() {
            let resources = world.resources.clone();
            if let Some(stat) = resources.titles.batches.get(&resources.get(recipe.primary_item()).uri) {
                world.record_stat(i, stat, 1);
            }
        }
        for product in &products {
            match product.quality {
                crate::storage::ItemQuality::Excellent => world.record_stat(i, "quality_crafts/3", 1),
                crate::storage::ItemQuality::Masterwork => world.record_stat(i, "quality_crafts/4", 1),
                _ => {}
            }
        }
    }
    world.award_craft_xp(i, &recipe, products.len());
    let queue = &mut world.workshops[job.index()];
    queue.record_completed(idx);
    let order = &mut queue.orders[idx];
    order.products = products;
    world.mod_state.components.pack_pile(&world.resources, order);
    order.supplies.clear();
    order.laid = 0;
    order.batch_seconds = None;
    order.sealed = false;
    order.materials_waived = false;
    order.progress = 1.0;
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    if order.installation.is_some() {
        world.supply_crafted_fixture(job, idx, recipe.primary_item(), world.citizens[i].cell_pos());
    }
    let c = &mut world.citizens[i];
    c.held_tool = None;
    let order = &world.workshops[job.index()].orders[idx];
    if !CraftHandling::at_workshop(c, job, order, bench) {
        finish_batch(world, i, job, id);
    }
}

//最后一件装入背包后才释放工作台。送货期间下一批可以交给其他工匠。
fn finish_batch(world: &mut GameWorld, i: usize, job: JobId, id: u32) {
    crate::world_gameplay::traits::crafting_appeal(world, i);
    //最后一件成品离开台面后重用原工单，保持固定设备和暂停状态。
    let repeat = world.workshops[job.index()].orders.by_id(id)
        .filter(|o| o.requested_bench.is_some())
        .and_then(|o| world.workshop_recipe(o.owner, job, &o.recipe_id))
        .is_some_and(|r| r.auto_refill(&world.resources));
    let q = &mut world.workshops[job.index()];
    let order = q.orders.iter_mut().find(|o| o.id == id).unwrap();
    order.progress = 0.0;
    order.assigned_to = None;
    let released = order.bench_id.take().is_some();
    order.supply_cell = None;
    if repeat { order.completed = 0; }
    q.retire(id);
    let c = &mut world.citizens[i];
    c.held_tool = None;
    c.set_anim(AnimState::Idle, false);
    if c.craft_pack.is_empty() {
        c.task = CitizenTask::Idle;
        c.idle_timer = 0.12;
    } else {
        c.task = CitizenTask::CraftDelivery(CraftDelivery::Search(0.0));
    }
    let owner = c.owner;
    if released { world.wake_bench_waiters(owner, job); }
    world.request_workshop(owner, job);
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//搬运中断只卸下雇主的货物，不动工匠已经收取的成品。
pub(crate) fn drop_haul_pack(world: &mut GameWorld, i: usize) {
    let c = &world.citizens[i];
    let cell = c.cell_pos();
    let owner = c.work_player();
    for item in std::mem::take(&mut world.citizens[i].backpack) {
        drop_carried_for(world, cell, item, Some(owner));
    }
}

//离岗、暂停本职或倒地时把工匠包里的成品留在本城。
pub(crate) fn drop_craft_pack(world: &mut GameWorld, i: usize) {
    let c = &mut world.citizens[i];
    let (cell, owner) = (c.cell_pos(), c.owner);
    for item in std::mem::take(&mut c.craft_pack) {
        drop_carried_for(world, cell, item, Some(owner));
    }
}
