use std::cmp::Reverse;
use glam::{IVec3, Vec3};
use crate::mining::{MINE_SIDES, MiningZone};
use crate::nav::FailureCooldowns;
use crate::{AnimState, CitizenTask, GameWorld, HeldTool};

//首次开工和连续作业都只需一轮挥镐。
pub(super) fn begin(world: &mut GameWorld, i: usize, zone_id: u32, cell: IVec3) {
    world.citizens[i].task = CitizenTask::MineWork {
        zone_id, cell, remaining: world.resources.construction_rules().mine_duration, swing_timer: 0.0,
    };
}

//任务中断时仅释放本人的目标。正常采完由地形变更通知所有相邻矿区。
pub(super) fn release(world: &mut GameWorld, zone_id: u32, cell: IVec3, cid: u32) {
    if let Some(zone) = world.mining_zones.iter_mut().find(|z| z.id == zone_id)
        && let Some(idx) = zone.pending_at(cell)
        && zone.cells[idx].reserved_by == Some(cid)
    {
        zone.release(idx);
    }
}

//到达和落镐时复核站位、矿区归属和预约，采完一格后优先留在同一矿区。
pub(super) fn advance(world: &mut GameWorld, i: usize, dt: f32, budget: &mut usize) {
    let worker = &world.citizens[i];
    let CitizenTask::MineWork { zone_id, cell, remaining, swing_timer } = worker.task else { return };
    if !worker.path.is_empty() {
        world.citizens[i].held_tool = Some(HeldTool::Pickaxe);
        return;
    }
    let (cid, owner, stand) = (worker.id, worker.work_player(), worker.cell_pos());
    let step = dt * worker.effective_work_speed(world) * worker.tool_speed(world, HeldTool::Pickaxe);
    if swing_timer == 0.0 || remaining <= step {
        if !world.mining_zones.iter().find(|z| z.id == zone_id && z.owner == owner && !z.paused)
            .and_then(|z| z.pending_at(cell).map(|idx| &z.cells[idx]))
            .is_some_and(|cut| cut.reserved_by == Some(cid))
        {
            super::interrupt_citizen_task(world, i, false);
            return;
        }
        if !world.can_mine_from(cell, stand) {
            retarget(world, i, budget);
            return;
        }
    }
    let pos = worker.pos;
    if remaining <= step {
        //路过的居民离开后接着落镐，保留本人的进度和预约。
        let top = cell + IVec3::Y;
        if world.citizens.iter().any(|c| !c.path.is_empty()
            && (c.cell_pos() == top || c.path.front() == Some(&top))) { return; }
        if !clear_exit(world, i, zone_id, cell) {
            if !world.citizens[i].path.is_empty() { return; }
            world.cooldowns.mark_failed(FailureCooldowns::pack_cell(4, cell), world.tick_count);
            retarget(world, i, budget);
            return;
        }
    }
    let diff = cell.as_vec3() + Vec3::splat(0.5) - pos;
    let worker = &mut world.citizens[i];
    worker.yaw = diff.x.atan2(diff.z);
    worker.held_tool = Some(HeldTool::Pickaxe);
    worker.set_anim(AnimState::Work, swing_timer == 0.0);
    worker.anim_time = (swing_timer + step) * world.resources.construction_rules().mine_speed;
    if remaining > step {
        worker.task = CitizenTask::MineWork { zone_id, cell, remaining: remaining - step, swing_timer: swing_timer + step };
        return;
    }
    world.complete_mine_voxel(cell, i);
    world.encounter_subject(i, crate::survival::TalkSubject::Mining);
    continue_mining(world, i, zone_id, budget);
}

//路径或落脚点被别的矿工改变时先在本矿区换位，不打断已经开始的撤离。
pub(super) fn retarget(world: &mut GameWorld, i: usize, budget: &mut usize) {
    let CitizenTask::MineWork { zone_id, cell, .. } = world.citizens[i].task else { return };
    release(world, zone_id, cell, world.citizens[i].id);
    world.citizens[i].path.clear();
    continue_mining(world, i, zone_id, budget);
}

//先把相邻工作交给现场矿工，没有合适工位时才释放名额。
fn continue_mining(world: &mut GameWorld, i: usize, zone_id: u32, budget: &mut usize) {
    let (cid, stand) = (world.citizens[i].id, world.citizens[i].cell_pos());
    if let Some((zone, idx, path)) = next_work(world, zone_id, stand, budget) {
        let next = world.mining_zones[zone].reserve(idx, cid);
        if let Some(path) = path { world.citizens[i].path = path.into(); }
        begin(world, i, zone_id, next);
    } else {
        let worker = &mut world.citizens[i];
        worker.held_tool = None;
        worker.task = CitizenTask::Idle;
        worker.idle_timer = 0.04;
    }
}

//最后一镐前让闲人挪开，挖断台阶或悬空通道时先检查退路。
fn clear_exit(world: &mut GameWorld, worker: usize, zone_id: u32, cell: IVec3) -> bool {
    let t = &world.terrain;
    let top = cell + IVec3::Y;
    if !t.is_walkable(top.x, top.y, top.z) { return true; }
    if let Some(i) = world.citizens.iter().position(|c| c.cell_pos() == top) {
        let c = &world.citizens[i];
        if matches!(c.task, CitizenTask::Idle) && !c.is_incapacitated()
            && c.work_player() == world.citizens[worker].work_player()
            && let Some(zone) = world.mining_zones.iter().find(|z| z.id == zone_id)
            && let Some(path) = crate::pathfinder::nearby_path(t, top,
                |_, p| (p - top).abs().max_element() <= 1,
                |p| p != top && stand_free(zone, p) && !world.citizens.iter().any(|other| other.cell_pos() == p))
        {
            world.citizens[i].path = path.into();
            world.citizens[i].task = CitizenTask::MoveTo;
        }
        return false;
    }
    if t.is_solid_support(cell.x, cell.y - 1, cell.z) && !t.is_ladder(top.x, top.y, top.z)
        && MINE_SIDES.iter().all(|d| !t.is_walkable(top.x + d.x, top.y + 1, top.z + d.z)) {
        return true;
    }
    let Some(zi) = world.mining_zones.iter().position(|z| z.id == zone_id) else { return false };
    let zone = &world.mining_zones[zi];
    let (min, max) = (zone.min, zone.max);
    let outside = |p: IVec3| p.x < min.x || p.z < min.z || p.x > max.x || p.z > max.z;
    let nearby = |p: IVec3| p.y >= min.y - 2 && p.y <= max.y + 3;
    for (i, c) in world.citizens.iter().enumerate() {
        let start = c.cell_pos();
        if outside(start) || !nearby(start) || !t.is_walkable(start.x, start.y, start.z) { continue; }
        if crate::pathfinder::nearby_path(t, start, |_, p| p != top && nearby(p), outside).is_some() { continue; }
        //原本就与出口隔绝的地下层不依赖此格，不阻止其他楼层施工。
        let Some(mut path) = crate::pathfinder::nearby_path(t, start, |_, p| nearby(p), outside) else { continue };
        if i == worker {
            //沿出口侧寻找能挥镐的位置，允许从最短退路绕到侧面的梯子或平台。
            let exit = *path.last().unwrap();
            let goals = world.mining_stand_goals(cell);
            let Some(mut turn) = crate::pathfinder::nearby_path(t, exit,
                |_, p| p != top && nearby(p) && p.x >= min.x - 2 && p.x <= max.x + 2
                    && p.z >= min.z - 2 && p.z <= max.z + 2,
                |p| stand_free(zone, p) && goals.contains(&p)) else {
                //先把矿工撤到安全侧，再从这一侧补梯，避免反复派回同一处断头路。
                let region = world.topology.region_of(exit);
                super::interrupt_citizen_task(world, i, false);
                world.citizens[i].path = path.into();
                world.citizens[i].task = CitizenTask::MoveTo;
                world.plan_mining_ladder(zi, region, Some((cell, exit)));
                return false;
            };
            if turn.first() == Some(&exit) { turn.remove(0); }
            path.extend(turn);
            world.citizens[i].path = path.into();
        } else if matches!(c.task, CitizenTask::MineWork { .. } | CitizenTask::Idle) && c.path.is_empty() {
            super::interrupt_citizen_task(world, i, false);
            world.citizens[i].path = path.into();
            world.citizens[i].task = CitizenTask::MoveTo;
        }
        return false;
    }
    true
}

//从最高处向下查四根邻柱。只查询待挖格索引，工作量与矿区总体积无关。
fn reachable(world: &GameWorld, zone: &MiningZone, stand: IVec3) -> Option<usize> {
    if stand.x < zone.min.x - 1 || stand.z < zone.min.z - 1
        || stand.x > zone.max.x + 1 || stand.z > zone.max.z + 1 { return None; }
    if !stand_free(zone, stand) { return None; }
    for dy in world.mine_heights().rev() {
        let y = stand.y + dy;
        if y < zone.min.y || y > zone.max.y { continue; }
        for side in MINE_SIDES {
            let cell = stand.with_y(y) + side;
            let Some(idx) = zone.pending_at(cell) else { continue };
            if zone.destination(idx) && available(world, zone, cell) && world.can_mine_from(cell, stand) { return Some(idx); }
        }
    }
    None
}

//原地已挖空时，预算内只搜索附近工位，较远目标交回普通派工。
fn next_work(world: &mut GameWorld, zone_id: u32, stand: IVec3, budget: &mut usize) -> Option<(usize, usize, Option<Vec<IVec3>>)> {
    let zi = world.mining_zones.iter().position(|z| z.id == zone_id && !z.paused)?;
    world.mining_zones[zi].prepare_faces(&world.terrain);
    let zone = &world.mining_zones[zi];
    if zone.exposed_indices.is_empty() { return None; }
    if let Some(idx) = reachable(world, zone, stand) { return Some((zi, idx, None)); }
    let range = i32::from(world.resources.construction_rules().mine_continue_distance);
    if *budget == 0 || range == 0 || !zone.destinations().iter().any(|&idx| available(world, zone, zone.cells[idx].cell)) { return None; }
    *budget -= 1;
    let path = crate::pathfinder::nearby_path(&world.terrain, stand,
        |_, p| (p - stand).length_squared() <= range * range,
        |p| p != stand && reachable(world, zone, p).is_some())?;
    if path.len() > range as usize { return None; }
    Some((zi, reachable(world, zone, *path.last()?)?, Some(path)))
}

//连挖和远处派工都尊重同一列的预约与最近一次失败。
fn available(world: &GameWorld, zone: &MiningZone, cell: IVec3) -> bool {
    zone.column_free(cell) && !world.cooldowns.is_cooling(FailureCooldowns::pack_cell(4, cell), world.tick_count)
}

//工位下方若正被另一人开挖，不再派人站上去。
fn stand_free(zone: &MiningZone, stand: IVec3) -> bool {
    zone.active.get(&glam::IVec2::new(stand.x, stand.z))
        .is_none_or(|&idx| zone.cells[idx].cell.y + 1 != stand.y)
}

//同一轮派工中，连通片内没有可达工位的矿区只查一次。
#[derive(Default)]
pub(super) struct MineSearch {
    unavailable: Vec<(usize, u32)>,
}

impl MineSearch {
    //先找最近可到的工位，在该位置优先挖最高一格，避免远处高坡抢走身边的矿工。
    pub(super) fn pick(&mut self, world: &mut GameWorld, owner: u8, start: IVec3, cid: u32)
        -> Option<(u32, IVec3, Vec<IVec3>)> {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::pick"));
        let region = world.topology.region_of(start);
        if region == 0 { return None; }
        let heights = world.mine_heights();
        let mut best = None;
        let mut rank = (i32::MAX, Reverse(i32::MIN), usize::MAX, usize::MAX);
        for zi in 0..world.mining_zones.len() {
            let rules = world.resources.construction_rules();
            let zone = &mut world.mining_zones[zi];
            if zone.owner != owner || zone.paused || zone.active.len() >= zone.worker_limit(rules)
                || zone.exposed_indices.is_empty() || self.unavailable.contains(&(zi, region)) { continue; }
            zone.prepare_faces(&world.terrain);
            let zone = &world.mining_zones[zi];
            if let Some(idx) = reachable(world, zone, start) {
                best = Some((zi, idx, vec![start]));
                break;
            }
            let mut needs_ladder = zone.active.is_empty();
            for (bound, chunk) in zone.nearby_faces(start, &heights) {
                if bound > rank.0 { break; }
                for &idx in chunk {
                    let cell = zone.cells[idx].cell;
                    //四根邻柱到工人的最短直线距离只作剪枝，最终以可达站位排序。
                    let delta = cell - start;
                    let (x, z) = (delta.x.abs(), delta.z.abs());
                    let dy = delta.y - delta.y.clamp(*heights.start(), *heights.end());
                    let lower = (x.max(z) - 1).pow(2) + x.min(z).pow(2) + dy * dy;
                    if (lower, Reverse(cell.y), zi, idx) >= rank { continue; }
                    if !available(world, zone, cell) {
                        needs_ladder = false;
                        continue;
                    }
                    let mut goals = world.mining_stand_goals(cell);
                    goals.retain(|&p| stand_free(zone, p) && world.topology.region_of(p) == region);
                    let Some(distance) = goals.iter().map(|&p| (p - start).length_squared()).min() else { continue };
                    let key = (distance, Reverse(cell.y), zi, idx);
                    if key < rank {
                        rank = key;
                        best = Some((zi, idx, goals));
                    }
                }
            }
            if best.is_none() {
                self.unavailable.push((zi, region));
                //冷却或等待另一名矿工不表示工位缺梯。
                if needs_ladder { world.plan_mining_ladder(zi, region, None); }
            }
        }
        let (zi, idx, goals) = best?;
        let zone = &mut world.mining_zones[zi];
        Some((zone.id, zone.reserve(idx, cid), goals))
    }
}
