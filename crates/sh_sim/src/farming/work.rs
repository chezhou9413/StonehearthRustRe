use glam::IVec3;

use super::{FarmPlotCell, FarmPlotState, FarmWorkKind, harvest};
use crate::nav::FailureCooldowns;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::{interrupt_citizen_task, release_plot_lock};
use crate::{AnimState, CitizenTask, GameWorld, HeldTool, SimEvent};

//清障和采收争用同一名农夫时，优先保住临近枯萎的作物。
pub(crate) fn urgent(world: &GameWorld, p: &FarmPlotCell) -> bool {
    if !matches!(p.state, FarmPlotState::Mature { rot_remaining: Some(_), .. }) { return false; }
    world.crop_rot_hours(p, &world.growth_plan(p.owner))
        .is_some_and(|h| h <= world.resources.farming.urgent_rot_hours)
}

//先抢收，再采摘其余成熟作物、清理枯株和整地播种。
pub(super) fn work_priority(
    world: &GameWorld, p: &FarmPlotCell, kind: FarmWorkKind, plan: &super::forecast::GrowthPlan<'_>,
) -> (u8, f32) {
    if kind != FarmWorkKind::Harvest {
        return (3, 0.0);
    }
    match p.state {
        FarmPlotState::Mature { .. } => match world.crop_rot_hours(p, plan) {
            Some(hours) if hours <= world.resources.farming.urgent_rot_hours => (0, hours),
            _ => (1, 0.0),
        },
        FarmPlotState::Withered { .. } => (2, 0.0),
        _ => (3, 0.0),
    }
}

//农活需站在目标正交邻格或同格，高度差不超过一格。
pub(super) fn within_reach(stand: IVec3, target: IVec3) -> bool {
    let delta = (stand - target).abs();
    stand == target || (delta.x + delta.z == 1 && delta.y <= 1)
}

//改种和撤田会主动取消播种任务，只需在开工和落种时查选种记录。
fn sowing_crop(world: &GameWorld, p: &FarmPlotCell) -> Option<sh_assets::defs::CropId> {
    let index = world.farm_zones.binary_search_by_key(&p.zone_id, |z| z.id).ok()?;
    let zone = &world.farm_zones[index];
    zone.sowing_crop(world).filter(|_| zone.owner == p.owner)
}

//检查地块归属、土壤和篮中余量。
fn available(world: &GameWorld, p: &FarmPlotCell, i: usize, kind: FarmWorkKind, increment: u16) -> bool {
    let c = &world.citizens[i];
    if p.owner != c.owner { return false; }
    match (kind, p.state) {
        (FarmWorkKind::Till, FarmPlotState::Untilled) =>
            c.carrying.is_none() && p.soil_block(world).is_none(),
        (FarmWorkKind::Plant, FarmPlotState::TilledEmpty) =>
            c.carrying.is_none() && !p.is_furrow && p.soil_block(world).is_none(),
        (FarmWorkKind::Harvest, FarmPlotState::Mature { crop, .. }) =>
            (c.carrying.is_some() || !world.town(c.owner).inventory_full())
                && !harvest::cannot_add(world, i, {
                    let base = world.crops.get(crop).stacks_per_harvest;
                    let extra = world.job_benefits(c).harvest_extra;
                    if extra > 0.0 { (f32::from(base) * (1.0 + extra)).ceil() as u16 }
                    else { base.saturating_mul(increment) }
                })
                && world.farm_zones.binary_search_by_key(&p.zone_id, |z| z.id)
                    .is_ok_and(|idx| !world.farm_zones[idx].keeps_crop(p.state))
                && c.carrying.is_none_or(|id| id == world.crops.get(crop).drop_resource),
        (FarmWorkKind::Harvest, FarmPlotState::Withered { .. }) => c.carrying.is_none(),
        _ => false,
    }
}

//能在原地翻土或播种就先做完。已有工人到位、快到了或正在挥锄时不转派。
fn tend_here(world: &mut GameWorld, i: usize, zone: u32, kind: FarmWorkKind, increment: u16) -> bool {
    let start = world.citizens[i].cell_pos();
    let mut best = None;
    for idx in super::plot_indices(&world.farm_plots, zone) {
        let p = &world.farm_plots[idx];
        if !within_reach(start, p.cell) { continue; }
        let next = match p.state {
            FarmPlotState::Untilled => FarmWorkKind::Till,
            FarmPlotState::TilledEmpty if !p.is_furrow => FarmWorkKind::Plant,
            _ => continue,
        };
        let rank = (p.reserved_by.is_some(), next != kind, start != p.cell);
        if best.is_some_and(|(key, _, _, _)| key <= rank) || !available(world, p, i, next, increment)
            || (next == FarmWorkKind::Plant && sowing_crop(world, p).is_none()) { continue; }
        let previous = if let Some(id) = p.reserved_by {
            //只接手同城尚在远处赶路的预约，不动采收、施肥和本轮尚未提交的派工。
            let Some(other) = world.citizens.iter().position(|c| c.id == id && c.owner == p.owner
                && c.path.len() > 2 && !within_reach(c.cell_pos(), p.cell)
                && matches!(c.task, CitizenTask::FarmWork { plot_idx, kind, elapsed: 0.0, .. }
                    if plot_idx == idx && kind == next)) else { continue };
            Some(other)
        } else { None };
        best = Some((rank, idx, next, previous));
    }
    let Some((_, idx, next, previous)) = best else { return false };
    if let Some(other) = previous { interrupt_citizen_task(world, other, false); }
    begin(world, i, idx, next, increment, Vec::new())
}

//在同一工作层内按步数限制寻找下一格，只预约实际到达的目标。
fn continue_row(world: &mut GameWorld, i: usize, zone: u32, kind: FarmWorkKind, increment: u16,
                budget: &mut usize) -> bool {
    if kind != FarmWorkKind::Harvest && tend_here(world, i, zone, kind, increment) { return true; }
    let start = world.citizens[i].cell_pos();
    let steps = i32::from(world.resources.farming.row_steps);
    let plan = world.growth_plan(world.citizens[i].owner);
    let mut best_here: Option<(usize, (u8, f32))> = None;
    let mut best_remote: Option<(u8, f32)> = None;
    let mut stands = Vec::new();
    let mut plots = Vec::new();
    for idx in super::plot_indices(&world.farm_plots, zone) {
        let p = &world.farm_plots[idx];
        if p.reserved_by.is_some() || (p.cell - start).abs().max_element() > steps + 1
            || (kind != FarmWorkKind::Harvest && within_reach(start, p.cell))
            || !available(world, p, i, kind, increment) { continue; }
        let prio = work_priority(world, p, kind, &plan);
        if best_here.is_some_and(|(_, best)| prio >= best) { continue; }
        let cooling = world.cooldowns.is_cooling(FailureCooldowns::pack_cell(3, p.cell), world.tick_count);
        if !within_reach(start, p.cell) && (cooling || best_remote.is_some_and(|best| prio > best)) {
            continue;
        }
        for stand in super::dispatch::reachable_stands(world, start, p.cell) {
            if stand == start {
                best_here = Some((idx, prio));
                break;
            }
            if cooling || (stand - start).abs().max_element() > steps {
                continue;
            }
            if let Some(best) = best_remote {
                if prio > best { continue; }
                if prio < best {
                    stands.clear();
                    plots.clear();
                    best_remote = Some(prio);
                }
            } else {
                best_remote = Some(prio);
            }
            stands.push(stand);
            plots.push(idx);
        }
    }
    if let Some((here_idx, here_prio)) = best_here
        && best_remote.is_none_or(|remote_prio| here_prio <= remote_prio)
    {
        return begin(world, i, here_idx, kind, increment, Vec::new());
    }
    if !stands.is_empty() && *budget > 0 {
        *budget -= 1;
        if let Some(path) = find_path_to_any(&world.terrain, start, &stands) {
            if path.len() <= steps as usize
                && let Some(last) = path.last()
                && let Some(at) = stands.iter().position(|s| s == last)
            {
                return begin(world, i, plots[at], kind, increment, path);
            }
        } else {
            //同一株可能有多个落脚点，只记一次失败。
            plots.dedup();
            for &idx in &plots {
                let cell = world.farm_plots[idx].cell;
                world.cooldowns.mark_failed(FailureCooldowns::pack_cell(3, cell), world.tick_count);
            }
        }
    }
    best_here.is_some_and(|(here_idx, _)| begin(world, i, here_idx, kind, increment, Vec::new()))
}

//每轮连续采收在开工时确定增产专长，中途升级从下一轮生效。
pub(crate) fn begin(world: &mut GameWorld, i: usize, plot_idx: usize, kind: FarmWorkKind,
                    increment: u16, path: Vec<IVec3>) -> bool {
    let cid = world.citizens[i].id;
    let valid = world.farm_plots.get(plot_idx).is_some_and(|p| {
        p.reserved_by.is_none_or(|id| id == cid) && available(world, p, i, kind, increment)
            && (kind != FarmWorkKind::Plant || sowing_crop(world, p).is_some())
    });
    if !valid {
        release_plot_lock(&mut world.farm_plots, plot_idx, cid);
        return false;
    }
    if let CitizenTask::FarmWork { plot_idx: prev, .. } = world.citizens[i].task && prev != plot_idx {
        release_plot_lock(&mut world.farm_plots, prev, cid);
    }
    world.farm_plots[plot_idx].reserved_by = Some(cid);
    let c = &mut world.citizens[i];
    c.path = path.into();
    c.held_tool = None;
    c.task = CitizenTask::FarmWork { plot_idx, kind, elapsed: 0.0, increment };
    true
}

//地块失效或脱位时释放本人预约，手中已有作物转入转田或卸货。
fn abort_work(world: &mut GameWorld, i: usize, plot_idx: usize, cid: u32, increment: u16, budget: &mut usize) {
    if world.citizens[i].carrying.is_some() {
        release_plot_lock(&mut world.farm_plots, plot_idx, cid);
        world.citizens[i].held_tool = None;
        let full = harvest::cannot_add(world, i, increment);
        harvest::finish(world, i, full, budget);
    } else {
        interrupt_citizen_task(world, i, false);
    }
}

//下一格被堵时为当前农活重寻站位，预算不足保留原任务，仅真实断路时记失败冷却。
pub(crate) fn reroute(world: &mut GameWorld, i: usize, budget: &mut usize) {
    let CitizenTask::FarmWork { plot_idx, kind, increment, .. } = world.citizens[i].task else { return };
    let cid = world.citizens[i].id;
    let Some(cell) = world.farm_plots.get(plot_idx).filter(|p| {
        p.reserved_by == Some(cid) && available(world, p, i, kind, increment)
    }).map(|p| p.cell) else {
        abort_work(world, i, plot_idx, cid, increment, budget);
        return;
    };
    let start = world.citizens[i].cell_pos();
    if within_reach(start, cell) {
        world.citizens[i].path.clear();
        return;
    }
    if *budget == 0 {
        return;
    }
    let goals = super::dispatch::reachable_stands(world, start, cell);
    if !goals.is_empty() {
        *budget -= 1;
        if let Some(path) = crate::pathfinder::work_path(world, start, &goals) {
            world.citizens[i].path = path.into();
            return;
        }
    }
    world.cooldowns.mark_failed(FailureCooldowns::pack_cell(3, cell), world.tick_count);
    abort_work(world, i, plot_idx, cid, increment, budget);
}

//到达后面向田块完成一次动作，结算完成后决定是否继续当前一轮工作。
pub(crate) fn advance(world: &mut GameWorld, i: usize, dt: f32, budget: &mut usize) {
    let CitizenTask::FarmWork { plot_idx, kind, elapsed, increment } = world.citizens[i].task else { return };
    let cid = world.citizens[i].id;
    let stand = world.citizens[i].cell_pos();
    let Some(p) = world.farm_plots.get(plot_idx).filter(|p|
        p.reserved_by == Some(cid) && available(world, p, i, kind, increment)) else {
        abort_work(world, i, plot_idx, cid, increment, budget);
        return;
    };
    let (pos, cell, zone, owner) = (p.world_center(), p.cell, p.zone_id, p.owner);
    if !within_reach(stand, cell) {
        world.cooldowns.mark_failed(FailureCooldowns::pack_cell(3, cell), world.tick_count);
        abort_work(world, i, plot_idx, cid, increment, budget);
        return;
    }
    let worker = &mut world.citizens[i];
    let harvesting = kind == FarmWorkKind::Harvest;
    let anim = if harvesting { AnimState::Fiddle } else { AnimState::Hoe };
    if elapsed == 0.0 || worker.anim_state != anim {
        crate::work_supplies::face(worker, pos);
        worker.set_anim(anim, true);
        worker.anim_time = elapsed;
        if !harvesting && elapsed == 0.0 {
            world.events.push(SimEvent::FarmHoeSwing {
                pos: worker.pos, yaw: worker.yaw, race: worker.race, same_cell: stand == cell,
            });
        }
    }
    worker.held_tool = (!harvesting).then_some(HeldTool::Hoe);
    let elapsed = elapsed + dt;
    let duration = world.resources.farming.duration(harvesting);
    if elapsed < duration {
        worker.task = CitizenTask::FarmWork { plot_idx, kind, elapsed, increment };
        return;
    }
    world.farm_plots[plot_idx].reserved_by = None;
    worker.held_tool = None;
    match kind {
        FarmWorkKind::Till => {
            world.clear_surface_grass_to_dirt(cell);
            let plot = &mut world.farm_plots[plot_idx];
            plot.state = if plot.is_furrow { FarmPlotState::TilledFurrow } else { FarmPlotState::TilledEmpty };
            if !plot.is_furrow { world.farm_requests[owner as usize] = true; }
            world.events.push(SimEvent::FarmSoilTilled { pos });
        }
        FarmWorkKind::Plant => {
            if let Some(crop) = sowing_crop(world, &world.farm_plots[plot_idx]) {
                world.sow_plot(plot_idx, crop, world.citizens[i].job_level);
                world.record_stat(i, "job_activities/farmer_plants", 1);
                if world.citizens[i].job_level <= 2 { world.award_job_action(i, "base_exp_per_plant"); }
                world.events.push(SimEvent::FarmCropPlanted { pos, crop });
                crate::world_gameplay::traits::plant_contact(world, i);
            }
        }
        FarmWorkKind::Harvest => harvest::gather(world, i, plot_idx, increment),
    }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    let full = harvest::cannot_add(world, i, increment);
    if !full && continue_row(world, i, zone, kind, increment, budget) { return; }
    if world.citizens[i].carrying.is_some() {
        harvest::finish(world, i, full, budget);
    } else {
        world.citizens[i].task = CitizenTask::Idle;
        world.citizens[i].idle_timer = 0.01;
    }
}
