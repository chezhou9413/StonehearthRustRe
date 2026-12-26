use sh_assets::i18n::ExpectText as _;
use super::{CraftHandling, Destination, Source, reservations, take_unit};
use crate::{CitizenTask, ResourceId};
use crate::nav::FailureCooldowns;
use super::ingredients::delivered;
use super::search::wait_for_ingredient;
use crate::crafting::IngredientWait;
use crate::jobs::JobId;
use crate::scheduler::{interrupt_citizen_task, drop_carried_for, stop_current_job};
use crate::world::GameWorld;
use glam::{IVec3, Vec3};

//找到实际操作位后才清除工匠之前的寻路失败记录。
fn walk_to_bench(worker: &mut crate::Citizen, path: Vec<IVec3>) {
    worker.path = path.into();
    worker.path_fail_streak = 0;
    worker.idle_rounds = 0;
}

//预约时已给专用件留足份额。实际领取按配方原顺序，接手时跳过已经备齐的行。
pub(crate) fn prepare_craft(
    world: &mut GameWorld,
    i: usize,
    job: JobId,
    id: u32,
    mut bench: Vec3,
    budget: &mut usize,
) -> Option<Vec3> {
    let (who, owner) = (world.citizens[i].id, world.citizens[i].owner);
    let Some(order) = world.workshops[job.index()].orders.iter()
        .find(|o| o.id == id && o.owner == owner && o.assigned_to == Some(who)) else {
        interrupt_citizen_task(world, i, false);
        return None;
    };
    if order.fulfilled() {
        interrupt_citizen_task(world, i, false);
        return_supplies(world, job, id);
        return None;
    }
    let Some(recipe) = world.workshop_recipe(order.owner, job, &order.recipe_id) else {
        interrupt_citizen_task(world, i, false);
        return None;
    };
    if (order.bench_id.is_some() || order.supply_cell.is_some())
        && !bench_exists(world, order, bench, recipe.workshop_uri.as_deref())
    {
        let started = order.on_bench();
        station_lost(world, i, job, id, started);
        return None;
    }
    if order.has_expired_items(world.tick_count) {
        interrupt_citizen_task(world, i, false);
        return None;
    }
    let next = recipe
        .ingredients
        .iter()
        .enumerate()
        .find(|(row, ing)| !ing.currency && order.products.is_empty() && delivered(order, *row) < ing.amount);
    let Some((row, _)) = next else {
        let cell = world.citizens[i].cell_pos();
        if order.bench_id.is_none() && order.supply_cell.is_none() {
            let chosen = if recipe.workshop_uri.is_none() {
                if *budget == 0 { return None; }
                *budget -= 1;
                super::placement::temporary_route(world, i)
                    .map(|(p, path)| (None, p.as_vec3() + Vec3::new(0.5, 0.0, 0.5), path))
            } else {
                let available = super::dispatch::workbench(world, owner, Some(order), recipe, cell, None, Some(bench));
                if available.as_ref().is_some_and(|b| b.load == super::dispatch::BenchLoad::Busy) {
                    let retry = world.tick_count + crate::nav::FAILED_TARGET_COOLDOWN_TICKS;
                    let batch = world.workshops[job.index()].orders.iter_mut().find(|o| o.id == id).unwrap();
                    batch.ingredient_wait = Some(IngredientWait::Bench { retry });
                    let c = &mut world.citizens[i];
                    c.held_tool = None;
                    c.set_anim(crate::AnimState::Idle, false);
                    world.rev_world_state = world.rev_world_state.wrapping_add(1);
                    return None;
                }
                available.map(|b| (b.id, b.pos, Vec::new()))
            };
            let Some((chosen, pos, path)) = chosen else {
                world.cooldowns.mark_failed(FailureCooldowns::pack_id(6, id), world.tick_count);
                interrupt_citizen_task(world, i, true);
                return None;
            };
            let claim = world.workshops[job.index()].orders.iter_mut().find(|o| o.id == id).unwrap();
            claim.ingredient_wait = None;
            claim.bench_id = chosen;
            if chosen.is_none() { claim.supply_cell = Some(pos.floor().as_ivec3()); }
            bench = pos;
            if let CitizenTask::CraftWork { workbench_pos, .. } = &mut world.citizens[i].task {
                *workbench_pos = pos;
            }
            world.rev_world_state = world.rev_world_state.wrapping_add(1);
            if !path.is_empty() {
                walk_to_bench(&mut world.citizens[i], path);
                return None;
            }
        }
        let order = world.workshops[job.index()].orders.iter().find(|o| o.id == id).unwrap();
        let (goals, center) = super::dispatch::order_goals(world, order, bench, cell);
        if goals.contains(&cell) {
            if let Some(center) = center { world.citizens[i].pos = center; }
            let order = world.workshops[job.index()].orders.iter_mut().find(|o| o.id == id).unwrap();
            if order.bench_id.is_some() { order.supply_cell = Some(cell); }
            if CraftHandling::at_workshop(&mut world.citizens[i], job, order, bench) {
                world.rev_world_state = world.rev_world_state.wrapping_add(1);
                return None;
            }
            return Some(bench);
        }
        if *budget == 0 { return None; }
        *budget -= 1;
        //按操作位所在的实际楼层回工位，沿用派工的连通分块和施工梯路线。
        if let Some(path) = world.site_path(cell, &goals) {
            walk_to_bench(&mut world.citizens[i], path);
        } else if let Some(bench) = order.bench_id && !order.on_bench() {
            world.cooldowns.mark_failed(FailureCooldowns::pack_id(11, bench), world.tick_count);
            reroute_bench(world, i, job, id);
        } else if order.on_bench() {
            //工位被封住时允许另一侧的工匠接手，确实无人能到达才清台。
            stop_current_job(world, i);
        } else {
            world.cooldowns.mark_failed(FailureCooldowns::pack_id(6, id), world.tick_count);
            interrupt_citizen_task(world, i, true);
        }
        return None;
    };
    if *budget == 0 && order.claims.is_empty() { return None; }
    if matches!(order.ingredient_wait, Some(IngredientWait::Searching { retry, .. }) if world.tick_count < retry) {
        return None;
    }
    if !reservations::begin_pickup(world, i, job, id, row, bench, budget) {
        wait_for_ingredient(world, i, job, id, bench);
    }
    None
}

//取货成功才把这一件记入订单的备料包，下一次直接从当前货源前往下一处。
pub(super) fn collect(
    world: &mut GameWorld, i: usize, job: JobId, id: u32, row: usize, bench: Vec3,
    physical: Option<(Source, ResourceId)>,
) {
    let worker = &world.citizens[i];
    let (who, owner, cell) = (worker.id, worker.owner, worker.cell_pos());
    let Some(idx) = world.workshops[job.index()].orders.iter()
        .position(|o| o.id == id && o.owner == owner && o.assigned_to == Some(who)) else {
        interrupt_citizen_task(world, i, false);
        return;
    };
    let order = &world.workshops[job.index()].orders[idx];
    if order.fulfilled() {
        interrupt_citizen_task(world, i, false);
        return_supplies(world, job, id);
        return;
    }
    if order.has_expired_items(world.tick_count) {
        interrupt_citizen_task(world, i, false);
        return;
    }
    let Some(recipe) = world.workshop_recipe(owner, job, &order.recipe_id) else {
        interrupt_citizen_task(world, i, false);
        return;
    };
    if (order.bench_id.is_some() || order.supply_cell.is_some())
        && !bench_exists(world, order, bench, recipe.workshop_uri.as_deref())
    {
        let started = order.on_bench();
        station_lost(world, i, job, id, started);
        return;
    }
    //共享工位上的批次若已补齐这行原料，不再扣一次库存。
    if !order.products.is_empty() || row >= recipe.ingredients.len()
        || delivered(order, row) >= recipe.ingredients[row].amount
    {
        world.citizens[i].task = order.craft_task(job, bench);
        reservations::release_pending(world, job, id);
        return;
    }
    let Some(claim) = order.claim_index(row, physical) else {
        wait_for_ingredient(world, i, job, id, bench);
        return;
    };
    if let Some((source, kind)) = physical {
        if let Source::Container(box_id, grade) = source
            && !world.reserved_unit_in_box(worker, box_id, kind, grade) {
            wait_for_ingredient(world, i, job, id, bench);
            return;
        }
        let Some(pos) = source.contact(world, owner, cell) else {
            wait_for_ingredient(world, i, job, id, bench);
            return;
        };
        let Some(item) = take_unit(world, source, kind, who) else {
            wait_for_ingredient(world, i, job, id, bench);
            return;
        };
        world.workshops[job.index()].orders[idx].supplies.push((row, item));
        world.workshop_item_used(owner, kind);
        CraftHandling::gather(&mut world.citizens[i], job, id, bench, kind, pos);
    } else {
        let key = recipe.ingredients[row].legacy_key.clone();
        if !super::camp_pickup(world, owner).is_some_and(|(_, stands)| stands.contains(&cell)) {
            wait_for_ingredient(world, i, job, id, bench);
            return;
        }
        world.workshops[job.index()].orders[idx].reserve_supplies.push((row, key));
        world.citizens[i].task = world.workshops[job.index()].orders[idx].craft_task(job, bench);
    }
    let order = &mut world.workshops[job.index()].orders[idx];
    order.received(claim);
    order.ingredient_wait = None;
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//中断备料时在工匠脚边退还包中实物，已有制作进度时原料留在工位。
pub(crate) fn release_craft_lock(world: &mut GameWorld, job: JobId, id: u32, who: u32) {
    let Some(idx) = world.workshops[job.index()].orders.iter()
        .position(|o| o.id == id && o.assigned_to == Some(who)) else { return };
    reservations::release_pending(world, job, id);
    let order = &mut world.workshops[job.index()].orders[idx];
    order.assigned_to = None;
    order.ingredient_wait = None;
    let fixed = order.bench_id.is_some();
    let released = order.release_empty_bench() && fixed;
    let owner = order.owner;
    if order.batch_seconds.is_none() && order.products.is_empty() {
        let unlaid = order.supplies.split_off(order.laid);
        for (_, key) in std::mem::take(&mut order.reserve_supplies) {
            *world.reserve_entry(owner, &key) += 1;
        }
        let cell = world.citizens.iter().find(|c| c.id == who).unwrap().cell_pos();
        for (_, item) in unlaid { drop_carried_for(world, cell, item, Some(owner)); }
    }
    world.workshops[job.index()].retire(id);
    if released { world.wake_bench_waiters(owner, job); }
    world.request_workshop(owner, job);
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//确认居民当前确实在执行该订单，避免中断或改派无关任务。
fn working_on(task: CitizenTask, job: JobId, id: u32) -> bool {
    match task {
        CitizenTask::CraftWork { job: j, order_id, .. } => j == job && order_id == id,
        CitizenTask::CraftHandling(action) => action.job == job && action.order_id == id,
        CitizenTask::WorkSupply(trip) => matches!(
            trip.destination,
            Destination::Workshop { job: j, order, .. } if j == job && order == id
        ),
        _ => false,
    }
}

//工作台在备料或制作期间可能被拆掉、搬迁或标记收起，开工和交付前都要复核。
pub(super) fn bench_exists(world: &GameWorld, order: &crate::CraftOrder, bench: Vec3, required: Option<&str>) -> bool {
    match required {
        None => order.bench_id.is_none() && order.supply_cell.is_some_and(|cell| {
            cell == bench.floor().as_ivec3() && super::placement::temporary_site(world, cell)
        }),
        Some(req) => world.furniture.iter().any(|f| {
            Some(f.id) == order.bench_id && f.owner == order.owner
                && (!order.products.is_empty() || f.has_fuel(&world.resources))
                && f.built
                && !f.should_restock
                && !world.fixture_relocating(f.id)
                && !world.dismantling_fixture(f)
                && f.pos == bench
                && crate::crafting::workshop_matches(&f.uri, req, world.resources.vanilla.as_ref().map(|v| &v.recipes))
        }),
    }
}

//工位撤走时，手中原料带去另一台，已交到台面的实物和成品只退还一次。
pub(super) fn station_lost(world: &mut GameWorld, i: usize, job: JobId, id: u32, started: bool) {
    if started {
        interrupt_citizen_task(world, i, false);
        return_supplies(world, job, id);
    } else {
        reroute_bench(world, i, job, id);
    }
}

//只消耗本批已摆齐、未过期且符合每一行用量的原料。
pub(super) fn inputs_ready(order: &crate::CraftOrder, recipe: &crate::crafting::ResolvedRecipe, tick: u64) -> bool {
    !order.fulfilled() && order.products.is_empty() && order.laid == order.supplies.len()
        && !order.has_expired_items(tick)
        && recipe.ingredients.iter().enumerate().all(|(row, ing)| ing.currency || delivered(order, row) == ing.amount)
}

//取消订单时中断全部仍在处理该单的工匠，并将未用物资和未取成品原样退还。
pub(crate) fn cancel_order(world: &mut GameWorld, job: JobId, id: u32) {
    let batches: Vec<_> = world.workshops[job.index()].family(id).map(|o| o.id).collect();
    for i in 0..world.citizens.len() {
        if batches.iter().any(|&batch| working_on(world.citizens[i].task, job, batch)) {
            interrupt_citizen_task(world, i, false);
        }
    }
    for batch in batches { return_supplies(world, job, batch); }
    world.workshops[job.index()].remove(id);
}

//材料仍在工匠身上时允许带料换台。已有台面进度时只重走到原工位的路。
pub(crate) fn reroute_bench(world: &mut GameWorld, i: usize, job: JobId, id: u32) {
    let c = &mut world.citizens[i];
    let Some(order) = world.workshops[job.index()].orders.iter_mut()
        .find(|o| o.id == id && o.owner == c.owner && o.assigned_to == Some(c.id)) else {
        interrupt_citizen_task(world, i, false);
        return;
    };
    c.path.clear();
    c.held_tool = None;
    c.set_anim(crate::AnimState::Idle, false);
    let fixed = order.bench_id.is_some();
    if order.release_empty_bench() {
        //首件放料动作尚未交接时也要回到选台阶段，不能在原位置结算动作。
        let owner = order.owner;
        c.task = order.craft_task(job, c.pos);
        reservations::release_pending(world, job, id);
        if fixed { world.wake_bench_waiters(owner, job); }
    } else if let CitizenTask::CraftWork { elapsed, duration, .. } = &mut c.task {
        //保留订单已记录的制作进度，回位后由 prepare_craft 重新核对站位再续做。
        *elapsed = 0.0;
        *duration = 0.0;
    }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//拆台前区分还在送来的原料和台面已有的实物，保留订单供其他工作台接手。
pub(crate) fn release_workbench(world: &mut GameWorld, bench: u32) {
    for job in JobId::crafters(&world.resources) {
        let affected: Vec<_> = world.workshops[job.index()].orders.iter()
            .filter(|o| o.bench_id == Some(bench)).map(|o| (o.id, o.assigned_to, o.on_bench())).collect();
        for (id, assigned, started) in affected {
            if let Some(who) = assigned
                && let Some(i) = world.citizens.iter().position(|c| c.id == who && working_on(c.task, job, id))
            {
                station_lost(world, i, job, id, started);
            } else {
                return_supplies(world, job, id);
            }
        }
    }
}

//工匠离职、工位迁移或订单取消时，尚未消耗的材料和未取走的成品原样退还。
pub(crate) fn return_supplies(world: &mut GameWorld, job: JobId, id: u32) {
    reservations::release_pending(world, job, id);
    let Some(order) = world.workshops[job.index()].orders.iter_mut().find(|o| o.id == id) else {
        return;
    };
    let cell = order.supply_cell.take();
    let owner = order.owner;
    order.assigned_to = None;
    order.ingredient_wait = None;
    order.progress = 0.0;
    order.batch_seconds = None;
    order.sealed = false;
    let released = order.bench_id.take().is_some();
    order.laid = 0;
    let supplies = std::mem::take(&mut order.supplies);
    let products = std::mem::take(&mut order.products);
    for (_, key) in std::mem::take(&mut order.reserve_supplies) {
        *world.reserve_entry(owner, &key) += 1;
    }
    for item in supplies.into_iter().map(|(_, item)| item).chain(products) {
        drop_carried_for(world, cell.expect_text("sim.work_supplies.surface_material_downgraded"), item, Some(owner));
    }
    world.workshops[job.index()].retire(id);
    if released { world.wake_bench_waiters(owner, job); }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}
