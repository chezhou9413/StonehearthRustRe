mod labor;
mod recall;

use std::collections::{BTreeSet, HashSet};

use glam::{IVec3, Vec3};
use rayon::prelude::*;
use sh_assets::defs::ResourceId;

use crate::ai::JobCapabilities;
use crate::build_scheduler::{
    release_build_lock,
    rooftop_evacuation_goals, step_citizen_build_work,
};
use crate::building::BuildWorkKind;
use crate::entity::{AnimState, CitizenTask, HeldTool};
use crate::farming::{FarmPlotCell, FarmWorkKind, dispatch as fields, harvest as farm_harvest, work as farm_work};
use crate::entity::HaulSource;
use crate::hauling::{self, HaulOffers, is_container_slot, reroute_cargo, reserved_destination};
use crate::jobs::JobId;
use crate::mining::mining_stand_goals;
use crate::nav::FailureCooldowns;
use crate::pathfinder::{find_path, find_path_to_any};
use crate::resources::{DroppedItem, HarvestNode, SimEvent};
use crate::storage::CarriedItem;
use crate::voxel_world::VoxelWorld;
use crate::world::GameWorld;

const MINE_SWING: f32 = 24.0 / (30.0 * 2.0);

enum PendingAssignment {
    HaulPickup {
        citizen_idx: usize,
        source: HaulSource,
        slot_idx: usize,
        start: IVec3,
        goals: Vec<IVec3>,
    },
    HaulDeliver {
        citizen_idx: usize,
        start: IVec3,
        goals: Vec<IVec3>,
    },
    Harvest {
        citizen_idx: usize,
        node_id: u32,
        start: IVec3,
        goals: Vec<IVec3>,
    },
    FarmWork {
        citizen_idx: usize,
        plot_idx: usize,
        kind: FarmWorkKind,
        start: IVec3,
        goals: Vec<IVec3>,
    },
    BuildWork {
        citizen_idx: usize,
        kind: BuildWorkKind,
        target_pos: Vec3,
        start: IVec3,
        goals: Vec<IVec3>,
    },
    MineWork {
        citizen_idx: usize,
        zone_id: u32,
        cell: IVec3,
        start: IVec3,
        goals: Vec<IVec3>,
    },
    TrapPatrol {
        citizen_idx: usize,
        zone_id: u32,
        cell: IVec3,
        survey: bool,
        start: IVec3,
        goals: Vec<IVec3>,
    },
    EvacuateRoof {
        citizen_idx: usize,
        start: IVec3,
        goals: Vec<IVec3>,
    },
    RunToSafety {
        citizen_idx: usize,
        start: IVec3,
        goals: Vec<IVec3>,
    },
    Patrol {
        citizen_idx: usize,
        start: IVec3,
        goal: IVec3,
        leader: u32,
    },
    Wander {
        citizen_idx: usize,
        start: IVec3,
        goal: IVec3,
        next_wait: f32,
        fire: Option<u32>,
    },
}

impl PendingAssignment {
    //并行批次按派工时的居民编号统计路径耗时。
    fn worker(&self) -> usize {
        match *self {
            Self::HaulPickup { citizen_idx, .. } | Self::HaulDeliver { citizen_idx, .. }
            | Self::Harvest { citizen_idx, .. } | Self::FarmWork { citizen_idx, .. }
            | Self::BuildWork { citizen_idx, .. } | Self::MineWork { citizen_idx, .. }
            | Self::TrapPatrol { citizen_idx, .. } | Self::EvacuateRoof { citizen_idx, .. }
            | Self::RunToSafety { citizen_idx, .. } | Self::Patrol { citizen_idx, .. }
            | Self::Wander { citizen_idx, .. } => citizen_idx,
        }
    }
}

//推进居民的移动、采集、农作、运输和并行寻路。
pub fn step_citizens_and_jobs(
    world: &mut GameWorld,
    dt: f32,
    pathfind_budget: &mut usize,
    failed_this_frame: &mut [bool],
) {
    let _timing = sh_assets::profile::subsystem("居民调度", concat!(module_path!(), "::step_citizens_and_jobs"));
    //取走家具会重排仓柜下标，统一寻路时再从居民任务读取当前货位。
    let mut deliver_path_requests: Vec<usize> = Vec::new();
    let mut stranded_cargo = Vec::new();
    let mut idle_citizens: Vec<usize> = Vec::new();
    let mut wander_candidates: Vec<usize> = Vec::new();
    let mut destroyed_nodes = BTreeSet::new();

    for i in 0..world.citizens.len() {
        let _resident = sh_assets::profile::citizen(world.citizens[i].id, "移动与执行");
        //本步未继续站岗时结清上一段，接敌、撤令和离开守卫点都走这里。
        if world.citizens[i].melee.post_tick.is_some_and(|tick| tick != world.tick_count) {
            world.finish_protection(i);
        }
        let previous_time = world.citizens[i].anim_time;
        //拉弓和防御由战斗时钟推进，避免重复走过起手帧。
        if !world.citizens[i].anim_state.is_bow_action() && !world.citizens[i].anim_state.is_defense() {
            world.citizens[i].anim_time += dt;
        }
        world.citizens[i].prev_anim_time += dt;
        world.citizens[i].anim_blend = (world.citizens[i].anim_blend + dt / 0.14).min(1.0);

        //缠绕期间由触手控制姿势，放开后再恢复常规任务。
        if world.campaigns.titan.snared(world.citizens[i].id) { continue; }
        if world.citizens[i].buffs.has(crate::buffs::BuffKind::Lightning)
            && !world.citizens[i].is_incapacitated()
        {
            world.citizens[i].set_anim(AnimState::CombatHit, false);
            continue;
        }
        let citizen = &world.citizens[i];
        if citizen.is_incapacitated() || (citizen.anim_state.is_defense() && citizen.attack_cd > 0.0)
            || matches!(citizen.task, CitizenTask::Sleep { .. } | CitizenTask::AwaitExit { .. } | CitizenTask::Fight { .. })
            || (matches!(citizen.task, CitizenTask::Eat { .. }) && citizen.path.is_empty())
        {
            continue;
        }
        // 警戒中断所有非救援/非转职/非奔赴安全点的作业与休憩，立刻放下货物撤回营地旗帜
        if world.town(world.citizens[i].owner).town_alert
            && citizen.responds_to_alert(world)
            && !matches!(
                citizen.task,
                CitizenTask::Idle
                    | CitizenTask::MoveTo
                    | CitizenTask::Panic { .. }
                    | CitizenTask::DepartTown { .. }
                    | CitizenTask::Teleport { .. }
                    | CitizenTask::Rescue { .. }
                    | CitizenTask::CollectTool(_)
                    | CitizenTask::Promoting { .. }
                    | CitizenTask::Fight { .. }
            )
        {
            interrupt_citizen_task(world, i, false);
            crate::survival_tasks::drop_held_item_now(world, i);
        }

        //换队、领队离岗和暂停本职都会终止途中值勤。
        if let CitizenTask::PatrolDuty { leader } = world.citizens[i].task
            && !world.patrol_active(&world.citizens[i], leader)
        {
            interrupt_citizen_task(world, i, false);
            continue;
        }

        //先复核治疗任务，寻路成功后仍沿用居民的移动、地形和碰撞逻辑。
        if matches!(world.citizens[i].task, CitizenTask::ClericCare { .. })
            && world.step_cleric_visit(i, previous_time, pathfind_budget) { continue; }

        //在移动前核对宠物和牧场动物的互动记录，放归、长大或避险后停止会合。
        if let CitizenTask::PetChat { pet_id } = world.citizens[i].task {
            let friend = world.citizens[i].id;
            if !world.wild_critters.iter().any(|w| w.id == pet_id && w.pet.is_some_and(|p| p.chatting_with(friend)))
                && !world.livestock.iter().any(|a| a.id == pet_id && a.chatting_with(friend)) {
                interrupt_citizen_task(world, i, false);
            }
        }
        let c = &world.citizens[i];
        if c.picking_supply() || (c.placing_fixture() && c.anim_time < crate::work_supplies::TRANSFER_TIME) {
            continue;
        }
        //正在沿路径行走，支持高倍速跨多格推进、浅水减速与碰撞复检。
        if !world.citizens[i].path.is_empty() {
            if let CitizenTask::Harvest { node_id, .. } = world.citizens[i].task
                && world.reserved_harvest(node_id, &world.citizens[i]).is_none()
            {
                interrupt_citizen_task(world, i, false);
                continue;
            }
            world.citizens[i].held_tool = None;
            let cur_cell = world.citizens[i].cell_pos();
            let water_mult = if world.terrain.is_deep_water_swim(cur_cell.x, cur_cell.y, cur_cell.z) {
                0.35
            } else if world.terrain.is_shallow_water_stand(cur_cell.x, cur_cell.y, cur_cell.z) {
                0.6
            } else if world.terrain.is_road(cur_cell.x, cur_cell.y, cur_cell.z) {
                // 原版道路提速 +20%，巧思之旗将道路加成放大 3 倍（+60%）
                1.0 + 0.20 * world.town(world.citizens[i].owner).road_speed_bonus_mult()
            } else {
                1.0
            };
            let banner_mult = world.campaigns.move_speed_mult();
            //原版庆祝状态在动作之间慢步移动。
            let pace = match world.citizens[i].task {
                CitizenTask::Celebrate { round: 1.., .. } => world.resources.construction_rules().completion.walk_speed,
                CitizenTask::Farewell { .. } => 0.8,
                _ => 1.0,
            };
            let thorn_mult = world.bramble_pace(world.citizens[i].pos);
            let c = &world.citizens[i];
            let mut speed = c.effective_move_speed(world);
            let lead_speed = match c.task {
                CitizenTask::AnimalWork(work) => work.lead_speed(world, c),
                _ => None,
            };
            if let Some(limit) = lead_speed { speed = speed.min(limit); }
            let mut rem_step = speed * water_mult * banner_mult * pace * thorn_mult * dt;
            let mut aborted = false;
            let mut climb_dir = 0i32;

            while rem_step > 1e-4 {
                let Some(&next_cell) = world.citizens[i].path.front() else {
                    break;
                };
                if !world.terrain.is_walkable(next_cell.x, next_cell.y, next_cell.z) {
                    match world.citizens[i].task {
                        CitizenTask::SeekFood { .. } => crate::survival_tasks::reroute_meal(world, i),
                        CitizenTask::FarmWork { .. } => farm_work::reroute(world, i, pathfind_budget),
                        CitizenTask::AnimalWork(work) if work.fetching_feed() => {
                            crate::animal_work::reroute_feed(world, i, pathfind_budget);
                        }
                        CitizenTask::TendPasture { .. } => crate::animal_work::reroute_feed(world, i, pathfind_budget),
                        //空地途中封路时撤回落点预约，保留手中和背包内的物资。
                        CitizenTask::DropHarvest { .. } => {
                            let c = &mut world.citizens[i];
                            c.path.clear();
                            c.task = CitizenTask::DropHarvest { target: None };
                        }
                        CitizenTask::HaulLoose { .. } => {
                            let c = &mut world.citizens[i];
                            c.path.clear();
                            c.task = CitizenTask::HaulLoose { target: None };
                        }
                        CitizenTask::SeekBed { .. } => crate::survival_tasks::reroute_bed(world, i),
                        CitizenTask::Eat { .. } => crate::world_gameplay::dining::reseat(world, i),
                        CitizenTask::Rescue { .. } => crate::survival_tasks::reroute_rescue(world, i),
                        CitizenTask::HealPatient { .. } => crate::survival_tasks::reroute_medic(world, i),
                        CitizenTask::ClericCare { .. } => world.citizens[i].path.clear(),
                        CitizenTask::CollectTool(_) => world.reroute_promotion(i),
                        CitizenTask::ModWork { activity, .. } => activity.reroute(world, i),
                        CitizenTask::WorkSupply(trip) => trip.reroute(world, i),
                        CitizenTask::CraftDelivery(dest) => dest.reroute(world, i),
                        //先保留整趟预约，下一次推进会重新找合法取件或交付站位。
                        CitizenTask::HaulPickup { .. } | CitizenTask::HaulDeliver { .. } => world.citizens[i].path.clear(),
                        CitizenTask::PickingUp { slot_idx, .. } | CitizenTask::PuttingDown { slot_idx, .. } => {
                            hauling::reroute(world, i, slot_idx);
                        }
                        CitizenTask::CraftWork { job, order_id, .. } => {
                            crate::work_supplies::reroute_bench(world, i, job, order_id);
                        }
                        CitizenTask::BuildWork { kind: BuildWorkKind::BuildVoxel { .. }
                            | BuildWorkKind::PlaceSiteFixture { .. } | BuildWorkKind::BuildStandaloneFurniture { .. }, .. } => {
                            world.citizens[i].path.clear();
                        }
                        _ => interrupt_citizen_task(world, i, true),
                    }
                    world.citizens[i].idle_timer = 0.2;
                    aborted = true;
                    break;
                }

                let target = Vec3::new(
                    next_cell.x as f32 + 0.5,
                    next_cell.y as f32,
                    next_cell.z as f32 + 0.5,
                );
                let delta = target - world.citizens[i].pos;
                let flat_dist = Vec3::new(delta.x, 0.0, delta.z).length();
                // 使用连续垂直位移而非四舍五入格坐标判定爬梯，消除过半格时 Climb 与 CarryWalk 反复横跳抽搐
                let is_vertical_climb = delta.y.abs() > 1e-4 && flat_dist <= 0.15;
                if is_vertical_climb {
                    climb_dir = if delta.y > 0.0 { 1 } else { -1 };
                    let probe = IVec3::new(next_cell.x, world.citizens[i].pos.y.floor() as i32, next_cell.z);
                    if let Some(normal) = world.ladder_normal_at(probe).or_else(|| world.ladder_normal_at(next_cell)) {
                        // 攀爬动画骨骼向局部 -Z 偏移站在梯外，朝向必须对准墙面（-normal）
                        let desired_yaw = (-normal.x as f32).atan2(-normal.y as f32);
                        world.citizens[i].yaw =
                            lerp_angle(world.citizens[i].yaw, desired_yaw, (dt * 16.0).min(1.0));
                    }
                } else if flat_dist > 1e-4 {
                    climb_dir = 0;
                    let desired_yaw = delta.x.atan2(delta.z);
                    world.citizens[i].yaw =
                        lerp_angle(world.citizens[i].yaw, desired_yaw, (dt * 11.0).min(1.0));
                }

                let dist = delta.length();
                if dist <= rem_step {
                    world.citizens[i].pos = target;
                    world.citizens[i].path.pop_front();
                    rem_step -= dist;
                } else {
                    world.citizens[i].pos += (delta / dist) * rem_step;
                    rem_step = 0.0;
                }
            }

            if !aborted {
                //值勤随实际行走结算，不依赖城内是否还有伤员或敌人。
                let patrolling = matches!(world.citizens[i].task, CitizenTask::PatrolDuty { .. });
                if patrolling {
                    world.accrue_protection(i, false);
                    if world.citizens[i].path.is_empty() { world.finish_patrol_leg(i); }
                }
                if let CitizenTask::Rescue { target_citizen_id, stage: 1, .. } = world.citizens[i].task {
                    let (cid, pos, yaw) = (world.citizens[i].id, world.citizens[i].pos, world.citizens[i].yaw);
                    if let Some(patient) = world.citizens.iter_mut().find(|c| c.id == target_citizen_id
                        && c.is_incapacitated() && c.rescue_reserved_by == Some(cid))
                    {
                        patient.pos = pos;
                        patient.yaw = yaw;
                    } else {
                        interrupt_citizen_task(world, i, false);
                        continue;
                    }
                }
                let cur_cell = world.citizens[i].cell_pos();
                let swimming = world.terrain.is_deep_water_swim(cur_cell.x, cur_cell.y, cur_cell.z);
                let panicking = matches!(world.citizens[i].task, CitizenTask::Panic { cower: false, .. });
                let walk_anim = if climb_dir > 0 {
                    AnimState::ClimbUp
                } else if climb_dir < 0 {
                    AnimState::ClimbDown
                } else if swimming {
                    AnimState::Swim
                } else if world.citizens[i].carrying.is_some() || world.citizens[i].carrying_reserve.is_some()
                    || matches!(world.citizens[i].task, CitizenTask::Rescue { stage: 1, .. }
                        | CitizenTask::CraftDelivery(_) | CitizenTask::Eat { .. })
                {
                    AnimState::CarryWalk
                } else if panicking {
                    AnimState::Panic
                } else if patrolling || lead_speed.is_some() {
                    AnimState::PatrolWalk
                } else if world.town(world.citizens[i].owner).town_alert || world.citizens[i].job.is_combat() && !world.hostiles.is_empty() {
                    AnimState::Run
                } else {
                    AnimState::Walk
                };
                world.citizens[i].set_anim(walk_anim, false);
            }
            continue;
        }

        // 脚手架/矿道支撑消失致居民悬空时，仅向正下方扫描最近实心面落脚，严禁调用 surface_y 穿墙瞬移至山顶
        let cur_c = world.citizens[i].cell_pos();
        if !world.terrain.is_ladder(cur_c.x, cur_c.y, cur_c.z)
            && !world.terrain.is_solid_support(cur_c.x, cur_c.y - 1, cur_c.z)
        {
            let mut landed = false;
            for wy in (1..cur_c.y).rev() {
                if world.terrain.is_solid_support(cur_c.x, wy - 1, cur_c.z)
                    && !world.terrain.is_blocked(cur_c.x, wy, cur_c.z)
                {
                    world.citizens[i].pos.y = wy as f32;
                    landed = true;
                    break;
                }
            }
            if !landed {
                // 下方无支撑（极端悬崖/深坑）时在周围 3 格内找最近同层附近可行走脱困点
                'unstick: for r in 1..=3i32 {
                    for dz in -r..=r {
                        for dx in -r..=r {
                            for dy in [0, -1, 1, -2, 2] {
                                let nx = cur_c.x + dx;
                                let ny = cur_c.y + dy;
                                let nz = cur_c.z + dz;
                                if world.terrain.is_walkable(nx, ny, nz) {
                                    world.citizens[i].pos = Vec3::new(nx as f32 + 0.5, ny as f32, nz as f32 + 0.5);
                                    break 'unstick;
                                }
                            }
                        }
                    }
                }
            }
        }

        let task = world.citizens[i].task;
        match task {
            CitizenTask::ModWork { slot, remaining, activity } =>
                activity.advance(world, i, slot, remaining, pathfind_budget),
            CitizenTask::Teleport { cell, duration } => {
                if world.citizens[i].anim_time >= duration { world.finish_teleport(i, cell); }
            }
            CitizenTask::LightFire(job) => job.step(world, i, pathfind_budget),
            CitizenTask::AdmireFire { pit, seat } => {
                if crate::firepit::rest_by_fire(world, i, pit, seat) { idle_citizens.push(i); }
            }
            CitizenTask::Pray { statue, action, played } => {
                crate::world_gameplay::prayer::perform(world, i, statue, action, played);
            }
            CitizenTask::PetChat { .. } => {}
            CitizenTask::VictoryParty { next } => world.join_victory_party(i, next),
            CitizenTask::Farewell { next } => world.join_farewell(i, next, pathfind_budget),
            CitizenTask::DepartTown { .. } => world.citizens[i].set_anim(AnimState::Idle, false),
            CitizenTask::Celebrate { site_id, round } => {
                crate::build_scheduler::completion::participate(world, i, site_id, round, pathfind_budget);
            }
            CitizenTask::MoveTo => {
                let citizen = &mut world.citizens[i];
                citizen.held_tool = None;
                citizen.task = CitizenTask::Idle;
                if citizen.carrying.is_some() {
                    citizen.idle_timer = 0.0;
                    citizen.set_anim(AnimState::CarryIdle, false);
                } else {
                    citizen.idle_timer = 1.5;
                    citizen.set_anim(AnimState::Idle, false);
                }
            }

            CitizenTask::Harvest { node_id, swing_timer } => {
                let Some(node_idx) = world.reserved_harvest(node_id, &world.citizens[i]) else {
                    interrupt_citizen_task(world, i, false);
                    continue;
                };
                if world.step_harvest(i, node_idx, swing_timer, dt) {
                    destroyed_nodes.insert(node_id);
                }
            }

            CitizenTask::FarmWork { .. } => farm_work::advance(world, i, dt, pathfind_budget),
            CitizenTask::DropHarvest { target: None } => {
                if let Some(kind) = farm_harvest::step_drop(world, i, pathfind_budget) {
                    stranded_cargo.push((i, kind));
                }
            }
            CitizenTask::DropHarvest { target: Some(cell) } => hauling::advance_loose(world, i, Some(cell), pathfind_budget),

            CitizenTask::AnimalWork(work) => crate::animal_work::advance(world, i, work, pathfind_budget),
            CitizenTask::CollectTool(trip) => world.collect_promotion_tool(i, trip),
            CitizenTask::CollectGear(trip) => world.collect_gear(i, trip),
            CitizenTask::Promoting { job, tool } => world.step_promotion(i, job, tool),
            CitizenTask::CraftHandling(action) => action.advance(world, i),
            CitizenTask::CraftDelivery(dest) => dest.advance(world, i, dt, pathfind_budget),
            CitizenTask::WorkSupply(trip) => {
                crate::work_supplies::advance(world, i, trip, pathfind_budget);
            }
            CitizenTask::BuildWork { .. } => {
                step_citizen_build_work(world, i, dt, pathfind_budget);
            }

            CitizenTask::HaulPickup { source, slot_idx } => {
                hauling::advance_pickup(world, i, source, slot_idx, pathfind_budget);
            }
            CitizenTask::PickingUp { source, slot_idx, remaining } => {
                if hauling::finish_pickup(world, i, source, slot_idx, remaining - dt, pathfind_budget) {
                    deliver_path_requests.push(i);
                }
            }
            CitizenTask::HaulDeliver { slot_idx } => {
                if hauling::advance_delivery(world, i, slot_idx) { deliver_path_requests.push(i); }
            }
            CitizenTask::HaulLoose { target } => hauling::advance_loose(world, i, target, pathfind_budget),
            CitizenTask::PuttingDown { slot_idx, remaining } => {
                if hauling::finish_delivery(world, i, slot_idx, remaining - dt).is_some() {
                    deliver_path_requests.push(i);
                }
            }

            CitizenTask::MineWork {
                zone_id,
                cell,
                mut remaining,
                mut swing_timer,
            } => {
                let cid = world.citizens[i].id;
                let target_center = Vec3::new(cell.x as f32 + 0.5, cell.y as f32 + 0.5, cell.z as f32 + 0.5);
                if world.citizens[i].path.is_empty() {
                    if !crate::mining::can_dig(&world.terrain, cell) {
                        release_mine_lock(world, zone_id, cell, cid, true);
                        interrupt_citizen_task(world, i, false);
                        continue;
                    }
                    let worker = &world.citizens[i];
                    let eff_dt = dt * worker.effective_work_speed(&world.resources);
                    //工人赶路时矿区可能已被裁剪，或被新楼板挡住。收取矿石前再确认一次。
                    if (swing_timer == 0.0 || remaining <= eff_dt)
                        && (!world.mining_zones.iter().find(|z| z.id == zone_id && z.owner == worker.work_player() && !z.paused)
                            .and_then(|z| z.pending.get(&cell).map(|&idx| &z.cells[idx]))
                            .is_some_and(|cut| cut.reserved_by == Some(cid))
                            || !mining_stand_goals(&world.terrain, cell).contains(&worker.cell_pos()))
                    {
                        interrupt_citizen_task(world, i, false);
                        continue;
                    }
                    let diff = target_center - world.citizens[i].pos;
                    if diff.x.abs() + diff.z.abs() > 0.01 {
                        world.citizens[i].yaw = diff.x.atan2(diff.z);
                    }
                    world.citizens[i].held_tool = Some(HeldTool::Pickaxe);
                    world.citizens[i].set_anim(AnimState::Work, false);
                    remaining -= eff_dt;
                    swing_timer += eff_dt;
                    world.citizens[i].anim_time = swing_timer * 2.0;
                    if swing_timer >= MINE_SWING {
                        swing_timer -= MINE_SWING;
                        world.events.push(SimEvent::HarvestHit {
                            pos: world.citizens[i].pos, yaw: world.citizens[i].yaw, citizen_id: cid,
                            kind: crate::resources::HarvestKind::Boulder(0),
                        });
                    }
                    if remaining <= 0.0 {
                        let stand = world.citizens[i].cell_pos();
                        world.complete_mine_voxel(cell, world.citizens[i].work_player(), stand);
                        world.encounter_subject(i, crate::survival::TalkSubject::Mining);
                        release_mine_lock(world, zone_id, cell, cid, true);
                        //同一站位还有可挖的格子时继续作业，避免重复寻路。
                        if let Some(next_cell) = pick_inplace_next_mine_cell(world, zone_id, stand, cid) {
                            world.citizens[i].task = CitizenTask::MineWork {
                                zone_id,
                                cell: next_cell,
                                remaining: 1.45,
                                swing_timer: 0.0,
                            };
                        } else {
                            world.citizens[i].held_tool = None;
                            world.citizens[i].task = CitizenTask::Idle;
                            world.citizens[i].idle_timer = 0.04;
                        }
                    } else {
                        world.citizens[i].task = CitizenTask::MineWork {
                            zone_id,
                            cell,
                            remaining,
                            swing_timer,
                        };
                    }
                } else {
                    world.citizens[i].held_tool = Some(HeldTool::Pickaxe);
                }
            }

            CitizenTask::CraftWork {
                job,
                order_id,
                mut workbench_pos,
                mut elapsed,
                mut duration,
                ..
            } => {
                let cid = world.citizens[i].id;
                if world.citizens[i].path.is_empty() {
                    let owner = world.citizens[i].owner;
                    let queue = &world.workshops[job.index()];
                    let Some(order) = queue.orders.iter().find(|o| o.id == order_id
                        && o.owner == owner && o.assigned_to == Some(cid)) else {
                        interrupt_citizen_task(world, i, false);
                        continue;
                    };
                    //等待空台时仍可响应中断。只有设备变化或到达复查时间才重查全城工位。
                    if matches!(order.ingredient_wait, Some(crate::crafting::IngredientWait::Bench { retry })
                        if world.tick_count < retry) { continue; }
                    let starting = elapsed == 0.0;
                    if starting {
                        let (saved, batch_seconds) = (order.progress, order.batch_seconds);
                        let Some(recipe) = world.workshop_recipe(owner, job, &order.recipe_id).cloned() else {
                            interrupt_citizen_task(world, i, false);
                            continue;
                        };
                        let Some(chosen) = crate::work_supplies::prepare_craft(
                            world, i, job, order_id, workbench_pos, pathfind_budget,
                        ) else { continue; };
                        workbench_pos = chosen;
                        //原版的制作进度随工位保留，换人不再计算一次工速。
                        duration = batch_seconds.unwrap_or_else(|| recipe.duration_for(&world.citizens[i], &world.resources));
                        elapsed = saved * duration;
                        world.rev_world_state = world.rev_world_state.wrapping_add(1);
                        world.citizens[i].held_tool = recipe.tool;
                    }
                    crate::work_supplies::face(&mut world.citizens[i], workbench_pos);
                    //工序开始时已按配方和职业编译好工具，进行中直接选择对应动作。
                    let tool = world.citizens[i].held_tool;
                    let hammer = tool == Some(HeldTool::Hammer);
                    let craft_anim = match tool {
                        Some(HeldTool::Saw) => AnimState::Saw,
                        Some(HeldTool::MasonHammer) => AnimState::Chisel,
                        Some(HeldTool::Wrench) => AnimState::Wrench,
                        Some(HeldTool::Pestle) => AnimState::HerbalistGrind,
                        Some(HeldTool::Talisman) => AnimState::GeomancerWork,
                        None => AnimState::Fiddle,
                        _ => AnimState::Work,
                    };
                    world.citizens[i].set_anim(craft_anim, starting);
                    //普通工作锤以两倍速度播放动作，铁匠使用原速。
                    if hammer && !starting { world.citizens[i].anim_time += dt; }
                    elapsed += dt;
                    if elapsed >= duration {
                        crate::work_supplies::complete_work(world, i, job, order_id, workbench_pos);
                    } else {
                        //只有台面已生成成品时才登记百分之百，末帧换位从上一次有效进度续作。
                        let order = world.workshops[job.index()].orders.iter_mut()
                            .find(|o| o.id == order_id).expect("制作中的工单已核对归属");
                        order.batch_seconds = Some(duration);
                        order.progress = elapsed / duration;
                        world.citizens[i].task = CitizenTask::CraftWork {
                            job,
                            order_id,
                            workbench_pos,
                            carrying_inputs: false,
                            elapsed,
                            duration,
                        };
                    }
                } else {
                    world.citizens[i].held_tool = None;
                }
            }

            CitizenTask::TrapPatrol { zone_id, cell, survey, mut remaining } => {
                let c = &mut world.citizens[i];
                if c.path.is_empty() {
                    let dir = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5) - c.pos;
                    c.yaw = dir.x.atan2(dir.z);
                    let anim = if survey { AnimState::LookAround } else { AnimState::Fiddle };
                    c.set_anim(anim, remaining == c.patrol_seconds(&world.resources, survey));
                    remaining -= dt;
                    if remaining <= 0.0 {
                        world.finish_trap_patrol(i, zone_id, cell, survey);
                        world.citizens[i].task = CitizenTask::Idle;
                        world.citizens[i].idle_timer = 0.4;
                    } else {
                        c.task = CitizenTask::TrapPatrol { zone_id, cell, survey, remaining };
                    }
                }
            }

            CitizenTask::SeekFood { .. } => {
                crate::survival_tasks::finish_seek_food(world, i);
            }
            CitizenTask::SeekBed { bed_id, for_injury, .. } => {
                crate::world_gameplay::sleep::begin(world, i, Some(bed_id), for_injury);
            }
            CitizenTask::Rescue { .. } => {
                crate::survival_tasks::step_citizen_rescue(world, i, dt);
            }
            CitizenTask::TendPasture { .. } => {
                crate::animal_work::tend(world, i, dt, pathfind_budget);
            }
            CitizenTask::RepairSiege { .. } => {
                crate::survival_tasks::step_engineer_repair_siege(world, i, dt);
            }
            CitizenTask::HealPatient { .. } => {
                crate::survival_tasks::step_medication(world, i, dt);
            }

            CitizenTask::PatrolDuty { .. } => {
                let c = &mut world.citizens[i];
                c.task = CitizenTask::Idle;
                c.idle_timer = 0.35;
                c.set_anim(AnimState::Idle, false);
            }
            CitizenTask::Idle => {
                if world.citizens[i].conversation.is_some()
                    && !world.town(world.citizens[i].owner).town_alert { continue; }
                world.citizens[i].held_tool = None;
                let cargo = world.citizens[i].carrying;
                if world.town(world.citizens[i].owner).town_alert && world.citizens[i].responds_to_alert(world) {
                    if world.at_safety_point(&world.citizens[i]) {
                        world.citizens[i].set_anim(AnimState::CombatIdle, false);
                    } else {
                        world.citizens[i].set_anim(AnimState::Idle, false);
                    }
                } else if cargo.is_some() {
                    world.citizens[i].set_anim(AnimState::CarryIdle, false);
                } else if world.citizens[i].anim_state != AnimState::Despair || !world.citizens[i].can_despair(&world.resources) {
                    world.citizens[i].set_anim(AnimState::Idle, false);
                }
                world.citizens[i].idle_timer -= dt;
                if world.citizens[i].idle_timer <= 0.0
                    && !failed_this_frame.get(i).copied().unwrap_or(false)
                {
                    if let Some(kind) = cargo {
                        stranded_cargo.push((i, kind));
                    } else {
                        idle_citizens.push(i);
                    }
                }
            }
            CitizenTask::Eat { .. }
            | CitizenTask::Sleep { .. }
            | CitizenTask::AwaitExit { .. }
            | CitizenTask::Panic { .. }
            | CitizenTask::ClericCare { .. }
            | CitizenTask::Fight { .. } => {}
        }
    }

    world.finish_harvest_removals(&destroyed_nodes);
    sh_assets::profile::count("待派工人次", idle_citizens.len());
    sh_assets::profile::count("待送货人次", deliver_path_requests.len());
    sh_assets::profile::count("待退料人次", stranded_cargo.len());

    if *pathfind_budget == 0 {
        return;
    }
    //同批带料工人轮流先领新工位或退料，避免前面的居民反复占满寻路名额。
    if stranded_cargo.len() > 1 {
        let shift = world.tick_count as usize % stranded_cargo.len();
        stranded_cargo.rotate_left(shift);
    }
    let mut pending = Vec::with_capacity((*pathfind_budget).min(64));
    let mut build_search = crate::build_scheduler::BuildSearch::default();
    stranded_cargo.retain(|&(citizen_idx, item)| {
        let c = &world.citizens[citizen_idx];
        if pending.len() >= *pathfind_budget { return true; }
        let start = c.cell_pos();
        //取消工地后手里仍有余料，也要先离开即将撤走的支架。
        if let Some(goals) = rooftop_evacuation_goals(world, c, false, &mut build_search) {
            pending.push(PendingAssignment::EvacuateRoof { citizen_idx, start, goals });
            return false;
        }
        if !c.backpack.is_empty() || world.town(c.owner).town_alert || world.current_order(c).0 != crate::PartyOrder::None
            || !JobCapabilities::for_citizen(world, c).build { return true; }
        //改道后仍可就近用掉手里的整料。实际寻路失败时先退出工位，不反复接同一单。
        if c.path_fail_streak == 0
            && let Some((kind, target_pos, goals)) = crate::build_scheduler::reuse_material(world, citizen_idx, item, &mut build_search) {
            pending.push(PendingAssignment::BuildWork { citizen_idx, kind, target_pos, start, goals });
            return false;
        }
        //高处没有下一单时先沿原通道下楼，避免在梯顶反复寻找放货空地。
        if let Some(goals) = rooftop_evacuation_goals(world, &world.citizens[citizen_idx], true, &mut build_search) {
            pending.push(PendingAssignment::EvacuateRoof { citizen_idx, start, goals });
            return false;
        }
        true
    });
    let mut return_budget = *pathfind_budget - pending.len();
    reroute_cargo(world, &stranded_cargo, &mut return_budget);
    *pathfind_budget = return_budget + pending.len();
    if *pathfind_budget == 0 || (pending.is_empty() && deliver_path_requests.is_empty() && idle_citizens.is_empty()
        && world.job_requests.iter().all(|jobs| jobs.is_empty()) && !world.farm_requests.contains(&true)
        && !world.unfinished_buildings().any(|s| s.plan.request_workers)) {
        return;
    }
    let mut budget = *pathfind_budget;

    // 送货回库优先停靠在目标货位的正交邻接格，面对货位自然放下
    for c_idx in deliver_path_requests {
        let _resident = sh_assets::profile::citizen(world.citizens[c_idx].id, "配送");
        if pending.len() >= budget {
            break;
        }
        let citizen = &world.citizens[c_idx];
        let CitizenTask::HaulDeliver { slot_idx } = citizen.task else { continue; };
        let destination = citizen.carrying.and_then(|kind| reserved_destination(world, slot_idx, citizen.id, citizen.work_player(), kind));
        if let Some(cell) = destination {
            let start = citizen.cell_pos();
            if hauling::reaches_destination(world, slot_idx, start, cell) {
                continue;
            }
            let goals = hauling::destination_stands(world, slot_idx, cell);
            if !goals.is_empty() {
                pending.push(PendingAssignment::HaulDeliver { citizen_idx: c_idx, start, goals });
                continue;
            }
        }
        hauling::reroute(world, c_idx, slot_idx);
    }

    let recalled = recall::collect(world, &mut idle_citizens, failed_this_frame, budget.saturating_sub(pending.len()));
    if idle_citizens.is_empty() || (pending.len() >= budget && recalled.is_empty()) {
        resolve_pending_jobs(world, pending, pathfind_budget, failed_this_frame);
        return;
    }
    let has_open_input_bin = world
        .furniture
        .iter()
        .any(|f| f.built && !f.should_restock && f.storage.as_ref().is_some_and(|st| st.is_input_bin && st.free_slots() > 0
            && (!st.single_filter || st.input_filter.is_some())));
    //收起任务本身就是货源，地面没有散货时也要派人。
    let has_furniture_items = world.furniture.iter().any(|f| {
        if !f.built { return false; }
        if f.should_restock { return f.reserved_by.is_none(); }
        f.storage.as_ref().is_some_and(|st| {
            !st.items.is_empty() && (st.is_output_box || (has_open_input_bin && !st.is_input_bin)
                || (!st.all_allowed && st.items.iter().any(|it| !st.accepts(it.resource_id(), &world.resources))))
        })
    });
    let has_haul_items = has_furniture_items || world
        .dropped_items
        .iter()
        .any(|it| {
            it.ready_for_haul(world.sim_time)
                || (has_open_input_bin
                    && it.stored_slot.is_some()
                    && it.reserved_by.is_none()
                    && it.haul_retry_at <= world.sim_time)
        });
    let has_free_slots = world.stockpile_slots.iter().any(|s| s.is_available())
        || world
            .furniture
            .iter()
            .any(|f| f.built && !f.should_restock && f.storage.as_ref().is_some_and(|st| !st.is_output_box && st.free_slots() > 0));
    let mut labor = labor::Labor::collect(world, has_haul_items && has_free_slots, build_search);
    //本轮派工只变更预约，直到下一次模拟推进才移除采集点。
    let harvest_candidates: Vec<_> = world.harvest_index.marked_indices()
        .filter(|&i| world.harvest_nodes[i].reserved_by.is_none())
        .collect();
    let has_marked_nodes = !harvest_candidates.is_empty();
    let has_farm_obstacles = harvest_candidates.iter().any(|&i| world.harvest_nodes[i].clear_permanently);
    //本轮无人能下田时不遍历田格，也不统计作物和障碍物。
    let mut farm_jobs = if !world.farm_plots.is_empty() && idle_citizens.iter().any(|&i| {
        JobCapabilities::for_citizen(world, &world.citizens[i]).harvest_field
    }) {
        fields::FieldJobs::collect(world, None)
    } else {
        fields::FieldJobs::default()
    };
    let has_farm_work = !farm_jobs.is_empty();
    let has_ready_traps = world.trapping_zones.iter().any(crate::TrappingZone::needs_patrol);
    let has_downed_ally = world
        .citizens
        .iter()
        .enumerate().any(|(j, c)| c.is_incapacitated() && c.rescue_requested && c.rescue_reserved_by.is_none()
            && crate::survival_tasks::recovery_bed(world, j).is_none());
    let town_is_busy = labor.busy() || has_farm_work || has_haul_items || has_marked_nodes;

    // 轮转调度游标，保证所有居民均匀获得寻路机会，彻底消除前排居民霸占预算或同步停顿波
    if !idle_citizens.is_empty() {
        let shift = world.dispatch_cursor % idle_citizens.len();
        idle_citizens.rotate_left(shift);
        world.dispatch_cursor = world.dispatch_cursor.wrapping_add(1);
    }

    crate::work_supplies::prioritize_apprentices(world, &mut idle_citizens);
    let mut craft_stock = crate::work_supplies::CraftDispatch::default();
    let mut mod_work = crate::mod_work::Dispatch::default();
    let mut harvest_choices = std::collections::HashMap::<u8, crate::harvest::HarvestChoices>::new();
    let mut no_choices = crate::harvest::HarvestChoices::default();
    let mut harvest_demand = std::collections::HashMap::<u8, crate::harvest::HarvestDemand>::new();
    let mut fire_targets = world.unassigned_fires();
    for c_idx in idle_citizens {
        let _resident = sh_assets::profile::citizen(world.citizens[c_idx].id, "派工");
        //提前接单沿用常规派工的工坊优先级和寻路配额，不抢占其他居民的预约。
        if let Some(notice) = recalled.get(c_idx).filter(|n| n.craft || n.field || n.animal || n.heal || n.repair || n.build || n.place) {
            let c = &world.citizens[c_idx];
            let (owner, start) = (c.owner, c.cell_pos());
            if !(matches!(c.task, CitizenTask::Idle | CitizenTask::AdmireFire { .. })
                || (notice.heal && matches!(c.task, CitizenTask::PatrolDuty { .. })))
                || rooftop_evacuation_goals(world, c, false, &mut labor.build_search).is_some() { continue; }
            if notice.heal && crate::survival_tasks::try_dispatch_medic(world, c_idx) { continue; }
            if notice.repair {
                //已排队的并行寻路占用本步名额，配额用尽时保留维修通知。
                if pending.len() >= budget {
                    world.request_job(owner, world.citizens[c_idx].job);
                    continue;
                }
                let assigned = crate::survival_tasks::try_dispatch_engineer_repair(world, c_idx, pathfind_budget);
                budget = *pathfind_budget;
                if assigned { continue; }
            }
            if notice.craft && crate::work_supplies::assign_craft(world, c_idx, &mut craft_stock) { continue; }
            if notice.animal {
                if pending.len() >= budget {
                    world.request_job(owner, world.citizens[c_idx].job);
                    continue;
                }
                let assigned = recall::assign_animals(world, c_idx, &mut pending, pathfind_budget);
                budget = *pathfind_budget;
                if assigned { continue; }
            }
            if notice.field && has_farm_work {
                if pending.len() >= budget {
                    world.farm_requests[owner as usize] = true;
                    continue;
                }
                if let Some((plot_idx, kind, goals)) = farm_jobs.offer(world, c_idx, notice.harvest_only, &mut harvest_demand) {
                    farm_jobs.reserve(world, plot_idx, c_idx, &mut harvest_demand);
                    pending.push(PendingAssignment::FarmWork { citizen_idx: c_idx, plot_idx, kind, start, goals });
                    continue;
                }
            }
            //只打断确实能接到工单的闲逛和休息，仍然尊重居民的建造与安装权限。
            if (notice.build || notice.place) && pending.len() < budget {
                let caps = JobCapabilities { build: notice.build, place: notice.place, ..Default::default() };
                if let Some(job) = labor.assign(world, c_idx, caps, &no_choices) { pending.push(job); }
            }
            continue;
        }
        if pending.len() >= budget {
            if recalled.is_empty() { break; }
            continue;
        }
        //排队后可能已被安装工请出家具占地，走到外围以前不再派发第二条路径。
        if matches!(world.citizens[c_idx].task, CitizenTask::MoveTo) { continue; }
        let cid = world.citizens[c_idx].id;
        let c_pos = world.citizens[c_idx].pos;
        let start = world.citizens[c_idx].cell_pos();
        let c_job = world.citizens[c_idx].job;
        let caps = JobCapabilities::for_citizen(world, &world.citizens[c_idx]);

        //封口避让和拆架撤离先于普通工作。
        if let Some(evac_goals) = rooftop_evacuation_goals(world, &world.citizens[c_idx], false, &mut labor.build_search) {
            pending.push(PendingAssignment::EvacuateRoof {
                citizen_idx: c_idx,
                start,
                goals: evac_goals,
            });
            continue;
        }

        // 0b. 优先营救重伤倒地且未获救援的同伴回床救治（即便在警戒模式下也允许迅速抢救同伴）
        if has_downed_ally
            && crate::survival_tasks::try_dispatch_rescue(world, c_idx)
        {
            continue;
        }

        if world.current_order(&world.citizens[c_idx]).0 != crate::PartyOrder::None {
            continue;
        }

        //先找到能实际走到的旗帜，已在所属集结圈的居民不用重复寻路。
        let town = world.town(world.citizens[c_idx].owner);
        if town.town_alert && world.citizens[c_idx].responds_to_alert(world) {
            if !world.at_safety_point(&world.citizens[c_idx]) {
                let goals = safety_point_goals(world, &town.safety, start);
                if !goals.is_empty() {
                    pending.push(PendingAssignment::RunToSafety { citizen_idx: c_idx, start, goals });
                    continue;
                }
            }
            world.citizens[c_idx].idle_timer = 0.6;
            continue;
        }

        //队员等待集合和启程，保留屋顶撤离和警戒避险，不再跑去接远处的工作。
        if world.on_expedition(&world.citizens[c_idx]) { continue; }

        //草药师和牧师为同城伤员取药、送药和包扎。
        if caps.heal && crate::survival_tasks::try_dispatch_medic(world, c_idx) {
            continue;
        }

        //领取装备与其他工作共用寻路配额，优先执行避险、救助和玩家指令。
        if world.gear_requested(c_idx) {
            let assigned = world.dispatch_upgrade(c_idx, pathfind_budget);
            budget = *pathfind_budget;
            if assigned || pending.len() >= budget { continue; }
        }

        //工程师的一次选址与其他职业共用本轮寻路配额。
        if caps.repair {
            let assigned = crate::survival_tasks::try_dispatch_engineer_repair(world, c_idx, pathfind_budget);
            budget = *pathfind_budget;
            if assigned || pending.len() >= budget { continue; }
        }

        //点火单独检查分工，燃料和火塘都取自服务的城镇。
        if caps.light_fire && !fire_targets.is_empty()
            && crate::firepit::dispatch(world, c_idx, &mut fire_targets)
        {
            *pathfind_budget -= 1;
            budget = *pathfind_budget;
            continue;
        }

        //空闲工匠和提前收到通知的工匠共用同一轮货源与在制库存。
        if caps.craft && crate::work_supplies::assign_craft(world, c_idx, &mut craft_stock) { continue; }
        if (caps.herd && c_job == JobId::Shepherd) || (caps.trap && has_ready_traps && c_job == JobId::Trapper) {
            let assigned = recall::assign_animals(world, c_idx, &mut pending, pathfind_budget);
            budget = *pathfind_budget;
            if assigned || pending.len() >= budget { continue; }
        }
        //职业工作排在专业任务和工坊指令之后，先于普通采集和搬运。
        if caps.mod_work && mod_work.assign(world, c_idx, sh_assets::native::automation::Stage::Profession) { continue; }
        let c_owner = world.citizens[c_idx].work_player();

        //各城每轮只统计一次食物、工坊和工地缺口。农田清障仍按距离派发。
        let can_harvest = !world.town(c_owner).inventory_full();
        let choices = if can_harvest && has_marked_nodes && (caps.harvest || ((caps.clear || caps.farm) && has_farm_obstacles)) {
            harvest_choices.entry(c_owner)
                .or_insert_with(|| crate::harvest::HarvestChoices::collect(world, c_owner, &harvest_candidates))
        } else {
            &mut no_choices
        };
        //先挑一次能到达的田块，临近枯萎的作物优先于新田清障。
        let field = if caps.harvest_field && has_farm_work {
            farm_jobs.offer(world, c_idx, !caps.farm, &mut harvest_demand)
        } else { None };
        if caps.farm && can_harvest
            && has_farm_obstacles
            && !field.as_ref().is_some_and(|(idx, _, _)| farm_work::urgent(world, &world.farm_plots[*idx]))
            && let Some((node_idx, goals, _)) = pick_harvest_node(world, start, c_pos, caps, true, choices)
        {
            let node = &world.harvest_nodes[node_idx];
            let node_id = node.id;
            harvest_demand.entry(c_owner).or_default().reserve_node(world, &world.citizens[c_idx], node);
            world.harvest_nodes[node_idx].reserved_by = Some(cid);
            pending.push(PendingAssignment::Harvest {
                citizen_idx: c_idx,
                node_id,
                start,
                goals,
            });
            continue;
        }

        if let Some((plot_idx, kind, goals)) = field {
            farm_jobs.reserve(world, plot_idx, c_idx, &mut harvest_demand);
            pending.push(PendingAssignment::FarmWork {
                citizen_idx: c_idx,
                plot_idx,
                kind,
                start,
                goals,
            });
            continue;
        }

        //接下田间任务的农夫无需再给野外植株评分。
        if (caps.harvest || caps.clear) && !choices.is_empty() {
            let demand = harvest_demand.entry(c_owner).or_default();
            choices.rank(world, c_owner, world.topology.region_of(start), demand);
        }
        if let Some(job) = labor.assign(world, c_idx, caps, choices) {
            if let PendingAssignment::Harvest { node_id, .. } = &job {
                let node = world.harvest_node(*node_id).expect("本轮刚预约的采集点应存在");
                harvest_demand.entry(c_owner).or_default().reserve_node(world, &world.citizens[c_idx], node);
            }
            pending.push(job);
            continue;
        }

        //空闲工作只使用本轮尚未领到常规任务的居民。
        if caps.mod_work && mod_work.assign(world, c_idx, sh_assets::native::automation::Stage::Idle) { continue; }
        //散货少、空闲人多时，把尚未出发的拾取任务交给离货更近的居民。
        let c_idx = if caps.haul && labor.haul {
            handoff_nearer_pickup(world, c_idx, &mut pending).unwrap_or(c_idx)
        } else {
            c_idx
        };
        if matches!(world.citizens[c_idx].task, CitizenTask::AdmireFire { .. }) { continue; }
        //工地层间交接时先错峰短等，再考虑闲逛。
        if town_is_busy && world.citizens[c_idx].idle_rounds < 5 {
            world.citizens[c_idx].idle_rounds = world.citizens[c_idx].idle_rounds.saturating_add(1);
            world.citizens[c_idx].idle_timer = 0.16 + world.next_rand_f32() * 0.28;
            continue;
        }
        world.citizens[c_idx].idle_rounds = 0;
        if let Some(goals) = rooftop_evacuation_goals(world, &world.citizens[c_idx], true, &mut labor.build_search) {
            pending.push(PendingAssignment::EvacuateRoof { citizen_idx: c_idx, start, goals });
        } else {
            wander_candidates.push(c_idx);
        }
    }

    let mut seats = if wander_candidates.is_empty() { Vec::new() } else { crate::firepit::seats(world) };
    for c_idx in wander_candidates {
        if pending.len() >= budget {
            break;
        }
        let _resident = sh_assets::profile::citizen(world.citizens[c_idx].id, "巡逻与休闲");
        let home = world.citizens[c_idx].home_cell;
        let start = world.citizens[c_idx].cell_pos();
        if let Some((leader, goal)) = world.patrol_waypoint(c_idx) {
            pending.push(PendingAssignment::Patrol { citizen_idx: c_idx, start, goal, leader });
            continue;
        }
        if world.citizens[c_idx].job.is_combat() && world.citizens[c_idx].party.is_some() {
            world.citizens[c_idx].idle_timer = 1.0;
            continue;
        }
        if world.idle_despair(c_idx) { continue; }
        if !seats.is_empty() && let Some((pit, goal)) = crate::firepit::choose(world, c_idx, &mut seats) {
            pending.push(PendingAssignment::Wander { citizen_idx: c_idx, start, goal, next_wait: 0.0, fire: Some(pit) });
            continue;
        }
        let ox = (world.next_rand_f32() * 30.0 - 15.0).round() as i32;
        let oz = (world.next_rand_f32() * 30.0 - 15.0).round() as i32;
        let next_wait = 2.0 + world.next_rand_f32() * 4.5;
        let tx = home.x + ox;
        let tz = home.z + oz;

        if let Some(ty) = world.terrain.surface_y(tx, tz)
            && ty > world.terrain.water_level
            && world.terrain.is_walkable(tx, ty + 1, tz)
        {
            pending.push(PendingAssignment::Wander {
                citizen_idx: c_idx,
                start,
                goal: IVec3::new(tx, ty + 1, tz),
                next_wait,
                fire: None,
            });
        } else {
            world.citizens[c_idx].idle_timer = 1.5;
        }
    }

    resolve_pending_jobs(world, pending, pathfind_budget, failed_this_frame);
}

//统一消耗本帧的寻路名额，并按派工顺序提交寻路结果。
fn resolve_pending_jobs(
    world: &mut GameWorld,
    pending: Vec<PendingAssignment>,
    pathfind_budget: &mut usize,
    failed_this_frame: &mut [bool],
) {
    let _timing = sh_assets::profile::subsystem("并行寻路与提交", concat!(module_path!(), "::resolve_pending_jobs"));
    if pending.is_empty() { return; }
    sh_assets::profile::count("并行派工人次", pending.len());
    *pathfind_budget = pathfind_budget.saturating_sub(pending.len());

    let terrain_ref = &world.terrain;
    let results: Vec<(PendingAssignment, Option<Vec<IVec3>>)> = pending
        .into_par_iter()
        .map(|job| {
            let _resident = if sh_assets::profile::enabled() {
                sh_assets::profile::citizen(world.citizens[job.worker()].id, "派工寻路")
            } else { None };
            let path = match &job {
                //空手工人的下一站是货源。先预约工位，取到材料后才计算前往工地的路径。
                PendingAssignment::BuildWork { citizen_idx, kind, .. }
                    if world.citizens[*citizen_idx].carrying.is_none()
                        && crate::work_supplies::needs_build_delivery(world, *kind) => Some(Vec::new()),
                PendingAssignment::BuildWork { start, goals, .. }
                | PendingAssignment::EvacuateRoof { start, goals, .. } => world.site_path(*start, goals),
                PendingAssignment::HaulPickup { start, goals, .. }
                | PendingAssignment::HaulDeliver { start, goals, .. }
                | PendingAssignment::Harvest { start, goals, .. }
                | PendingAssignment::FarmWork { start, goals, .. }
                | PendingAssignment::MineWork { start, goals, .. }
                | PendingAssignment::TrapPatrol { start, goals, .. }
                | PendingAssignment::RunToSafety { start, goals, .. } => {
                    find_path_to_any(terrain_ref, *start, goals)
                }
                PendingAssignment::Patrol { start, goal, .. }
                | PendingAssignment::Wander { start, goal, .. } => {
                    find_path(terrain_ref, *start, *goal)
                }
            };
            (job, path)
        })
        .collect();

    let fail_scale = world.time_scale.max(1.0);
    for (job, path_opt) in results {
        if path_opt.is_none() { sh_assets::profile::count("派工寻路失败", 1); }
        match job {
            PendingAssignment::HaulPickup { citizen_idx, source, slot_idx, .. } => {
                if let Some(path) = path_opt {
                    let c = &mut world.citizens[citizen_idx];
                    c.path = path.into();
                    c.path_fail_streak = 0;
                    c.idle_rounds = 0;
                } else {
                    if let HaulSource::Ground(id) = source {
                        let retry = hauling::retry_at(world);
                        if let Some(item) = world.dropped_items.iter_mut().find(|d| d.id == id) {
                            item.haul_retry_at = retry;
                        }
                    }
                    world.cooldowns.mark_failed(FailureCooldowns::pack_id(2, source.id()), world.tick_count);
                    hauling::skip_pickup(world, citizen_idx, source, slot_idx);
                    if matches!(world.citizens[citizen_idx].task, CitizenTask::Idle) {
                        on_citizen_path_failed(world, citizen_idx, fail_scale, failed_this_frame);
                    }
                }
            }
            PendingAssignment::HaulDeliver {
                citizen_idx,
                ..
            } => {
                if let Some(path) = path_opt {
                    world.citizens[citizen_idx].path = path.into();
                    world.citizens[citizen_idx].path_fail_streak = 0;
                    world.citizens[citizen_idx].idle_rounds = 0;
                } else {
                    let CitizenTask::HaulDeliver { slot_idx } = world.citizens[citizen_idx].task else { continue };
                    hauling::reroute(world, citizen_idx, slot_idx);
                    failed_this_frame[citizen_idx] = true;
                }
            }
            PendingAssignment::Harvest {
                citizen_idx,
                node_id,
                ..
            } => {
                if let Some(path) = path_opt {
                    world.citizens[citizen_idx].path = path.into();
                    world.citizens[citizen_idx].path_fail_streak = 0;
                    world.citizens[citizen_idx].idle_rounds = 0;
                    world.citizens[citizen_idx].task = CitizenTask::Harvest {
                        node_id,
                        swing_timer: 0.0,
                    };
                } else {
                    world.release_harvest(node_id, world.citizens[citizen_idx].id);
                    world.cooldowns.mark_failed(FailureCooldowns::pack_id(1, node_id), world.tick_count);
                    on_citizen_path_failed(world, citizen_idx, fail_scale, failed_this_frame);
                }
            }
            PendingAssignment::FarmWork {
                citizen_idx,
                plot_idx,
                kind,
                ..
            } => {
                let cid = world.citizens[citizen_idx].id;
                if let Some(path) = path_opt {
                    let increment = farm_harvest::increment(world, citizen_idx);
                    if farm_work::begin(world, citizen_idx, plot_idx, kind, increment, path) {
                        world.citizens[citizen_idx].path_fail_streak = 0;
                        world.citizens[citizen_idx].idle_rounds = 0;
                    }
                } else {
                    if let Some(plot) = world.farm_plots.get(plot_idx) {
                        world.cooldowns.mark_failed(FailureCooldowns::pack_cell(3, plot.cell), world.tick_count);
                    }
                    release_plot_lock(&mut world.farm_plots, plot_idx, cid);
                    on_citizen_path_failed(world, citizen_idx, fail_scale, failed_this_frame);
                }
            }
            PendingAssignment::BuildWork {
                citizen_idx,
                kind,
                target_pos,
                start,
                mut goals,
            } => {
                let cid = world.citizens[citizen_idx].id;
                if let Some(mut path) = path_opt {
                    let preferred = path.last().copied();
                    let Some(stand) = world.claim_build_stand(kind, start, &mut goals, preferred) else {
                        release_build_lock(world, kind, cid, false);
                        continue;
                    };
                    let duration = match kind {
                        BuildWorkKind::DigFoundation { .. } => world.resources.construction_rules().foundation_dig_seconds,
                        _ => world.resources.construction_rules().duration,
                    };
                    //带余料的工人临时换位时，沿用原工单，在下一步从脚下重新寻路。
                    if preferred != Some(stand) { path.clear(); }
                    world.citizens[citizen_idx].path = path.into();
                    world.citizens[citizen_idx].path_fail_streak = 0;
                    world.citizens[citizen_idx].idle_rounds = 0;
                    world.citizens[citizen_idx].task = CitizenTask::BuildWork {
                        stand,
                        kind,
                        target_pos,
                        remaining: duration,
                        swing_timer: 0.0,
                    };
                } else {
                    let bcell = IVec3::new(
                        target_pos.x.floor() as i32,
                        target_pos.y.floor() as i32,
                        target_pos.z.floor() as i32,
                    );
                    world.cooldowns.mark_failed(FailureCooldowns::pack_cell(5, bcell), world.tick_count);
                    release_build_lock(world, kind, cid, true);
                    on_citizen_path_failed(world, citizen_idx, fail_scale, failed_this_frame);
                }
            }
            PendingAssignment::MineWork {
                citizen_idx,
                zone_id,
                cell,
                ..
            } => {
                let cid = world.citizens[citizen_idx].id;
                if let Some(path) = path_opt {
                    world.citizens[citizen_idx].path = path.into();
                    world.citizens[citizen_idx].path_fail_streak = 0;
                    world.citizens[citizen_idx].idle_rounds = 0;
                    world.citizens[citizen_idx].task = CitizenTask::MineWork {
                        zone_id,
                        cell,
                        remaining: 1.05,
                        swing_timer: 0.0,
                    };
                } else {
                    world.cooldowns.mark_failed(FailureCooldowns::pack_cell(4, cell), world.tick_count);
                    release_mine_lock(world, zone_id, cell, cid, false);
                    on_citizen_path_failed(world, citizen_idx, fail_scale, failed_this_frame);
                }
            }
            PendingAssignment::TrapPatrol {
                citizen_idx,
                zone_id, cell, survey,
                ..
            } => {
                if let Some(path) = path_opt {
                    world.citizens[citizen_idx].path = path.into();
                    world.citizens[citizen_idx].path_fail_streak = 0;
                    world.citizens[citizen_idx].idle_rounds = 0;
                    world.citizens[citizen_idx].task = CitizenTask::TrapPatrol {
                        zone_id, cell, survey,
                        remaining: world.citizens[citizen_idx].patrol_seconds(&world.resources, survey),
                    };
                } else {
                    world.cooldowns.mark_failed(crate::TrappingZone::patrol_key(cell), world.tick_count);
                    on_citizen_path_failed(world, citizen_idx, fail_scale, failed_this_frame);
                }
            }
            PendingAssignment::EvacuateRoof { citizen_idx, .. }
            | PendingAssignment::RunToSafety { citizen_idx, .. } => {
                if let Some(mut path) = path_opt {
                    if matches!(job, PendingAssignment::RunToSafety { .. }) {
                        world.finish_safety_route(citizen_idx, &mut path);
                    }
                    world.citizens[citizen_idx].path = path.into();
                    world.citizens[citizen_idx].path_fail_streak = 0;
                    world.citizens[citizen_idx].idle_rounds = 0;
                    world.citizens[citizen_idx].task = CitizenTask::MoveTo;
                } else {
                    on_citizen_path_failed(world, citizen_idx, fail_scale, failed_this_frame);
                }
            }
            PendingAssignment::Patrol { citizen_idx, leader, .. } => {
                if let Some(path) = path_opt {
                    let c = &mut world.citizens[citizen_idx];
                    c.task = CitizenTask::PatrolDuty { leader };
                    c.path = path.into();
                    c.path_fail_streak = 0;
                    if world.citizens[citizen_idx].path.is_empty() { world.finish_patrol_leg(citizen_idx); }
                } else {
                    world.release_patrol(citizen_idx, true);
                    on_citizen_path_failed(world, citizen_idx, fail_scale, failed_this_frame);
                }
            }
            PendingAssignment::Wander {
                citizen_idx,
                next_wait,
                fire,
                goal,
                ..
            } => {
                if let Some(path) = path_opt {
                    if let Some(pit) = fire {
                        world.citizens[citizen_idx].task = CitizenTask::AdmireFire { pit, seat: goal };
                    }
                    world.citizens[citizen_idx].path = path.into();
                    world.citizens[citizen_idx].path_fail_streak = 0;
                    world.citizens[citizen_idx].idle_timer = next_wait;
                } else {
                    on_citizen_path_failed(world, citizen_idx, fail_scale, failed_this_frame);
                }
            }
        }
    }
}

// 寻路失败时的指数退避与高空滞留脱困：按实际墙钟倍率退避并标记本帧已失败，杜绝 100x 单帧重复空跑 A* 拖垮帧率
fn on_citizen_path_failed(
    world: &mut GameWorld,
    c_idx: usize,
    fail_scale: f32,
    failed_this_frame: &mut [bool],
) {
    if let Some(slot) = failed_this_frame.get_mut(c_idx) {
        *slot = true;
    }
    let streak = world.citizens[c_idx].path_fail_streak.saturating_add(1);
    world.citizens[c_idx].path_fail_streak = streak;

    let wall_backoff = match streak {
        1 => 0.28,
        2 => 0.75,
        _ => 1.60,
    };
    world.citizens[c_idx].idle_timer = (wall_backoff * fail_scale).min(60.0);
}

//离职或倒地时优先让同城工匠接手台面，无人能接手才清台退料。
pub(crate) fn stop_current_job(world: &mut GameWorld, i: usize) {
    let c = &world.citizens[i];
    let job = c.job;
    let bench_order = world.workshops[job.index()].orders.iter()
        .find(|o| o.assigned_to == Some(c.id) && o.on_bench())
        .filter(|o| !world.craft_replacement(job, o)).map(|o| o.id);
    interrupt_citizen_task(world, i, false);
    if let Some(id) = bench_order {
        crate::work_supplies::return_supplies(world, job, id);
    }
}

//用餐等临时中断只释放个人预约，台面上的原料和制作进度可由同职业工匠接手。
pub(crate) fn interrupt_citizen_task(world: &mut GameWorld, c_idx: usize, backoff_build: bool) {
    let cid = world.citizens[c_idx].id;
    match world.citizens[c_idx].task {
        CitizenTask::ModWork { slot, activity, .. } => activity.release(world, c_idx, slot),
        CitizenTask::PatrolDuty { .. } | CitizenTask::Idle => world.release_patrol(c_idx, false),
        CitizenTask::Panic { .. } => {
            if matches!(world.citizens[c_idx].bubble, Some((crate::survival::BubbleKind::Alert, _))) {
                world.citizens[c_idx].bubble = None;
            }
        }
        CitizenTask::Fight { .. } if world.citizens[c_idx].anim_state.is_melee_action()
            || world.citizens[c_idx].anim_state.is_bow_action() => {
            let c = &mut world.citizens[c_idx];
            c.attack_cd = 0.0;
            c.set_anim(c.combat_idle_anim(), true);
        }
        CitizenTask::PetChat { .. } => world.citizens[c_idx].bubble = None,
        CitizenTask::Harvest { node_id, .. } => {
            world.release_harvest(node_id, cid);
        }
        CitizenTask::FarmWork { plot_idx, .. } => {
            release_plot_lock(&mut world.farm_plots, plot_idx, cid);
            farm_harvest::put_down(world, c_idx);
        }
        CitizenTask::DropHarvest { .. } => farm_harvest::put_down(world, c_idx),
        CitizenTask::AnimalWork(work) => crate::animal_work::release(world, work, cid),
        CitizenTask::LightFire(job) => job.release(world, c_idx),
        CitizenTask::Promoting { job, tool } if world.citizens[c_idx].job != job => {
            //换装前归还新工具。换装后工具已归入职业装备，不能再次掉落。
            let c = &world.citizens[c_idx];
            drop_carried_for(world, c.cell_pos(), tool, Some(c.owner));
            world.rev_world_state = world.rev_world_state.wrapping_add(1);
        }
        CitizenTask::Rescue { .. } => crate::survival_tasks::interrupt_rescue(world, c_idx),
        CitizenTask::ClericCare { .. } => world.citizens[c_idx].cleric.patient = None,
        CitizenTask::HealPatient { pickup, bed_id, .. } => {
            let owner = world.citizens[c_idx].owner;
            if bed_id.is_some() && !world.town(owner).medic_requests.is_empty() {
                world.request_medics(owner);
            }
            if let Some(p) = pickup {
                crate::work_supplies::release_source(world, Some((p.source, p.kind)), cid);
            } else {
                crate::survival_tasks::drop_held_item_now(world, c_idx);
            }
            world.rev_world_state = world.rev_world_state.wrapping_add(1);
        }
        CitizenTask::CollectGear(p) => p.release(world, c_idx),
        CitizenTask::CollectTool(p) => {
            if let crate::work_supplies::Source::Ground(id) = p.source
                && let Some(item) = world.dropped_items.iter_mut().find(|d| d.id == id && d.reserved_by == Some(cid)) {
                item.reserved_by = None;
            }
            world.rev_world_state = world.rev_world_state.wrapping_add(1);
        }
        CitizenTask::WorkSupply(trip) => crate::work_supplies::release(world, trip, cid, backoff_build),
        CitizenTask::BuildWork { kind, .. } => {
            release_build_lock(world, kind, cid, backoff_build);
        }
        CitizenTask::MineWork { zone_id, cell, .. } => {
            release_mine_lock(world, zone_id, cell, cid, false);
        }
        CitizenTask::CraftWork { job, order_id, .. } => {
            crate::work_supplies::release_craft_lock(world, job, order_id, cid);
        }
        CitizenTask::CraftHandling(action) => {
            crate::work_supplies::release_craft_lock(world, action.job, action.order_id, cid);
        }
        CitizenTask::CraftDelivery(dest) => dest.interrupt(world, c_idx),
        CitizenTask::HaulPickup { slot_idx, .. } | CitizenTask::PickingUp { slot_idx, .. }
        | CitizenTask::HaulDeliver { slot_idx } | CitizenTask::PuttingDown { slot_idx, .. } => {
            hauling::release_trip(world, c_idx, slot_idx);
        }
        CitizenTask::RepairSiege { furniture_id, .. } => {
            if let Some(index) = world.furniture.iter().position(|f| f.id == furniture_id && f.reserved_by == Some(cid)) {
                world.furniture[index].reserved_by = None;
                world.rev_world_state = world.rev_world_state.wrapping_add(1);
                world.request_repair(index);
            }
        }
        _ => {}
    }
    //满仓改送时也可能暂时空闲。切换任务前交还普通搬运货物。
    if !world.citizens[c_idx].backpack.is_empty() {
        crate::work_supplies::drop_haul_pack(world, c_idx);
    }
    if let Some(key) = world.citizens[c_idx].carrying_reserve.take() {
        let owner = world.citizens[c_idx].work_player();
        *world.reserve_entry(owner, &key) += 1;
    }
    if matches!(world.citizens[c_idx].task, CitizenTask::Sleep { .. }) {
        crate::world_gameplay::sleep::finish(world, c_idx);
    }
    if world.citizens[c_idx].task.mounted_at().is_some() {
        world.leave_furniture(c_idx);
    }
    if matches!(world.citizens[c_idx].task, CitizenTask::Eat { .. } | CitizenTask::SeekFood { .. } | CitizenTask::AwaitExit { .. }) {
        crate::survival_tasks::interrupt_meal(world, c_idx);
    }
    if matches!(world.citizens[c_idx].task, CitizenTask::Eat { .. } | CitizenTask::SeekBed { .. }
        | CitizenTask::Sleep { .. } | CitizenTask::AwaitExit { .. } | CitizenTask::Rescue { .. })
    {
        crate::survival_tasks::release_citizen_personal_locks(world, cid);
    }
    let citizen = &mut world.citizens[c_idx];
    citizen.path.clear();
    citizen.task = CitizenTask::Idle;
    citizen.held_tool = None;
    citizen.idle_timer = 0.0;
    citizen.set_anim(if citizen.carrying.is_some() { AnimState::CarryIdle } else { AnimState::Idle }, false);
}

//清障提示和实际派工共用采集物四周的可站立格。
pub(crate) fn collect_adjacent_cells_for_node(terrain: &VoxelWorld, node: &HarvestNode) -> Vec<IVec3> {
    //采集物本身有碰撞盒，只检查后来覆盖它的实心地形和建筑。
    if terrain.fixture_support_at(node.cell) { return Vec::new(); }
    let mut cells = Vec::new();
    let Some((mn, mx)) = node.collision_bounds() else {
        // 丝绸草无碰撞盒，可直接站在原地或四周
        return adjacent_or_self_cells(terrain, node.cell);
    };

    // 扫描 [mn.x, mx.x) x [mn.z, mx.z) 外圈 4 条正交邻边
    for x in mn.x..mx.x {
        for z in [mn.z - 1, mx.z] {
            try_push_stand_cell(terrain, x, z, node.cell.y, &mut cells);
        }
    }
    for z in mn.z..mx.z {
        for x in [mn.x - 1, mx.x] {
            try_push_stand_cell(terrain, x, z, node.cell.y, &mut cells);
        }
    }
    cells
}

// 优先收集目标格四周正交 4 邻接可站立格（站在货位/物品旁 1 格面朝目标弯腰操作）；四周全堵时才退回目标本身
pub(crate) fn adjacent_preferred_cells(terrain: &VoxelWorld, center: IVec3) -> Vec<IVec3> {
    let mut cells = Vec::with_capacity(4);
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        try_push_stand_cell(terrain, center.x + dx, center.z + dz, center.y, &mut cells);
    }
    if cells.is_empty() && terrain.is_walkable(center.x, center.y, center.z) {
        cells.push(center);
    }
    cells
}

pub(crate) fn adjacent_or_self_cells(terrain: &VoxelWorld, center: IVec3) -> Vec<IVec3> {
    let mut cells = Vec::new();
    if terrain.is_walkable(center.x, center.y, center.z) {
        cells.push(center);
    }
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        try_push_stand_cell(terrain, center.x + dx, center.z + dz, center.y, &mut cells);
    }
    cells
}

//按货物或工位的实际楼层找落脚点，地下室和楼板也能正常交接。
pub(crate) fn try_push_stand_cell(terrain: &VoxelWorld, x: i32, z: i32, ref_y: i32, out: &mut Vec<IVec3>) {
    for y in [ref_y, ref_y + 1, ref_y - 1] {
        if terrain.is_walkable(x, y, z) {
            out.push(IVec3::new(x, y, z));
            break;
        }
    }
}

//从投放点向外逐圈寻找空格，返回实际落地的数量。
pub fn spawn_drops_around(world: &mut GameWorld, center: IVec3, kind: ResourceId, count: usize) -> usize {
    spawn_local_drops(world, center, kind, count, None)
}

//从物品实际所在的楼层向邻格扩展，矿井和室内的货物不会穿过天花板。
pub(crate) fn drop_cells(world: &GameWorld, center: IVec3, count: usize, owner: Option<u8>) -> Vec<IVec3> {
    if count == 0 || !world.terrain.in_bounds(center.x, center.y, center.z) { return Vec::new(); }
    let eligible = |p: IVec3| {
        world.terrain.is_walkable(p.x, p.y, p.z) && world.terrain.get(p.x, p.y, p.z).is_air()
            && owner.is_none_or(|id| world.territory_at(p.as_vec3() + Vec3::new(0.5, 0.0, 0.5)) == id)
    };
    let occupied_cells = || world.dropped_items.iter().map(|d| d.cell).chain(
        world.stockpile_slots.iter().filter(|s| !s.is_available()).map(|s| s.cell));
    //单件落物优先原地处理，免去为每块矿石分配整张占用表。
    if count == 1 && eligible(center) && !world.is_plot_blocked_by_obstacle(center) && !world.construction_at(center)
        && !occupied_cells().any(|p| p == center)
    {
        return vec![center];
    }
    let occupied: HashSet<_> = occupied_cells().collect();
    let mut seen = HashSet::new();
    let mut queue = std::collections::VecDeque::new();
    let mut cells = Vec::new();
    //起点可以是桌子或树干本身，先在占地周围寻找相邻的落脚格。
    for radius in 0i32..=2 {
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                if dx.abs().max(dz.abs()) != radius { continue; }
                for dy in [0, -1, 1, -2] {
                    let p = center + IVec3::new(dx, dy, dz);
                    if eligible(p) {
                        seen.insert(p);
                        queue.push_back(p);
                        break;
                    }
                }
            }
        }
        if !queue.is_empty() { break; }
    }
    while let Some(p) = queue.pop_front() {
        if !occupied.contains(&p) && !world.is_plot_blocked_by_obstacle(p) && !world.construction_at(p) {
            cells.push(p);
            if cells.len() == count { break; }
        }
        for dir in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
            for dy in [0, 1, -1] {
                let next = p + dir + IVec3::Y * dy;
                if eligible(next) {
                    if seen.insert(next) { queue.push_back(next); }
                    break;
                }
            }
        }
    }
    cells
}

//在指定领地的空地生成物资，返回实际落地件数。
pub(crate) fn spawn_local_drops(world: &mut GameWorld, center: IVec3, kind: ResourceId, count: usize, owner: Option<u8>) -> usize {
    let cells = drop_cells(world, center, count, owner);
    for &cell in &cells { place_owned_resource(world, kind, cell, None, owner); }
    if cells.len() < count {
        log::warn!("在 {center} 附近找不到足够的可用地面，已放置 {}/{count}", cells.len());
    }
    cells.len()
}

//物品生成时结合本地群系和原始保鲜区间确定到期时间。
pub(crate) fn fresh_food(world: &mut GameWorld, kind: ResourceId) -> crate::storage::FoodState {
    let roll = world.next_rand_f32();
    crate::storage::FoodState::fresh_in_biome(&world.resources.get(kind).meta, world.tick_count, world.decay_per_hour(), roll)
}

//已存在的实物不能因地面拥挤而销毁。放不下的物品堆在交接点，保留品质和实际剩余份数。
pub(crate) fn drop_carried(world: &mut GameWorld, center: IVec3, item: CarriedItem) {
    drop_carried_for(world, center, item, None);
}

//受雇居民在其他城镇边界中断时，备料和顺路货物仍归原雇主。
pub(crate) fn drop_carried_for(world: &mut GameWorld, center: IVec3, item: CarriedItem, owner: Option<u8>) {
    let count = usize::from(item.stacks_left);
    if world.resources.get(item.resource_id()).meta.equipment.is_some() { world.equipment_dirty = true; }
    let cells = drop_cells(world, center, count, None);
    for i in 0..count {
        let cell = cells.get(i).copied().unwrap_or(center);
        let at = place_owned_resource(world, item.resource_id(), cell, None, owner);
        let drop = &mut world.dropped_items[at];
        drop.quality = item.quality;
        drop.maker = item.maker;
        drop.component_id = item.component_id.or(drop.component_id);
        if i == 0 { drop.food = item.food; drop.build_voxels = item.build_voxels; } else { drop.food.expires_at = item.food.expires_at; }
    }
}

//先确定散货归属再通知对应工坊，避免邻城收到错误的补料通知。
pub(crate) fn place_owned_resource(
    world: &mut GameWorld,
    kind: ResourceId,
    cell: IVec3,
    stored_slot: Option<usize>,
    harvest_owner: Option<u8>,
) -> usize {
    let id = world.alloc_entity_id();
    let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
    if let Some(idx) = stored_slot {
        let slot = &mut world.stockpile_slots[idx];
        slot.occupied_by = Some(id);
        slot.reserved_by = None;
    }
    let food = fresh_food(world, kind);
    world.spatial.layout.items += 1;
    world.dropped_items.push(DroppedItem {
        component_id: if world.resources.get(kind).tracked_object { std::num::NonZeroU32::new(id) } else { None },
        id,
        kind,
        quality: crate::storage::ItemQuality::Normal,
        maker: None,
        food,
        build_voxels: 0,
        cell,
        pos,
        stored_slot,
        harvest_owner,
        reserved_by: None,
        marked_for_loot: false,
        haul_retry_at: 0.0,
    });
    world.ledger.mark_dirty();
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    let index = world.dropped_items.len() - 1;
    if stored_slot.is_none() { world.stock_ground_item(index); }
    world.workshop_stock_added(world.drop_owner(&world.dropped_items[index]), kind);
    index
}

//只有同城且能走到同一处货源和仓库的居民，才能整趟接过尚未出发的预约。
fn handoff_nearer_pickup(world: &mut GameWorld, available: usize, pending: &mut [PendingAssignment]) -> Option<usize> {
    let citizen = &world.citizens[available];
    let limit = citizen.extra_pickups(world)?;
    let (feet, cid) = (citizen.cell_pos(), citizen.id);
    let mut best_gain = 0;
    let mut best = None;
    for job in pending {
        if let PendingAssignment::HaulPickup {
            citizen_idx, slot_idx, start, goals, ..
        } = job {
            let other = &world.citizens[*citizen_idx];
            if other.haul_stops.len() > limit || other.work_player() != citizen.work_player()
                || !world.topology.are_connected(feet, *start) { continue; }
            //箱柜、散货和收起家具统一比较可交接站位，隔墙的中心距离不参与交接。
            let (previous, next) = goals.iter().fold((i32::MAX, i32::MAX), |(old, new), &p|
                (old.min((p - *start).length_squared()), new.min((p - feet).length_squared())));
            let gain = previous - next;
            if gain > best_gain {
                best_gain = gain;
                best = Some((citizen_idx, *slot_idx, start));
            }
        }
    }
    let (worker, slot, start) = best?;
    let old = std::mem::replace(worker, available);
    let old_cid = world.citizens[old].id;
    for source in world.citizens[old].haul_sources() {
        if let HaulSource::Ground(id) = source
            && let Some(d) = world.dropped_items.iter_mut().find(|d| d.id == id && d.reserved_by == Some(old_cid)) {
            d.reserved_by = Some(cid);
        } else if let HaulSource::Deployed { id, .. } = source
            && let Some(f) = world.furniture.iter_mut().find(|f| f.id == id && f.reserved_by == Some(old_cid)) {
            f.reserved_by = Some(cid);
        }
    }
    if !is_container_slot(slot) {
        world.stockpile_slots[slot].reserved_by = Some(cid);
        for stop in &world.citizens[old].haul_stops {
            world.stockpile_slots[stop.slot_idx].reserved_by = Some(cid);
        }
    }
    world.citizens[available].haul_stops = std::mem::take(&mut world.citizens[old].haul_stops);
    world.citizens[available].task = std::mem::replace(&mut world.citizens[old].task, CitizenTask::Idle);
    *start = feet;
    Some(old)
}

//优先处理能补足城镇缺口的资源，缺口相同则找最近的可达落脚点。
fn pick_harvest_node(
    world: &GameWorld,
    start: IVec3,
    citizen_pos: Vec3,
    caps: JobCapabilities,
    farm_clear: bool,
    candidates: &crate::harvest::HarvestChoices,
) -> Option<(usize, Vec<IVec3>, f32)> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::pick_harvest_node"));
    let mut best = None;
    let limit = world.resources.harvesting.radius_squared(farm_clear);
    let rules = world.resources.labor_rules();
    let demand = f32::from(world.resources.harvesting.demand_limit);
    let gather = if caps.regular_harvest { rules.harvest } else { rules.farming_harvest };
    let clear = if caps.regular_harvest { rules.harvest } else { rules.clearing };
    let mut nearest = limit;
    let mut priority = 0.0;
    for (idx, score) in candidates.iter() {
        let n = &world.harvest_nodes[idx];
        let eligible = if farm_clear { n.clear_permanently } else { caps.can_gather(n.clear_permanently) };
        if n.reserved_by.is_some() || !eligible { continue; }
        //农夫先清理田边最近的障碍。其余采集按需求量和所属任务组计算分数。
        let (group, band) = if n.clear_permanently { (clear, rules.clear_item) } else { (gather, rules.harvest_resource) };
        let score = if farm_clear { 0.0 } else { group.priority.score(band.score(f32::from(score) / demand)) };
        let d = n.pos.distance_squared(citizen_pos);
        if score < priority || d >= limit || (score == priority && d >= nearest)
            || world.harvest_cooling_down(n.id) {
            continue;
        }
        let goals = collect_adjacent_cells_for_node(&world.terrain, n);
        if world.topology.any_connected(start, &goals) {
            priority = score;
            nearest = d;
            best = Some((idx, goals, score));
        }
    }
    best
}

//释放时只清除原预约人持有的地块。
pub(crate) fn release_plot_lock(plots: &mut [FarmPlotCell], plot_idx: usize, citizen_id: u32) {
    if let Some(plot) = plots.get_mut(plot_idx)
        && plot.reserved_by == Some(citizen_id)
    {
        plot.reserved_by = None;
    }
}

fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let mut diff = (b - a) % std::f32::consts::TAU;
    if diff > std::f32::consts::PI {
        diff -= std::f32::consts::TAU;
    } else if diff < -std::f32::consts::PI {
        diff += std::f32::consts::TAU;
    }
    a + diff * t
}

//已开挖的格在地形变更时移出索引，无需按坐标遍历整片矿区。
fn release_mine_lock(world: &mut GameWorld, zone_id: u32, cell: IVec3, cid: u32, mark_done: bool) {
    if let Some(z) = world.mining_zones.iter_mut().find(|z| z.id == zone_id)
        && let Some(&idx) = z.pending.get(&cell)
    {
        if mark_done {
            z.on_cell_mined(cell);
        } else if z.cells[idx].reserved_by == Some(cid) {
            z.cells[idx].reserved_by = None;
        }
    }
}

// 原地连续挖掘：直接从当前矿区外露格中挑选当前站位可直接挥镐触及的下一待挖格，免除反复重跑 A*
fn pick_inplace_next_mine_cell(
    world: &mut GameWorld,
    zone_id: u32,
    stand: IVec3,
    cid: u32,
) -> Option<IVec3> {
    let zi = world.mining_zones.iter().position(|z| z.id == zone_id && !z.paused)?;
    let mut best: Option<(usize, (u8, i32, i32))> = None;
    for &ci in &world.mining_zones[zi].exposed_indices {
        let Some(mc) = world.mining_zones[zi].cells.get(ci) else {
            continue;
        };
        if mc.done
            || mc.reserved_by.is_some()
            || !world.terrain.get(mc.cell.x, mc.cell.y, mc.cell.z).is_solid()
        {
            continue;
        }
        let d = mc.cell - stand;
        if (d.x.abs() + d.z.abs()) != 1 || d.y < -1 || d.y > 4 {
            continue;
        }
        if !mining_stand_goals(&world.terrain, mc.cell).contains(&stand) {
            continue;
        }
        let prio = mine_exposure_priority(&world.terrain, mc.cell);
        let rank = (prio, -mc.cell.y, ci as i32);
        if best.is_none_or(|(_, br)| rank < br) {
            best = Some((ci, rank));
        }
    }
    let (ci, _) = best?;
    let cell = world.mining_zones[zi].cells[ci].cell;
    world.mining_zones[zi].cells[ci].reserved_by = Some(cid);
    Some(cell)
}

// 原版 4 级外露优先度：0=顶面暴露（逐层下挖） / 1=多侧面暴露 / 2=单侧面暴露 / 3=其余外露格
fn mine_exposure_priority(terrain: &crate::voxel_world::VoxelWorld, cell: IVec3) -> u8 {
    if !terrain.get(cell.x, cell.y + 1, cell.z).is_solid() {
        return 0;
    }
    let open_sides = [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .iter()
        .filter(|&&(dx, dz)| !terrain.get(cell.x + dx, cell.y, cell.z + dz).is_solid())
        .count();
    if open_sides >= 2 {
        1
    } else if open_sides == 1 {
        2
    } else {
        3
    }
}

// 从矿区外露边界挑选距离工人最近、位于同一连通域且有合法站脚格的待挖掘体素格（单矿区上限 4 名工人 + 4 级外露优先）
fn pick_nearest_mine_cell(
    world: &mut GameWorld,
    owner: u8,
    start: IVec3,
    c_pos: Vec3,
    cid: u32,
) -> Option<(u32, IVec3, Vec<IVec3>)> {
    const MAX_WORKERS_PER_MINING_ZONE: usize = 4;
    let mut best = None;
    let mut rank = (u8::MAX, f32::MAX, usize::MAX, usize::MAX);
    for (zi, z) in world.mining_zones.iter().enumerate() {
        if z.owner != owner || z.paused {
            continue;
        }
        let active_workers = z
            .cells
            .iter()
            .filter(|c| !c.done && c.reserved_by.is_some())
            .count();
        if active_workers >= MAX_WORKERS_PER_MINING_ZONE {
            continue;
        }
        for &ci in &z.exposed_indices {
            let Some(mc) = z.cells.get(ci) else {
                continue;
            };
            if mc.done
                || mc.reserved_by.is_some()
                || world.cooldowns.is_cooling(FailureCooldowns::pack_cell(4, mc.cell), world.tick_count)
                || !world.terrain.get(mc.cell.x, mc.cell.y, mc.cell.z).is_solid()
            {
                continue;
            }
            let p = Vec3::new(mc.cell.x as f32 + 0.5, mc.cell.y as f32 + 0.5, mc.cell.z as f32 + 0.5);
            let prio = mine_exposure_priority(&world.terrain, mc.cell);
            let score = c_pos.distance_squared(p) - mc.cell.y as f32 * 6.0;
            if (prio, score, zi, ci) >= rank { continue; }
            let goals = mining_stand_goals(&world.terrain, mc.cell);
            if world.topology.any_connected(start, &goals) {
                rank = (prio, score, zi, ci);
                best = Some((zi, ci, goals));
            }
        }
    }
    let (zi, ci, goals) = best?;
    let zone = &mut world.mining_zones[zi];
    zone.cells[ci].reserved_by = Some(cid);
    Some((zone.id, zone.cells[ci].cell, goals))
}

//救援与物品落点在非警戒期间也可使用本城已部署的安全点。
pub(crate) fn town_safety_center(world: &GameWorld, owner: u8) -> Vec3 {
    if let Some(std_f) = world
        .furniture
        .iter()
        .find(|f| f.built && !f.should_restock && f.owner == owner && f.safety_point)
    {
        return std_f.pos;
    }
    world
        .players
        .iter()
        .find(|p| p.player_id == owner && p.is_camp_placed)
        .map(|p| Vec3::from_array(p.camp_center))
        .unwrap_or(world.camp_center)
}

//目标格必须与安全点相邻并连通，不能隔着围墙在外侧提前判为到达。
fn safety_point_goals(world: &GameWorld, alert: &crate::town::safety::Alert, start: IVec3) -> Vec<IVec3> {
    let region = world.topology.region_of(start);
    alert.centers().flat_map(|pos| adjacent_or_self_cells(&world.terrain, pos.floor().as_ivec3()))
        .filter(|&p| region == 0 || world.topology.region_of(p) == region).collect()
}
