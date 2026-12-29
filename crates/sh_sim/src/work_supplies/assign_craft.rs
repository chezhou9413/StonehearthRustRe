use sh_assets::i18n::ExpectText as _;
use std::collections::HashMap;

use glam::{IVec3, Vec3};

use crate::crafting::{CraftOrder, IngredientWait, Production, ResolvedRecipe};
use crate::nav::FailureCooldowns;
use crate::{CitizenTask, GameWorld, JobId};
use super::dispatch::{BenchChoice, BenchLoad, workbench};
use super::{IngredientClaim, WorkshopStock};

//只检查维持目标时不建立货源索引，只有真正需要备料的城镇才查取货路线。
#[derive(Default)]
pub(crate) struct CraftDispatch {
    materials: HashMap<u8, WorkshopStock>,
    production: HashMap<u8, Production>,
    benches: Option<super::BenchPlan>,
    missing: Vec<u32>,
}

//同一城镇、同一职业同时有高低级工单时，先让初级工匠挑选能做的工序。其他职业保留轮转位置。
pub(crate) fn prioritize_apprentices(world: &GameWorld, idle: &mut [usize]) {
    if idle.len() < 2 { return; }
    let mut slots = HashMap::<(u8, JobId), Vec<usize>>::new();
    for (slot, &i) in idle.iter().enumerate() {
        let c = &world.citizens[i];
        if !c.job.is_crafter(&world.resources) || c.working_for.is_some() || !c.work_orders.job { continue; }
        let queue = &world.workshops[c.job.index()];
        if queue.orders.is_empty() || queue.paused(c.owner) || !world.town(c.owner).work_enabled.job { continue; }
        if queue.orders.len() == 1 && queue.orders[0].products.is_empty() { continue; }
        slots.entry((c.owner, c.job)).or_default().push(slot);
    }
    for ((owner, job), mut positions) in slots {
        if positions.len() < 2 { continue; }
        let level = |slot: &usize| world.citizens[idle[*slot]].job_level;
        let low = positions.iter().map(level).min().unwrap();
        let high = positions.iter().map(level).max().unwrap();
        if high == low { continue; }
        //同一主单可能同时有可代收的成品和待制作的高阶批次，交接不受主单暂停影响。
        let (mut easiest, mut hardest) = (high, 0);
        let queue = &world.workshops[job.index()];
        for order in &queue.orders {
            if order.owner != owner || !ready(world, order) { continue; }
            let resume = order.assigned_to.is_none() && order.on_bench();
            if resume && !order.products.is_empty() { easiest = 0; }
            let fresh = order.parent_id.is_none() && !queue.order_paused(order) && !order.awaiting_final_pickup();
            if !fresh && !(resume && order.products.is_empty()) { continue; }
            let Some(recipe) = world.workshop_recipe(owner, job, &order.recipe_id) else { continue };
            if recipe.min_level > high { continue; }
            easiest = easiest.min(recipe.min_level);
            hardest = hardest.max(recipe.min_level);
        }
        //最低级的学徒可能什么都做不了，保留其轮转位置，让中级工匠先挑能做的工序。
        if !positions.iter().any(|slot| (easiest..hardest).contains(&level(slot))) { continue; }
        positions.retain(|slot| level(slot) >= easiest);
        let mut workers: Vec<_> = positions.iter().map(|&slot| idle[slot]).collect();
        workers.sort_by_key(|&i| world.citizens[i].job_level);
        for (slot, worker) in positions.into_iter().zip(workers) { idle[slot] = worker; }
    }
}

//试配只记录需要哪些材料，决定派哪个工序后才从本轮可用库存中扣数。
struct Candidate<'a> {
    order: u32,
    parallel: bool,
    bench: BenchChoice,
    recipe: &'a ResolvedRecipe,
    batch: Option<super::ingredients::Batch>,
}

impl CraftDispatch {
    //先确认有可达空台，再试配整批材料。台面上已有的半成品仍由原批次接手。
    fn consider<'a>(&mut self, world: &GameWorld, start: IVec3, root: &CraftOrder, parallel: bool,
        recipe: &'a ResolvedRecipe) -> Option<Candidate<'a>> {
        let order = (!parallel).then_some(root);
        let owner = root.owner;
        if recipe.gold_cost > 0 && order.is_none_or(|o| o.products.is_empty())
            && world.player_gold(owner) < recipe.gold_cost { return None; }
        let plan = if recipe.workshop_uri.is_some() && order.and_then(CraftOrder::station).is_none() {
            Some(&*self.benches.get_or_insert_with(|| super::BenchPlan::collect(world)))
        } else { None };
        let bench = workbench(world, owner, order, recipe, start, plan, None).0?;
        if bench.load != BenchLoad::Free { return None; }
        let batch = if world.waive_materials(owner, order) || order.is_some_and(|o| !o.products.is_empty() || super::orders::inputs_ready(o, recipe, world.tick_count)) {
            None
        } else {
            let stock = self.materials.entry(owner).or_insert_with(|| world.workshop_stock(owner));
            match world.local_inputs(stock, start, recipe, order) {
                Ok(batch) => Some(batch),
                Err(_) => {
                    if !parallel && root.parent_id.is_none() && match root.ingredient_wait {
                        None => true,
                        Some(IngredientWait::Missing { deadline }) => world.tick_count >= deadline,
                        _ => false,
                    } {
                        self.missing.push(root.id);
                    }
                    return None;
                }
            }
        };
        Some(Candidate { order: root.id, parallel, bench, recipe, batch })
    }
}

//等待退料和寻路冷却的批次暂时让位，不影响同一工单上其他可交接的台面。
fn ready(world: &GameWorld, order: &CraftOrder) -> bool {
    !matches!(order.ingredient_wait, Some(IngredientWait::Deferred { until }) if world.tick_count < until)
        && order.ingredient_wait != Some(IngredientWait::Stuck)
        && !world.cooldowns.is_cooling(FailureCooldowns::pack_id(6, order.id), world.tick_count)
        && !order.has_expired_items(world.tick_count)
}

//同职业可以代收已经做好的成品，半成品和新批次仍需要达到配方等级。
fn choose<'a>(world: &'a GameWorld, worker: usize, stock: &mut CraftDispatch, start: IVec3) -> Option<Candidate<'a>> {
    let c = &world.citizens[worker];
    let (owner, job, level) = (c.owner, c.job, c.job_level);
    let queue = &world.workshops[job.index()];
    if queue.paused(owner) { return None; }
    //已到期的封存批次先收尾，避免排在前面的持续订单长期占住唯一的合格工匠。
    for batch in &queue.orders {
        if batch.owner != owner || !batch.sealed || batch.assigned_to.is_some()
            || batch.unattended_period().is_some() || !ready(world, batch) { continue; }
        let Some(recipe) = world.workshop_recipe(owner, job, &batch.recipe_id) else { continue };
        if level >= recipe.min_level && recipe.accepts_worker(world, c)
            && let Some(pick) = stock.consider(world, start, batch, false, recipe) { return Some(pick); }
    }
    if world.ace_enabled() {
        choose_group(world, worker, stock, start, Some(false))
            .or_else(|| choose_group(world, worker, stock, start, Some(true)))
    } else {
        choose_group(world, worker, stock, start, None)
    }
}

//同列按玩家排序派工。直接制作没有可接批次时才轮到维持库存。
fn choose_group<'a>(world: &'a GameWorld, worker: usize, stock: &mut CraftDispatch, start: IVec3,
                    group: Option<bool>) -> Option<Candidate<'a>> {
    let c = &world.citizens[worker];
    let (owner, job, level) = (c.owner, c.job, c.job_level);
    let queue = &world.workshops[job.index()];
    let mut parallel = Vec::new();
    for root in queue.visible_orders(owner) {
        if group.is_some_and(|maintain| maintain != root.mode.is_maintain()) { continue; }
        let Some(recipe) = world.workshop_recipe(owner, job, &root.recipe_id) else { continue };
        if !recipe.accepts_worker(world, c) { continue; }
        //先接手停留在台面的物资，换人不丢进度，也不重复领料。
        for batch in queue.family(root.id) {
            if batch.assigned_to.is_some() || !batch.on_bench() || batch.sealed
                || !ready(world, batch) { continue; }
            if batch.products.is_empty() && level < recipe.min_level { continue; }
            if let Some(pick) = stock.consider(world, start, batch, false, recipe) { return Some(pick); }
        }
        if level < recipe.min_level || !ready(world, root)
            || !world.can_start_batch(root, recipe, &mut stock.production) { continue; }
        if queue.family(root.id).any(|o| o.assigned_to.is_some() || o.on_bench()) {
            parallel.push((root, recipe));
        } else if let Some(pick) = stock.consider(world, start, root, false, recipe) {
            return Some(pick);
        }
    }
    //同样能开工时先让无人处理的工单取得第一名工匠，再用空闲工位增派。
    for (root, recipe) in parallel {
        let primary = root.assigned_to.is_none() && !root.on_bench();
        if let Some(pick) = stock.consider(world, start, root, !primary, recipe) { return Some(pick); }
    }
    None
}

//选定工序后才选具体货源。收取成品不需要再次检查配方原料。
fn allocate(world: &GameWorld, worker: usize, stock: &mut CraftDispatch)
    -> Option<(u32, bool, BenchChoice, Vec<IngredientClaim>)> {
    let start = world.departure_cell(worker)?;
    let picked = choose(world, worker, stock, start)?;
    let claims = if let Some(batch) = picked.batch {
        let owner = world.citizens[worker].owner;
        let sources = stock.materials.get_mut(&owner).expect_text("sim.work_supplies.successful_cities_towns_should_have");
        sources.assign(world, start, picked.recipe, batch)
    } else { Vec::new() };
    Some((picked.order, picked.parallel, picked.bench, claims))
}

//所有来源都能占用后才建立并行批次，避免陈旧快照留下没有工匠的空订单。
fn pick_craft_order(
    world: &mut GameWorld, worker: usize, stock: &mut CraftDispatch,
) -> Option<(u32, Vec3)> {
    let c = &world.citizens[worker];
    let (owner, job, who) = (c.owner, c.job, c.id);
    let reused = stock.materials.contains_key(&owner);
    let picked = allocate(world, worker, stock);
    for id in stock.missing.drain(..) {
        super::search::note_shortage(world, job, id, &stock.materials[&owner], who);
    }
    let Some(picked) = picked else {
        let queue = &world.workshops[job.index()];
        if queue.visible_orders(owner).any(|o| !queue.order_paused(o) && o.ingredient_wait == Some(IngredientWait::Stuck)) {
            super::search::finish_pass(world, owner, job);
        }
        return None;
    };
    //同轮的搬运和接诊可能已领走最后一件。只在旧清单实际冲突时按现货重新选单。
    let (root, parallel, bench, claims) = if super::reservations::reserve(world, owner, who, &picked.3) {
        picked
    } else {
        stock.materials.remove(&owner);
        if !reused { return None; }
        stock.production.remove(&owner);
        let fresh = allocate(world, worker, stock);
        stock.missing.clear();
        let fresh = fresh?;
        if !super::reservations::reserve(world, owner, who, &fresh.3) {
            stock.materials.remove(&owner);
            return None;
        }
        fresh
    };
    if let (Some(_), Some(plan)) = (bench.id, stock.benches.as_mut()) {
        plan.expect(owner, bench.pos.floor().as_ivec3(), who);
    }
    let id = if parallel { world.start_parallel_batch(job, root) } else { root };
    let order = world.workshops[job.index()].orders.iter_mut().find(|o| o.id == id).unwrap();
    let resume = order.on_bench();
    if !resume && order.supplies.is_empty() && claims.is_empty() {
        order.materials_waived = world.dev_free_craft && owner == 0;
    }
    order.claims = claims;
    order.assigned_to = Some(who);
    order.ingredient_wait = None;
    //先前留在台面的批次已经计入本轮预计产量，换人接手不能再加一遍。
    if !resume && let Some(town) = stock.production.get_mut(&owner) {
        let order = world.workshops[job.index()].orders.iter().find(|o| o.id == id).unwrap();
        let recipe = world.workshop_recipe(owner, job, &order.recipe_id).expect_text("sim.work_supplies.we_ve_checked_recipe");
        town.add(recipe, Some(order), 1);
    }
    Some((id, bench.pos))
}

//先送完中断前收到的成品，再取新单。送货不依赖原来的工单或工位仍然存在。
pub(crate) fn assign_craft(world: &mut GameWorld, i: usize, stock: &mut CraftDispatch) -> bool {
    let task = if world.citizens[i].craft_pack.is_empty() {
        let Some((order_id, workbench_pos)) = pick_craft_order(world, i, stock) else { return false };
        CitizenTask::CraftWork {
            job: world.citizens[i].job, order_id, workbench_pos, carrying_inputs: false, elapsed: 0.0, duration: 0.0,
        }
    } else {
        CitizenTask::CraftDelivery(super::CraftDelivery::Search(0.0))
    };
    if !world.citizens[i].backpack.is_empty() { super::drop_haul_pack(world, i); }
    let c = &mut world.citizens[i];
    c.path.clear();
    c.idle_rounds = 0;
    c.held_tool = None;
    c.set_anim(crate::AnimState::Idle, false);
    c.task = task;
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    true
}
