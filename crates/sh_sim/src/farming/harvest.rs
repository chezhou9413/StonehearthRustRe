use glam::{IVec3, Vec3};

use super::{FarmPlotState, dispatch, work};
use crate::ai::JobCapabilities;
use crate::nav::FailureCooldowns;
use crate::pathfinder::{find_path, work_path};
use crate::scheduler::{drop_cells, fresh_food, place_owned_item};
use crate::work_supplies::placement;
use crate::{AnimState, CitizenTask, GameWorld, ResourceId, SimEvent};

//固定增产按旧有单株计数，比例增产在采收时按该株定义单独结算。
pub(crate) fn increment(world: &GameWorld, i: usize) -> u16 {
    let c = &world.citizens[i];
    let rules = &world.resources.farming;
    if world.job_benefits(c).harvest_bonus { rules.bonus_increment } else { 1 }
}

//收获篮按整轮结算经验，每株独立掉落附产物。枯株不再产出主产品。
pub(super) fn gather(world: &mut GameWorld, i: usize, plot_idx: usize, increment: u16) {
    let plot = &world.farm_plots[plot_idx];
    let (pos, owner, cell) = (plot.world_center(), plot.owner, plot.cell);
    let crop = match plot.state {
        FarmPlotState::Mature { crop, .. } | FarmPlotState::Withered { crop } => crop,
        _ => return,
    };
    let state = plot.state;
    let (quality, giant) = (plot.quality, plot.giant_scale != 1.0);
    let next = world.after_harvest(plot_idx, crop);
    world.crop_growth.replace(plot_idx, state, next);
    world.farm_plots[plot_idx].state = next;
    if !matches!(next, FarmPlotState::Renewing { .. }) { world.farm_plots[plot_idx].fertilizer = None; }
    world.farm_requests[owner as usize] = true;
    let crops = world.crops.clone();
    let def = crops.get(crop);
    if let Some(table) = &def.harvest_loot { world.drop_loot_table(owner, cell, table); }
    //每株都触发园艺爱好，清理枯株没有产物也不发新篮经验。
    crate::world_gameplay::traits::plant_contact(world, i);
    if matches!(state, FarmPlotState::Withered { .. }) { return; }
    if !world.resources.titles.harvest.is_empty() {
        let resources = world.resources.clone();
        if let Some(stat) = resources.titles.harvest.get(&def.uri) { world.record_stat(i, stat, 1); }
    }
    let kind = def.drop_resource;
    //巨型作物的额外满篮和特殊物品单独落地，普通采收量仍按职业专长装篮。
    if let Some(g) = def.giant.as_ref().filter(|_| giant) {
        let mut yields = Vec::new();
        for &(item, count) in &g.products {
            yields.extend(std::iter::repeat_n((item, quality), count as usize));
        }
        yields.extend(std::iter::repeat_n((kind, quality), g.count as usize));
        world.drop_gathered_items(owner, cell, yields);
        if !g.harvest_basket {
            world.award_crop_xp(i, crop);
            world.events.push(SimEvent::FarmCropHarvested { pos, crop, owner, citizen_id: world.citizens[i].id });
            return;
        }
    }
    let first = world.citizens[i].carrying.is_none();
    if first {
        let food = fresh_food(world, kind, quality);
        let c = &mut world.citizens[i];
        c.carrying = Some(kind);
        c.carrying_quality = quality;
        c.carrying_maker = None;
        c.carrying_component = None;
        c.carrying_voxels = 0;
        c.carrying_food = food;
        world.award_crop_xp(i, crop);
    } else {
        //同一篮始终保留其中最高的品质，后续普通作物不会降低施肥成果。
        let c = &mut world.citizens[i];
        if quality > c.carrying_quality {
            let curve = world.resources.modifiers.for_item(kind).food_shelf_life;
            c.carrying_food.rescale_expiry(world.tick_count, curve[c.carrying_quality as usize - 1], curve[quality as usize - 1]);
            c.carrying_quality = quality;
        }
    }
    let base = def.stacks_per_harvest;
    let extra = world.job_benefits(&world.citizens[i]).harvest_extra;
    let count = if extra > 0.0 {
        let low = f32::from(base) - 0.999;
        (low + world.next_rand_f32() * (f32::from(base) * extra + 0.999)).ceil() as u16
    } else if first { base } else { base.saturating_mul(increment) };
    let meta = &world.resources.get(kind).meta;
    let room = meta.max_stacks.saturating_sub(world.citizens[i].carrying_food.harvest_stacks);
    world.citizens[i].carrying_food.add_harvest(count.min(room), meta.food.as_ref());
    world.events.push(SimEvent::FarmCropHarvested { pos, crop, owner, citizen_id: world.citizens[i].id });
}

//下一次追加将超过容量时停手。没有堆叠组件的树苗一次只取一株。
pub(super) fn cannot_add(world: &GameWorld, i: usize, increment: u16) -> bool {
    let c = &world.citizens[i];
    c.carrying.is_some_and(|kind| {
        c.carrying_maker.is_some()
            || c.carrying_voxels > 0
            || c.carrying_food.harvest_stacks == 0
            || u32::from(c.carrying_food.harvest_stacks) + u32::from(increment)
                > u32::from(world.resources.get(kind).meta.max_stacks)
    })
}

//相邻作物采完后，尚有余量的篮子可带到有同类产物的下一块田继续采收。
fn another_field(world: &mut GameWorld, i: usize, budget: &mut usize) -> bool {
    let c = &world.citizens[i];
    let Some(carrying) = c.carrying else { return false };
    if !JobCapabilities::for_citizen(world, c).harvest_field {
        return false;
    }
    let (start, owner) = (c.cell_pos(), c.owner);
    let jobs = dispatch::FieldJobs::collect(world, Some((owner, carrying)));
    let Some((idx, kind, goals)) = dispatch::pick_field(world, c, &jobs) else {
        return false;
    };
    let amount = increment(world, i);
    if goals.contains(&start) {
        return work::begin(world, i, idx, kind, amount, Vec::new());
    }
    *budget -= 1;
    let Some(path) = work_path(world, Some(world.citizens[i].owner), start, &goals) else {
        let cell = world.farm_plots[idx].cell;
        world.cooldowns.mark_failed(FailureCooldowns::pack_cell(3, cell), world.tick_count);
        return false;
    };
    work::begin(world, i, idx, kind, amount, path)
}

//卸货避开水域、障碍和堆场，散货占格交给通用落物搜索核对。
fn clean_drop_cell(world: &GameWorld, cell: IVec3) -> bool {
    world.terrain.is_walkable(cell.x, cell.y, cell.z)
        && world.terrain.get(cell.x, cell.y, cell.z).is_air()
        && !world.is_plot_blocked_by_obstacle(cell)
        && !world.stockpile_lookup.contains_key(&cell)
}

//只有可以为本城搬运的居民才会把收获物带往货位。
fn can_deliver(world: &GameWorld, i: usize) -> bool {
    let c = &world.citizens[i];
    c.working_for.is_none() && c.hand_owner() == c.owner && !world.town(c.owner).town_alert
        && world.current_order(c).0 == crate::PartyOrder::None && JobCapabilities::for_citizen(world, c).haul
}

//不能直接送仓时才在田边寻找卸货位置，半篮留到下一轮决定去向。
pub(super) fn finish(world: &mut GameWorld, i: usize, full: bool, budget: &mut usize) {
    world.citizens[i].path.clear();
    if full && *budget > 0 && !can_deliver(world, i) {
        let span = u32::from(world.resources.farming.drop_radius) + 1;
        let start = world.citizens[i].cell_pos();
        let owner = world.citizens[i].hand_owner();
        let mut delta = || {
            let steps = (world.next_rand_u32() % span) as i32;
            if world.next_rand_f32() < 0.5 { -steps } else { steps }
        };
        let p = start + IVec3::new(delta(), 0, delta());
        let same_town = world.players.len() <= 1
            || world.territory_at(p.as_vec3() + Vec3::new(0.5, 0.0, 0.5)) == owner;
        if p != start && same_town && placement::ground_free(world, i, p) && world.topology.are_connected(start, p) {
            *budget -= 1;
            if let Some(path) = find_path(&world.terrain, start, p) { world.citizens[i].path = path.into(); }
        }
    }
    world.citizens[i].task = CitizenTask::DropHarvest { target: None };
    world.citizens[i].set_anim(AnimState::CarryIdle, true);
}

//拆田或紧急中断时立即交还手中作物，常规卸货通过放货任务执行。
pub(crate) fn put_down(world: &mut GameWorld, i: usize) {
    let (stand, front, owner) = {
        let c = &world.citizens[i];
        let stand = c.cell_pos();
        let front = stand + IVec3::new(c.yaw.sin().round() as i32, 0, c.yaw.cos().round() as i32);
        (stand, front, c.hand_owner())
    };
    let Some(item) = world.citizens[i].take_hand_cargo() else { return };
    //优先面前的空格，收获区拥挤时沿用通用落物搜索，归属始终跟随这篮收获。
    let center = if clean_drop_cell(world, front)
        && (world.players.len() <= 1 || world.territory_at(front.as_vec3() + Vec3::new(0.5, 0.0, 0.5)) == owner)
    { front } else { stand };
    let cell = drop_cells(world, center, 1, Some(owner)).first().copied().unwrap_or(stand);
    place_owned_item(world, item, cell, None, Some(owner));
}

//满篮后还有能接手的成熟作物时，农夫就近放下收获，留给搬运工入库。
fn more_to_reap(world: &GameWorld, i: usize) -> bool {
    let c = &world.citizens[i];
    if world.town(c.owner).inventory_full() || !JobCapabilities::for_citizen(world, c).farm { return false; }
    let start = c.cell_pos();
    dispatch::FieldJobs::unclaimed_harvest(world, c.owner).any(|p| {
        matches!(p.state, FarmPlotState::Mature { .. })
            && !world.cooldowns.is_cooling(FailureCooldowns::pack_cell(3, p.cell), world.tick_count)
            && !dispatch::reachable_stands(world, start, p.cell).is_empty()
    })
}

//半篮优先续收同类作物，收尾时再由有搬运权限的居民直接送仓。
pub(crate) fn step_drop(world: &mut GameWorld, i: usize, budget: &mut usize) -> Option<ResourceId> {
    let Some(kind) = world.citizens[i].carrying else {
        let c = &mut world.citizens[i];
        c.task = CitizenTask::Idle;
        c.idle_timer = 0.01;
        c.set_anim(AnimState::Idle, false);
        return None;
    };
    let full = cannot_add(world, i, increment(world, i));
    if !full && (*budget == 0 || another_field(world, i, budget)) {
        return None;
    }
    if can_deliver(world, i) && (!full || !more_to_reap(world, i)) { return Some(kind); }
    let target = placement::drop_target(world, i);
    world.citizens[i].task = CitizenTask::DropHarvest { target };
    crate::hauling::advance_loose(world, i, target, budget);
    None
}
