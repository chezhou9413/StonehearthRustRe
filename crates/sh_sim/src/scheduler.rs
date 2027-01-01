use sh_assets::i18n::{self as lang, ExpectText as _};
mod labor;
mod mining;
mod paths;
mod recall;

use labor::Work;
pub(crate) use recall::LaborRequests;
use std::collections::{BTreeSet, HashSet};

use glam::{IVec3, Vec3};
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
use crate::nav::FailureCooldowns;
use crate::resources::{DroppedItem, HarvestNode};
use crate::storage::{CarriedItem, ItemQuality};
use crate::voxel_world::VoxelWorld;
use crate::world::GameWorld;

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
    ClearItem {
        citizen_idx: usize,
        item_id: u32,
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
            | Self::ClearItem { citizen_idx, .. }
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
    fallen: &mut Vec<usize>,
) {
    let _timing = sh_assets::profile::subsystem("sim.scheduler.movement_population", concat!(module_path!(), "::step_citizens_and_jobs"));
    //取走家具会重排仓柜下标，统一寻路时再从居民任务读取当前货位。
    let mut deliver_path_requests: Vec<usize> = Vec::new();
    let mut stranded_cargo = Vec::new();
    let mut idle_citizens: Vec<usize> = Vec::new();
    let mut wander_candidates: Vec<usize> = Vec::new();
    let mut destroyed_nodes = BTreeSet::new();

    for i in 0..world.citizens.len() {
        let _resident = sh_assets::profile::citizen(world.citizens[i].id, "sim.scheduler.move_execute");
        //本步未继续站岗时结清上一段，接敌、撤令和离开守卫点都走这里。
        if world.citizens[i].melee.post_tick.is_some_and(|tick| tick != world.tick_count) {
            world.finish_protection(i);
        }
        //在计时和寻路之前暂停，互动结束后从原来的动作帧和工作进度继续。
        if world.walk_response(&world.citizens[i]).is_some() { continue; }
        let previous_time = world.citizens[i].anim_time;
        //拉弓和防御用战斗时钟，地面步态按位移推进。
        let anim = world.citizens[i].anim_state;
        if !anim.is_bow_action() && !anim.is_defense() && anim.stride_speed().is_none() {
            let c = &mut world.citizens[i];
            let handling = c.anim_state.is_pickup() || matches!(c.anim_state, AnimState::CarryPutdown
                | AnimState::CarryPutdownMid | AnimState::CarryPutdownHigh | AnimState::PickupFromTable | AnimState::PutdownOnTable);
            c.anim_time += if handling { dt * c.gear.bonuses.handling }
                else if anim.is_melee_action() { dt * c.melee.action_speed.unwrap_or(1.0) }
                else { dt };
        }
        if world.citizens[i].prev_anim_state.stride_speed().is_none() {
            world.citizens[i].prev_anim_time += dt;
        }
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
            || matches!(citizen.task, CitizenTask::Sleep { .. } | CitizenTask::AwaitExit { .. })
            || (matches!(citizen.task, CitizenTask::Eat { .. }) && citizen.path.is_empty())
        {
            continue;
        }
        //水位上涨后，悬空或无路上浮的居民回到同一水柱的表面。保留梯段和水下工位。
        if citizen.path.is_empty() {
            let p = citizen.cell_pos();
            if world.terrain.get(p.x, p.y, p.z).is_water() && !world.terrain.is_ladder(p.x, p.y, p.z)
                && (matches!(citizen.task, CitizenTask::Idle | CitizenTask::Fight { .. })
                    || !world.terrain.is_walkable(p.x, p.y, p.z)) {
                let surface = world.terrain.water_stand(p);
                if surface != p && world.terrain.is_walkable(surface.x, surface.y, surface.z)
                    && !world.topology.are_connected(p, surface) {
                    world.citizens[i].pos.y = surface.y as f32;
                }
            }
        }
        let citizen = &world.citizens[i];
        if matches!(citizen.task, CitizenTask::Fight { .. }) { continue; }
        if let CitizenTask::Manual { direction, expires } = citizen.task {
            world.step_controlled_citizen(i, direction, expires);
        }
        let citizen = &world.citizens[i];
        //警戒撤回普通作业，保留救援和由牧师防区规则约束的战地治疗。
        if world.town(world.citizens[i].owner).town_alert
            && citizen.responds_to_alert(world)
            && !matches!(
                citizen.task,
                CitizenTask::Idle
                    | CitizenTask::MoveTo
                    | CitizenTask::Manual { .. }
                    | CitizenTask::Panic { .. }
                    | CitizenTask::DepartTown { .. }
                    | CitizenTask::Teleport { .. }
                    | CitizenTask::Rescue { .. }
                    | CitizenTask::ClericCare { .. }
                    | CitizenTask::HealPatient { magic: true, .. }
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
            let water_mult = if world.terrain.get(cur_cell.x, cur_cell.y, cur_cell.z).is_water() {
                if world.terrain.is_shallow_water_stand(cur_cell.x, cur_cell.y, cur_cell.z) { 0.6 } else { 0.35 }
            } else if world.terrain.is_road(cur_cell.x, cur_cell.y, cur_cell.z) {
                //道路提速 +20%，巧思之旗将道路加成放大 3 倍（+60%）
                1.0 + 0.20 * world.town(world.citizens[i].owner).road_speed_bonus_mult()
            } else {
                1.0
            };
            let banner_mult = world.campaigns.move_speed_mult();
            //闲逛和前往火塘用步行，接到工作后恢复正常速度。
            let strolling = matches!(world.citizens[i].task, CitizenTask::Idle | CitizenTask::AdmireFire { .. })
                && world.citizens[i].conversation.is_none() && world.citizens[i].carrying.is_none();
            let pace = match world.citizens[i].task {
                _ if strolling => world.resources.labor_rules().wander_speed,
                CitizenTask::Celebrate { round: 1.., .. } => world.resources.construction_rules().completion.walk_speed,
                CitizenTask::VictoryParty { .. } if world.party_strolling(world.citizens[i].owner) =>
                    world.resources.construction_rules().completion.walk_speed,
                CitizenTask::Farewell { .. } => 0.8,
                _ => 1.0,
            };
            let thorn_mult = world.bramble_pace(world.citizens[i].pos);
            let c = &world.citizens[i];
            let mut speed = c.effective_move_speed(world);
            //同一路点按剩余路程平滑跟速，转弯后沿用本人路径，不抄近路直穿障碍。
            if let CitizenTask::PatrolDuty { leader } = c.task
                && leader != c.id && let Some(lead) = world.citizens.by_id(leader)
                && !lead.path.is_empty() && lead.path.back() == c.path.back()
            {
                let gap = c.path.len() as f32 - lead.path.len() as f32;
                let pace = (1.0 + (gap - 2.0) * 0.1).clamp(0.6, 1.15);
                speed = speed.min(lead.effective_move_speed(world) * pace);
            }
            let lead_speed = match c.task {
                CitizenTask::AnimalWork(work) => work.lead_speed(world, c),
                _ => None,
            };
            if let Some(limit) = lead_speed { speed = speed.min(limit); }
            let from = world.citizens[i].pos;
            let mut rem_step = speed * water_mult * banner_mult * pace * thorn_mult * dt;
            let mut aborted = false;
            let mut climb_dir = 0i32;

            while rem_step > 1e-4 {
                let Some(&next_cell) = world.citizens[i].path.front() else {
                    break;
                };
                if !world.terrain.is_walkable(next_cell.x, next_cell.y, next_cell.z) {
                    match world.citizens[i].task {
                        CitizenTask::MineWork { .. } => mining::retarget(world, i, pathfind_budget),
                        CitizenTask::SeekFood { .. } => crate::survival_tasks::reroute_meal(world, i),
                        CitizenTask::FarmWork { .. } => farm_work::reroute(world, i, pathfind_budget),
                        CitizenTask::AnimalWork(work) if work.fetching_feed() => {
                            crate::animal_work::reroute_feed(world, i, pathfind_budget);
                        }
                        CitizenTask::TendPasture { .. } => crate::animal_work::reroute_feed(world, i, pathfind_budget),
                        CitizenTask::Planter(_) | CitizenTask::Activity(_) | CitizenTask::Alter(_) | CitizenTask::Fertilize(_) => interrupt_citizen_task(world, i, false),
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
                        CitizenTask::CollectTool(_) => world.reroute_promotion(i),
                        CitizenTask::ModWork { activity, .. } => activity.reroute(world, i),
                        CitizenTask::WorkSupply(trip) => trip.reroute(world, i),
                        CitizenTask::CraftDelivery(dest) => dest.reroute(world, i),
                        //先保留整趟预约，下一次推进会重新找合法取件或交付站位。
                        CitizenTask::ClericCare { .. } | CitizenTask::HaulPickup { .. }
                        | CitizenTask::HaulDeliver { .. } => world.citizens[i].path.clear(),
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
                //用连续的高度变化判断爬梯，避免跨过半格时反复切换搬运和攀爬动作。
                let is_vertical_climb = delta.y.abs() > 1e-4 && flat_dist <= 0.15;
                if is_vertical_climb {
                    climb_dir = if delta.y > 0.0 { 1 } else { -1 };
                    let probe = IVec3::new(next_cell.x, world.citizens[i].pos.y.floor() as i32, next_cell.z);
                    if let Some(normal) = world.ladder_normal_at(probe).or_else(|| world.ladder_normal_at(next_cell)) {
                        // 攀爬动画骨骼向局部 -Z 偏移站在梯外，朝向必须对准墙面（-normal）
                        let desired_yaw = (-normal.x as f32).atan2(-normal.y as f32);
                        world.citizens[i].yaw =
                            crate::walk::lerp_yaw(world.citizens[i].yaw, desired_yaw, (dt * 16.0).min(1.0));
                    }
                } else if flat_dist > 1e-4 {
                    climb_dir = 0;
                    let desired_yaw = delta.x.atan2(delta.z);
                    world.citizens[i].yaw =
                        crate::walk::lerp_yaw(world.citizens[i].yaw, desired_yaw, (dt * 11.0).min(1.0));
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
                    if let Some(patient) = world.citizens.by_id_mut(target_citizen_id).filter(|c| c.is_incapacitated() && c.rescue_reserved_by == Some(cid))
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
                } else if strolling {
                    AnimState::Walk
                } else {
                    //普通寻路使用跑步动作，位移仍按居民的实际速度结算。
                    AnimState::Run
                };
                world.citizens[i].move_anim(walk_anim, from);
            }
            continue;
        }

        //静止时只有离开水面、梯段和支撑物才会下落。
        let cur_c = world.citizens[i].cell_pos();
        if !world.terrain.is_deep_water_swim(cur_c.x, cur_c.y, cur_c.z)
            && !world.terrain.is_ladder(cur_c.x, cur_c.y, cur_c.z)
            && !world.terrain.is_solid_support(cur_c.x, cur_c.y - 1, cur_c.z)
        {
            let mut landed = false;
            for wy in (1..cur_c.y).rev() {
                //在梯口被打断时先抓住下方的有效梯段，避免直接落到梯脚。
                if (world.terrain.is_ladder(cur_c.x, wy, cur_c.z) || world.terrain.is_deep_water_swim(cur_c.x, wy, cur_c.z))
                    && world.terrain.is_walkable(cur_c.x, wy, cur_c.z)
                    || world.terrain.is_solid_support(cur_c.x, wy - 1, cur_c.z)
                        && !world.terrain.is_blocked(cur_c.x, wy, cur_c.z)
                {
                    world.citizens[i].pos.y = wy as f32;
                    landed = true;
                    break;
                }
            }
            if !landed {
                //落出世界的居民等本次派工结束后再移除，避免打乱其余任务的下标。
                if world.terrain.landing_y(cur_c) == 0 {
                    fallen.push(i);
                    continue;
                }
                //深坑内有阻挡时在周围三格寻找可站立的位置。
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
            CitizenTask::ConsumeNeed(work) => work.advance(world, i),
            CitizenTask::Dance { duration } => {
                let c = &mut world.citizens[i];
                if c.anim_time >= duration {
                    c.task = CitizenTask::Idle;
                    c.set_anim(AnimState::Idle, true);
                }
            }
            CitizenTask::Teleport { cell, duration } => {
                if world.citizens[i].anim_time >= duration { world.finish_teleport(i, cell); }
            }
            CitizenTask::LightFire(job) => job.step(world, i, pathfind_budget),
            CitizenTask::Planter(job) => job.step(world, i, dt, pathfind_budget),
            CitizenTask::Activity(job) => job.step(world, i, dt, pathfind_budget),
            CitizenTask::Alter(job) => job.step(world, i, dt, pathfind_budget),
            CitizenTask::Fertilize(job) => job.step(world, i, dt, pathfind_budget),
            CitizenTask::AdmireFire { pit, seat } => {
                if world.citizens[i].conversation.is_some() { continue; }
                if crate::firepit::rest_by_fire(world, i, pit, seat) { idle_citizens.push(i); }
            }
            CitizenTask::Pray { statue, action, played } => {
                crate::world_gameplay::prayer::perform(world, i, statue, action, played);
            }
            CitizenTask::VictoryParty { next } => world.join_victory_party(i, next, pathfind_budget),
            CitizenTask::Farewell { next } => world.join_farewell(i, next, pathfind_budget),
            CitizenTask::DepartTown { .. } => world.citizens[i].set_anim(AnimState::Idle, false),
            CitizenTask::Celebrate { site_id, round } => {
                crate::build_scheduler::completion::participate(world, i, site_id, round, pathfind_budget);
            }
            CitizenTask::Manual { .. } => {
                let c = &mut world.citizens[i];
                c.set_anim(if c.carrying.is_some() { AnimState::CarryIdle } else { AnimState::Idle }, false);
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

            CitizenTask::ClearItem { item_id, elapsed } => hauling::clearing::advance(world, i, item_id, elapsed, dt),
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

            CitizenTask::MineWork { .. } => mining::advance(world, i, dt, pathfind_budget),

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
                        //制作进度随工位保留，换人不再计算一次工速。
                        duration = batch_seconds.unwrap_or_else(|| {
                            let bench = world.workshops[job.index()].orders.iter()
                                .find(|o| o.id == order_id && o.owner == owner).and_then(|o| o.bench_id);
                            recipe.duration_at(&world.citizens[i], world, bench)
                        });
                        if batch_seconds.is_none() && let Some(first) = recipe.unattended_times.first() {
                            world.begin_processing(i, job, order_id, duration, first);
                            continue;
                        }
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
                            .find(|o| o.id == order_id).expect_text("sim.scheduler.worksheets_production_checked_attribution");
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

            CitizenTask::PatrolDuty { leader } => {
                let continuing = world.patrol_active(&world.citizens[i], leader);
                let c = &mut world.citizens[i];
                c.task = CitizenTask::Idle;
                c.idle_timer = if continuing { 0.0 } else { 0.35 };
                if !continuing { c.set_anim(AnimState::Idle, false); }
            }
            CitizenTask::Idle => {
                //脚下或头顶被占用时，先离开无效站位，取餐和派工才能找到连通区域。
                let feet = world.citizens[i].cell_pos();
                if !world.terrain.is_walkable(feet.x, feet.y, feet.z)
                    && let Some(exit) = world.blocked_stand_exit(i, feet)
                {
                    world.citizens[i].task = CitizenTask::MoveTo;
                    world.citizens[i].path.push_back(exit);
                    continue;
                }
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
                } else if world.citizens[i].buffs.dance_radius(&world.resources).is_some() {
                    let c = &world.citizens[i];
                    let dances = [AnimState::DanceHandsUp, AnimState::DanceShuffle, AnimState::DanceMonkey, AnimState::Laugh];
                    if !dances.contains(&c.anim_state) || c.anim_time >= 2.5 {
                        let next = dances[world.next_rand_u32() as usize % dances.len()];
                        world.citizens[i].set_anim(next, true);
                        world.citizens[i].idle_timer = 2.4;
                    }
                } else if world.citizens[i].buffs.guest_effects(&world.resources)
                    .any(|(_, _, e)| matches!(e, sh_assets::encounters::GuestEffectKind::Fog { .. })) {
                    world.citizens[i].set_anim(AnimState::Cower, false);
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
            CitizenTask::PetChat { .. } | CitizenTask::Eat { .. } | CitizenTask::Sleep { .. }
            | CitizenTask::AwaitExit { .. } | CitizenTask::Panic { .. } | CitizenTask::ClericCare { .. }
            | CitizenTask::Fight { .. } => {}
        }
    }

    world.finish_harvest_removals(&destroyed_nodes);
    //同一步开挖的地面先结算落点和通路，避免按已挖掉的矿层预约货物。
    if !world.spatial.opened_floors.is_empty() {
        let mut floors = std::mem::take(&mut world.spatial.opened_floors);
        world.settle_opened_floors(&floors, world.next_entity_id);
        floors.clear();
        world.spatial.opened_floors = floors;
        world.topology.ensure_fresh(&mut world.terrain);
    }
    sh_assets::profile::count("sim.scheduler.number_workers_appointed", idle_citizens.len());
    sh_assets::profile::count("sim.scheduler.pending_deliveries", deliver_path_requests.len());
    sh_assets::profile::count("sim.scheduler.we_re_gonna_have_call", stranded_cargo.len());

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
        && world.labor_requests.iter().all(LaborRequests::is_empty)
        && !world.unfinished_buildings().any(|s| s.plan.request_workers)) {
        return;
    }
    let budget = *pathfind_budget;

    //送货拥堵时轮流寻路，矿区有闲工可派时给新任务留一次机会。
    let free = budget - pending.len();
    let mining_waits = free > 1 && deliver_path_requests.len() >= free && !idle_citizens.is_empty()
        && world.mining_zones.iter().any(|z| !z.paused && z.active.is_empty() && !z.exposed_indices.is_empty());
    let delivery_limit = budget - usize::from(mining_waits);
    if deliver_path_requests.len() > delivery_limit - pending.len() {
        let shift = world.tick_count as usize % deliver_path_requests.len();
        deliver_path_requests.rotate_left(shift);
    }
    for c_idx in deliver_path_requests {
        let _resident = sh_assets::profile::citizen(world.citizens[c_idx].id, "sim.scheduler.distribution");
        if pending.len() >= delivery_limit {
            break;
        }
        let citizen = &world.citizens[c_idx];
        let CitizenTask::HaulDeliver { slot_idx } = citizen.task else { continue; };
        let destination = citizen.carrying.and_then(|kind|
            reserved_destination(world, slot_idx, citizen.id, citizen.work_player(), kind, None));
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
    let mut has_open_input_bin = false;
    let mut needs_fuel = false;
    for f in &world.furniture {
        if f.built && !f.should_restock && let Some(st) = &f.storage
            && st.is_input_bin && st.free_slots() > 0 && st.receiving() {
            has_open_input_bin = true;
            if st.fuel.is_some() { needs_fuel = true; break; }
        }
    }
    //收起任务本身就是货源，地面没有散货时也要派人。
    let has_furniture_items = world.furniture.iter().any(|f| {
        if !f.built { return false; }
        if f.should_restock { return f.reserved_by.is_none(); }
        f.storage.as_ref().is_some_and(|st| st.can_supply_haul(world, has_open_input_bin, needs_fuel))
    });
    let has_haul_items = has_furniture_items || world.has_ground_cargo(has_open_input_bin);
    let has_free_slots = world.stockpile_slots.iter().any(|s| s.is_available())
        || world
            .furniture
            .iter()
            .any(|f| f.built && !f.should_restock && f.storage.as_ref().is_some_and(|st| !st.is_output_box && st.free_slots() > 0));
    let mut labor = labor::Labor::collect(world, has_haul_items && has_free_slots, build_search);
    //本轮派工只变更预约，直到下一次模拟推进才移除采集点。
    let harvest_candidates: Vec<_> = world.harvest_index.marked_indices()
        .filter(|&i| {
            let node = &world.harvest_nodes[i];
            node.reserved_by.is_none() && node.ready_for_work() && !world.harvest_waits_for_space(node)
        })
        .collect();
    let has_marked_nodes = !harvest_candidates.is_empty();
    let has_farm_obstacles = harvest_candidates.iter().any(|&i| world.harvest_nodes[i].clear_permanently);
    //按城镇记住抢收优先级。其他工作已接走所有农夫时无需生成选田列表。
    let mut harvest_ready = [None; crate::MAX_TOWNS];
    let mut farm_jobs = None;
    let has_ready_traps = world.trapping_zones.iter().any(crate::TrappingZone::needs_patrol);

    //普通派工从上次让出时间的位置接续。
    if !idle_citizens.is_empty() {
        let shift = world.dispatch_cursor % idle_citizens.len();
        idle_citizens.rotate_left(shift);
        world.dispatch_cursor = world.dispatch_cursor.wrapping_add(1);
        if world.has_gear_requests() {
            idle_citizens.sort_by_key(|&i| !world.manual_gear_requested(i));
        }
    }

    crate::work_supplies::prioritize_apprentices(world, &mut idle_citizens);
    let mut craft_stock = crate::work_supplies::CraftDispatch::default();
    let mut mod_work = crate::mod_work::Dispatch::default();
    let mut harvest_choices = std::collections::HashMap::<u8, crate::harvest::HarvestChoices>::new();
    let mut no_choices = crate::harvest::HarvestChoices::default();
    let mut harvest_demand = std::collections::HashMap::<u8, crate::harvest::HarvestDemand>::new();
    let mut fire_targets = world.unassigned_fires();
    let mut engineer_jobs = None;
    let mut activity_stations = None;
    let mut yield_idle = false;
    let urgent = !world.spatial.buildings.open.is_empty() || world.towns.iter().any(|town| town.town_alert);
    'worker: for (slot, c_idx) in idle_citizens.into_iter().enumerate() {
        //每轮至少给一名工人机会，召回和已有预约继续在当前步内完成。
        if !yield_idle && slot > 0
            && world.dispatch_deadline.is_some_and(|end| std::time::Instant::now() >= end) {
            yield_idle = true;
            world.dispatch_cursor = world.dispatch_cursor.wrapping_add(slot - 1);
            sh_assets::profile::count("sim.scheduler.i_m_sending_job_renew", 1);
        }
        let notice = recalled.get(c_idx).copied().flatten();
        if yield_idle && !urgent && notice.is_none() {
            if recalled.is_empty() { break; }
            continue;
        }
        let c = &world.citizens[c_idx];
        let _resident = sh_assets::profile::citizen(c.id, "sim.scheduler.send_job");
        let equipment = world.gear_requested(c_idx);
        if let Some(caps) = notice {
            //巡逻只为接诊和领取装备让路，其他在途作业不受召回影响。
            if !matches!(c.task, CitizenTask::Idle | CitizenTask::AdmireFire { .. })
                && !((caps.heal || equipment) && matches!(c.task, CitizenTask::PatrolDuty { .. })) { continue; }
        } else if pending.len() >= *pathfind_budget {
            if recalled.is_empty() { break; }
            continue;
        }
        //安装工可能已请居民让出家具占地，抵达外围前不再派发第二条路线。
        if matches!(c.task, CitizenTask::MoveTo | CitizenTask::Manual { .. }) { continue; }
        let (cid, c_pos, start, owner, c_owner) = (c.id, c.pos, c.cell_pos(), c.owner, c.work_player());
        let mut caps = notice.unwrap_or_else(|| JobCapabilities::for_citizen(world, c));
        caps.herd &= c.job == JobId::Shepherd && !world.pasture_zones.is_empty();

        //封口避让和拆架撤离先于普通工作，召回时保留原来的撤离路线。
        if let Some(goals) = rooftop_evacuation_goals(world, c, false, &mut labor.build_search) {
            if notice.is_none() {
                pending.push(PendingAssignment::EvacuateRoof { citizen_idx: c_idx, start, goals });
            }
            continue;
        }
        if notice.is_none() {
            let c = &world.citizens[c_idx];
            if world.current_order(c).0 != crate::PartyOrder::None { continue; }
            let town = world.town(owner);
            if town.town_alert && c.responds_to_alert(world) {
                if !world.at_safety_point(c) {
                    let goals = safety_point_goals(world, &town.safety, start);
                    if !goals.is_empty() {
                        pending.push(PendingAssignment::RunToSafety { citizen_idx: c_idx, start, goals });
                        continue;
                    }
                }
                world.citizens[c_idx].idle_timer = 0.6;
                continue;
            }
            if yield_idle || world.on_expedition(c) { continue; }
        }

        //舞步之间只在近处走动，不抢占救援、疏散与主动下达的小队命令。
        if world.citizens[c_idx].buffs.dance_radius(&world.resources).is_some() {
            if notice.is_none() { wander_candidates.push(c_idx); }
            continue;
        }
        //玩家指定的开堆使用采集权限。可用设施按轮收集，拆取和普通设施复用同一批候选。
        if caps.harvest && caps.regular_harvest && !world.resources.activities.piles.is_empty() {
            let stations = activity_stations.get_or_insert_with(|| world.available_stations());
            if !stations.is_empty() && world.dispatch_activity(c_idx, pathfind_budget, stations, true) { continue; }
        }
        let farm_clear = caps.farm && has_farm_obstacles;
        let field = if caps.harvest_field && !world.farm_plots.is_empty() {
            let ready = harvest_ready[owner as usize].get_or_insert_with(|| fields::FieldJobs::can_harvest(world, owner));
            if *ready { Some(1.0) } else { caps.farm.then_some(0.0) }
        } else { None };
        let trap = if caps.trap && has_ready_traps {
            world.trap_patrol_goal(c_idx, |id| pending.iter()
                .any(|p| matches!(p, PendingAssignment::TrapPatrol { zone_id, .. } if *zone_id == id)))
        } else { None };
        let order = labor.order(world.resources.labor_rules(), caps, equipment, !fire_targets.is_empty(), field, trap.map(|t| t.3));
        for work in order {
            //并行寻路已经占用的名额不可挪用。接诊和工坊认领不在这一刻寻路。
            if pending.len() >= *pathfind_budget && !matches!(work, Work::Heal | Work::Craft) { continue; }
            let assigned = match work {
                Work::Equipment => world.dispatch_upgrade(c_idx, pathfind_budget),
                Work::Fire => {
                    let lit = crate::firepit::dispatch(world, c_idx, &mut fire_targets);
                    if lit { *pathfind_budget -= 1; }
                    lit
                }
                Work::Heal => crate::survival_tasks::try_dispatch_medic(world, c_idx),
                Work::Craft => crate::work_supplies::assign_craft(world, c_idx, &mut craft_stock)
                    || world.dispatch_planter(c_idx, pathfind_budget),
                Work::Mod => mod_work.assign(world, c_idx, sh_assets::native::automation::Stage::Profession),
                Work::Patrol => {
                    let Some((leader, goal)) = world.patrol_waypoint(c_idx) else { continue };
                    pending.push(PendingAssignment::Patrol { citizen_idx: c_idx, start, goal, leader });
                    true
                }
                Work::Herd(kind) => {
                    let mut remaining = *pathfind_budget - pending.len();
                    let assigned = crate::animal_work::dispatch(world, c_idx, kind, &mut remaining);
                    *pathfind_budget = remaining + pending.len();
                    assigned
                }
                Work::Trap => {
                    let (zone_id, cell, survey, _) = trap.expect_text("sim.scheduler.hunting_mission_should_chosen_hunting");
                    let goals = adjacent_preferred_cells(&world.terrain, cell);
                    pending.push(PendingAssignment::TrapPatrol { citizen_idx: c_idx, zone_id, cell, survey, start, goals });
                    true
                }
                Work::Refill | Work::Repair => {
                    let jobs = engineer_jobs.get_or_insert_with(|| crate::survival_tasks::EngineerJobs::collect(world));
                    jobs.dispatch(world, c_idx, matches!(work, Work::Refill), pathfind_budget)
                }
                Work::Site(kind) => {
                    let Some(job) = labor.site(world, c_idx, caps.build, kind) else { continue };
                    pending.push(job);
                    true
                }
                Work::Field => {
                    let farm_jobs = farm_jobs.get_or_insert_with(|| fields::FieldJobs::collect(world, None));
                    //先收成熟作物和枯株，再清障和整地。清障仍按距离选择，不占用不可达工位。
                    let mut offer = farm_jobs.offer(world, c_idx, !caps.farm, &mut harvest_demand);
                    use ironvoxel::ai::{Behavior::*, Status};
                    #[derive(Clone, Copy)]
                    enum Field { Ready, Blocked, Clear, Tend, Fertilize }
                    const PLAN: ironvoxel::ai::Behavior<'static, Field> = Select(&[
                        Sequence(&[Leaf(Field::Ready), Leaf(Field::Tend)]),
                        Sequence(&[Leaf(Field::Blocked), Leaf(Field::Clear)]),
                        Leaf(Field::Tend),
                        Leaf(Field::Fertilize),
                    ]);
                    let result = PLAN.tick(&mut |action| match action {
                        Field::Ready if matches!(offer, Some((_, FarmWorkKind::Harvest, _))) => Status::Done,
                        Field::Blocked if farm_clear => Status::Done,
                        Field::Tend => {
                            let Some((plot_idx, kind, goals)) = offer.take() else { return Status::Failed };
                            farm_jobs.reserve(world, plot_idx, c_idx, &mut harvest_demand);
                            pending.push(PendingAssignment::FarmWork { citizen_idx: c_idx, plot_idx, kind, start, goals });
                            Status::Done
                        }
                        Field::Fertilize if caps.farm && world.job_benefits(&world.citizens[c_idx]).fertilize => {
                            let choices = farm_jobs.fertilizer(world, owner);
                            if choices.is_empty() || !world.dispatch_fertilizer(c_idx, choices, pathfind_budget) {
                                return Status::Failed;
                            }
                            labor.invalidate_boxes(owner);
                            Status::Done
                        }
                        Field::Clear => {
                            let choices = harvest_choices.entry(c_owner)
                                .or_insert_with(|| crate::harvest::HarvestChoices::collect(world, c_owner, &harvest_candidates));
                            let Some((idx, goals, _)) = pick_harvest_node(world, start, c_pos, caps, true, choices)
                                else { return Status::Failed };
                            if !ironvoxel::ai::claim(&mut world.harvest_nodes[idx].reserved_by, cid) { return Status::Failed; }
                            let node = &world.harvest_nodes[idx];
                            harvest_demand.entry(c_owner).or_default().reserve_node(world, &world.citizens[c_idx], node);
                            pending.push(PendingAssignment::Harvest { citizen_idx: c_idx, node_id: node.id, start, goals });
                            Status::Running
                        }
                        _ => Status::Failed,
                    });
                    result != Status::Failed
                }
                Work::Simple => {
                    //只有前面的工作都未能开工，才按本城缺口计算野外资源评分。
                    let choices = if has_marked_nodes && (caps.harvest || caps.clear) {
                        let choices = harvest_choices.entry(c_owner)
                            .or_insert_with(|| crate::harvest::HarvestChoices::collect(world, c_owner, &harvest_candidates));
                        if !choices.is_empty() {
                            let demand = harvest_demand.entry(c_owner).or_default();
                            choices.rank(world, c_owner, world.topology.region_of(start), demand);
                        }
                        choices
                    } else { &mut no_choices };
                    let Some(job) = labor.simple(world, c_idx, caps, choices) else { continue };
                    if let PendingAssignment::Harvest { node_id, .. } = &job {
                        let node = world.harvest_node(*node_id).expect_text("sim.scheduler.pick_up_point_s_just");
                        harvest_demand.entry(c_owner).or_default().reserve_node(world, &world.citizens[c_idx], node);
                    }
                    pending.push(job);
                    true
                }
            };
            if assigned {
                //派工期间只有领料任务会改变共享箱柜的可用库存，搬运自身在预约时按件扣减。
                match work {
                    Work::Equipment | Work::Heal | Work::Craft | Work::Mod | Work::Herd(_) => labor.invalidate_boxes(owner),
                    Work::Fire => labor.invalidate_boxes(c_owner),
                    _ => {}
                }
                continue 'worker;
            }
        }
        if notice.is_some() {
            if pending.len() >= *pathfind_budget { recall::defer(world, c_idx, caps); }
            continue;
        }
        if pending.len() >= *pathfind_budget { continue; }

        if caps.mod_work && world.dispatch_alteration(c_idx, pathfind_budget) {
            labor.invalidate_boxes(owner);
            continue;
        }
        if notice.is_none() && caps.mod_work && !world.resources.activities.is_empty() {
            let stations = activity_stations.get_or_insert_with(|| world.available_stations());
            if !stations.is_empty() && world.dispatch_activity(c_idx, pathfind_budget, stations, false) { continue; }
        }

        //空闲工作只使用本轮尚未领到常规任务的居民。
        if caps.mod_work && mod_work.assign(world, c_idx, sh_assets::native::automation::Stage::Idle) {
            labor.invalidate_boxes(owner);
            continue;
        }
        //散货少、空闲人多时，把尚未出发的拾取任务交给离货更近的居民。
        let c_idx = if caps.haul && labor.haul {
            handoff_nearer_pickup(world, c_idx, &mut pending).unwrap_or(c_idx)
        } else {
            c_idx
        };
        if matches!(world.citizens[c_idx].task, CitizenTask::AdmireFire { .. }) { continue; }
        //只为自己能接的工种短等，停工和无关工种等到新通知再派工。
        let busy = labor.busy(caps) || field.is_some() || (caps.harvest || caps.clear) && has_marked_nodes;
        if busy && world.citizens[c_idx].idle_rounds < 5 {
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

    let mut occupied = HashSet::new();
    if !wander_candidates.is_empty() {
        occupied.extend(world.guest_seats());
        for c in &world.citizens {
            occupied.insert(c.cell_pos());
            if let Some(&goal) = c.path.back() { occupied.insert(goal); }
        }
    }
    let mut seats = if wander_candidates.is_empty() { Vec::new() } else { crate::firepit::seats(world, &occupied) };
    for c_idx in wander_candidates {
        if pending.len() >= *pathfind_budget {
            break;
        }
        let _resident = sh_assets::profile::citizen(world.citizens[c_idx].id, "sim.scheduler.patrol_leisure");
        let start = world.citizens[c_idx].cell_pos();
        //离水和下梯可能跨越多层，不能只在当前高度上下各一格挑选散步终点。
        if world.terrain.get(start.x, start.y, start.z).is_water() || world.terrain.is_ladder(start.x, start.y, start.z) {
            *pathfind_budget -= 1;
            let path = crate::pathfinder::nearby_path(&world.terrain, start, |_, _| true,
                |p| world.terrain.is_dry_stand(p) && !world.terrain.is_portal(p.x, p.y, p.z) && !occupied.contains(&p));
            let c = &mut world.citizens[c_idx];
            if let Some(path) = path {
                let goal = *path.last().unwrap();
                occupied.insert(goal);
                seats.retain(|s| s.cell != goal);
                c.path = path.into();
                c.path_fail_streak = 0;
            } else {
                c.idle_timer = 2.4;
            }
            continue;
        }
        if let Some(radius) = world.citizens[c_idx].buffs.dance_radius(&world.resources) {
            if let Some(goal) = wander_goal(world, c_idx, &occupied, Some(radius)) {
                occupied.insert(goal);
                seats.retain(|s| s.cell != goal);
                pending.push(PendingAssignment::Wander { citizen_idx: c_idx, start, goal, next_wait: 0.0, fire: None });
            } else {
                world.citizens[c_idx].idle_timer = 2.4;
            }
            continue;
        }
        if world.citizens[c_idx].job.is_combat() && world.citizens[c_idx].party.is_some() {
            world.citizens[c_idx].idle_timer = 1.0;
            continue;
        }
        if world.idle_despair(c_idx) { continue; }
        if !seats.is_empty() && let Some((pit, goal)) = crate::firepit::choose(world, c_idx, &mut seats) {
            occupied.insert(goal);
            pending.push(PendingAssignment::Wander { citizen_idx: c_idx, start, goal, next_wait: 0.0, fire: Some(pit) });
            continue;
        }
        let next_wait = 2.0 + world.next_rand_f32() * 4.5;
        if let Some(goal) = wander_goal(world, c_idx, &occupied, None) {
            occupied.insert(goal);
            seats.retain(|s| s.cell != goal);
            pending.push(PendingAssignment::Wander {
                citizen_idx: c_idx,
                start,
                goal,
                next_wait,
                fire: None,
            });
        } else {
            world.citizens[c_idx].idle_timer = next_wait;
        }
    }

    resolve_pending_jobs(world, pending, pathfind_budget, failed_this_frame);
}

//优先在住处附近散步。身处矿洞或楼层时沿脚下的地面选点，避开梯口和他人的落脚点。
fn wander_goal(world: &mut GameWorld, i: usize, occupied: &HashSet<IVec3>, dance: Option<i32>) -> Option<IVec3> {
    let c = &world.citizens[i];
    let start = c.cell_pos();
    let [min, max] = dance.map_or_else(|| world.resources.labor_rules().wander_radius.map(i32::from), |r| [1, r]);
    let home = if dance.is_some() { start } else { c.home_cell };
    let offset = home - start;
    let near_home = offset.abs().max_element() <= max && world.topology.are_connected(start, home);
    let origin = if near_home { home } else { start };
    for p in world.placement_cells(origin, min, max) {
        for y in [p.y, p.y + 1, p.y - 1] {
            let goal = p.with_y(y);
            if (goal - start).abs().max_element() < min || occupied.contains(&goal)
                || !near_home && offset.abs().max_element() > max && (goal - home).length_squared() > offset.length_squared()
                || !world.topology.are_connected(start, goal)
                || !world.terrain.is_dry_stand(goal) || world.terrain.is_portal(goal.x, y, goal.z) { continue; }
            return Some(goal);
        }
    }
    None
}

//统一消耗本帧的寻路名额，并按派工顺序提交寻路结果。
fn resolve_pending_jobs(
    world: &mut GameWorld,
    pending: Vec<PendingAssignment>,
    pathfind_budget: &mut usize,
    failed_this_frame: &mut [bool],
) {
    let _timing = sh_assets::profile::subsystem("sim.scheduler.parallel_search_submission", concat!(module_path!(), "::resolve_pending_jobs"));
    if pending.is_empty() { return; }
    sh_assets::profile::count("sim.scheduler.parallel_workers", pending.len());
    *pathfind_budget = pathfind_budget.saturating_sub(pending.len());

    let results = paths::resolve(world, &pending);
    let fail_scale = world.time_scale.max(1.0);
    for (job, path_opt) in pending.into_iter().zip(results) {
        if path_opt.is_none() { sh_assets::profile::count("sim.scheduler.i_ve_lost_my_job", 1); }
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
                        if let Some(item) = world.dropped_items.by_id_mut(id) {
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
            PendingAssignment::ClearItem { citizen_idx, item_id, .. } => {
                let worker = &mut world.citizens[citizen_idx];
                if let Some(path) = path_opt {
                    worker.path = path.into();
                    worker.path_fail_streak = 0;
                    worker.idle_rounds = 0;
                    worker.task = CitizenTask::ClearItem { item_id, elapsed: 0.0 };
                } else {
                    let who = worker.id;
                    hauling::clearing::release(world, item_id, who, true);
                    on_citizen_path_failed(world, citizen_idx, fail_scale, failed_this_frame);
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
                        BuildWorkKind::DigFoundation { .. } => world.resources.construction_rules().mine_duration,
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
                    mining::begin(world, citizen_idx, zone_id, cell);
                } else {
                    world.cooldowns.mark_failed(FailureCooldowns::pack_cell(4, cell), world.tick_count);
                    mining::release(world, zone_id, cell, cid);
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
                    //闲逛失败不影响接工资格，也不对同一座位逐帧重新寻路。
                    world.citizens[citizen_idx].idle_timer = next_wait.max(1.5);
                }
            }
        }
    }
}

//寻路失败后逐次延长等待，同一帧的后续模拟步跳过本次失败的目标。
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
        CitizenTask::Planter(crate::planters::PlanterWork { id, pickup, .. })
        | CitizenTask::Activity(crate::activities::Work { id, pickup, .. }) => {
            crate::work_supplies::release_source(world, pickup, cid);
            world.release_furniture(id, cid);
        }
        CitizenTask::Alter(work) => work.release(world, cid),
        CitizenTask::Fertilize(work) => work.release(world, cid),
        CitizenTask::ConsumeNeed(work) => work.release(world, cid),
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
        CitizenTask::ClearItem { item_id, .. } => hauling::clearing::release(world, item_id, cid, backoff_build),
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
                && let Some(item) = world.dropped_items.by_id_mut(id).filter(|d| d.reserved_by == Some(cid)) {
                item.reserved_by = None;
            }
            world.rev_world_state = world.rev_world_state.wrapping_add(1);
        }
        CitizenTask::WorkSupply(trip) => crate::work_supplies::release(world, trip, cid, backoff_build),
        CitizenTask::BuildWork { kind, .. } => {
            release_build_lock(world, kind, cid, backoff_build);
        }
        CitizenTask::MineWork { zone_id, cell, .. } => {
            mining::release(world, zone_id, cell, cid);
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
    world.return_carried_reserve(c_idx);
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
        return adjacent_or_self_cells(terrain, terrain.water_stand(node.cell));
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

//地面交接和农活都要求同格，或高度差不超过一格的正交邻格。
pub(crate) fn within_reach(stand: IVec3, target: IVec3) -> bool {
    let delta = (stand - target).abs();
    stand == target || (delta.x + delta.z == 1 && delta.y <= 1)
}

//同格和四邻都可以交接散货，取货、送货和改派按同一范围选点。
pub(crate) fn adjacent_or_self_cells(terrain: &VoxelWorld, center: IVec3) -> Vec<IVec3> {
    let mut cells = Vec::with_capacity(5);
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
    for &cell in &cells { place_owned_resource(world, kind, cell, ItemQuality::Normal, owner); }
    if cells.len() < count {
        log::warn!("{}", lang::trf("sim.scheduler.yes_we_t_find_enough", &[format_args!("{center}"), format_args!("{}", cells.len()), format_args!("{count}")]));
    }
    cells.len()
}

//物品生成时结合本地群系和原始保鲜区间确定到期时间。
pub(crate) fn fresh_food(world: &mut GameWorld, kind: ResourceId, quality: ItemQuality) -> crate::storage::FoodState {
    let roll = world.next_rand_f32();
    crate::storage::FoodState::fresh_in_biome(&world.resources.get(kind).meta, world.tick_count, world.decay_per_hour(), roll,
        world.resources.modifiers.for_item(kind).food_shelf_life[quality as usize - 1])
}

//物品保留归属、品质和剩余份数，地面拥挤时堆放在交接点。
pub(crate) fn drop_carried_for(world: &mut GameWorld, center: IVec3, item: CarriedItem, owner: Option<u8>) {
    let count = usize::from(item.stacks_left);
    if world.resources.get(item.resource_id()).meta.equipment.is_some() { world.equipment_dirty = true; }
    let cells = drop_cells(world, center, count, None);
    for i in 0..count {
        let cell = cells.get(i).copied().unwrap_or(center);
        let unit = if i == 0 { item } else {
            CarriedItem { component_id: None, build_voxels: 0, ..item.unopened_unit(&world.resources) }
        };
        place_owned_item(world, unit, cell, None, owner);
    }
}

//新产出的散货先确定品质和保质期，再按实物入库。
pub(crate) fn place_owned_resource(
    world: &mut GameWorld,
    kind: ResourceId,
    cell: IVec3,
    quality: ItemQuality,
    harvest_owner: Option<u8>,
) -> usize {
    let item = CarriedItem::fresh(world, kind, quality);
    place_owned_item(world, item, cell, None, harvest_owner)
}

//实物属性必须在库存检查之前就位，过期食物不能按新餐篮入库。
pub(crate) fn place_owned_item(
    world: &mut GameWorld,
    item: CarriedItem,
    cell: IVec3,
    stored_slot: Option<usize>,
    harvest_owner: Option<u8>,
) -> usize {
    let kind = item.resource_id();
    //水下掉落沿同一水柱浮起，实体内的散货只在附近有合法落点时移出。
    let cell = if stored_slot.is_none() {
        let surface = world.terrain.water_stand(cell);
        if world.terrain.get(surface.x, surface.y, surface.z).is_solid() {
            drop_cells(world, surface, 1, harvest_owner).into_iter().next().unwrap_or(surface)
        } else { surface }
    } else { cell };
    let index = place_ground_item(world, item, cell, stored_slot, harvest_owner);
    if stored_slot.is_none() { world.stock_ground_item(index); }
    let owner = world.drop_owner(&world.dropped_items[index]).unwrap();
    if world.dropped_items[index].stored_slot.is_none() { world.request_hauling(owner); }
    world.workshop_stock_added(owner, kind);
    index
}

//只登记地面实体和空间索引，营地物资不触发城镇入库与补料。
pub(crate) fn place_ground_item(
    world: &mut GameWorld,
    item: CarriedItem,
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
    let kind = item.resource_id();
    let component_id = item.component_id.or_else(|| {
        if world.resources.get(kind).tracked_object { std::num::NonZeroU32::new(id) } else { None }
    });
    world.spatial.layout.items += 1;
    world.dropped_items.push(DroppedItem {
        component_id,
        id,
        kind,
        quality: item.quality,
        maker: item.maker,
        food: item.food,
        build_voxels: item.build_voxels,
        cell,
        pos,
        stored_slot,
        harvest_owner,
        camp_loot: None,
        reserved_by: None,
        loot_requested_by: None,
        haul_paused: false,
        clear_requested_by: None,
        haul_retry_at: 0.0,
    });
    world.ledger.mark_dirty();
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    let index = world.dropped_items.len() - 1;
    if let Some(cargo) = world.spatial.cargo.get_mut() {
        cargo.add(index, &world.dropped_items[index], &world.stockpile_slots, &world.resources);
    }
    index
}

//只有同城且能走到同一处货源和仓库的居民，才能整趟接过尚未出发的预约。
fn handoff_nearer_pickup(world: &mut GameWorld, available: usize, pending: &mut [PendingAssignment]) -> Option<usize> {
    let citizen = &world.citizens[available];
    let room = citizen.carry_capacity(world).checked_sub(citizen.carry_weight(world))?;
    let (feet, cid) = (citizen.cell_pos(), citizen.id);
    let mut best_gain = 0;
    let mut best = None;
    for job in pending {
        if let PendingAssignment::HaulPickup {
            citizen_idx, slot_idx, start, goals, ..
        } = job {
            let other = &world.citizens[*citizen_idx];
            if other.work_player() != citizen.work_player() || !world.topology.are_connected(feet, *start)
                || !other.haul_fits(world, room) { continue; }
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
            && let Some(d) = world.dropped_items.by_id_mut(id).filter(|d| d.reserved_by == Some(old_cid)) {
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
    for (order, idx, score) in candidates.nearby(citizen_pos, limit) {
        let n = &world.harvest_nodes[idx];
        let eligible = if farm_clear { n.clear_permanently } else { caps.can_gather(n.clear_permanently) };
        if n.reserved_by.is_some() || !eligible { continue; }
        //农夫先清理田边最近的障碍。其余采集按需求量和所属任务组计算分数。
        let (group, band) = if n.clear_permanently { (clear, rules.clear_item) } else { (gather, rules.harvest_resource) };
        let score = if farm_clear { 0.0 } else { group.priority.score(band.score(f32::from(score) / demand)) };
        let d = n.pos.distance_squared(citizen_pos);
        if score < 0.0 || (!n.uproot && d >= limit) { continue; }
        //手动伐木和清障优先于反复再生的自动采摘，跨工种比较仍用原分数。
        let priority = if n.auto_harvest { score - 1.0 } else { score };
        ironvoxel::ai::Task::offer(&mut best, priority, d, order, || {
            if world.harvest_cooling_down(n.id) { return None; }
            let goals = collect_adjacent_cells_for_node(&world.terrain, n);
            world.topology.any_connected(start, &goals).then_some((idx, goals, score))
        });
    }
    best.map(|task| task.payload)
}

//释放时只清除原预约人持有的地块。
pub(crate) fn release_plot_lock(plots: &mut [FarmPlotCell], plot_idx: usize, citizen_id: u32) {
    if let Some(plot) = plots.get_mut(plot_idx) {
        ironvoxel::ai::release(&mut plot.reserved_by, citizen_id);
    }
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
