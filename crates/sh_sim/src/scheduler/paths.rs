use glam::IVec3;
use rayon::prelude::*;
use sh_assets::profile;

use super::{GameWorld, PendingAssignment};
use crate::pathfinder::{FastMap, find_path, work_path};

//目标顺序参与相同代价时的选点。工地通道和普通寻路不能共用结果。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Search<'a> {
    Site(IVec3, &'a [IVec3]),
    Any(IVec3, &'a [IVec3]),
    March(IVec3, IVec3),
    Single(IVec3, IVec3),
}

impl PendingAssignment {
    //空手工人先取料，拿到材料后才从货源规划去工地的路线。
    fn search(&self, world: &GameWorld) -> Option<Search<'_>> {
        match self {
            Self::BuildWork { citizen_idx, kind, .. }
                if world.citizens[*citizen_idx].carrying.is_none()
                    && crate::work_supplies::needs_build_delivery(world, *kind) => None,
            Self::BuildWork { start, goals, .. } | Self::EvacuateRoof { start, goals, .. } =>
                Some(Search::Site(*start, goals)),
            Self::HaulPickup { start, goals, .. } | Self::HaulDeliver { start, goals, .. }
            | Self::Harvest { start, goals, .. } | Self::FarmWork { start, goals, .. }
            | Self::ClearItem { start, goals, .. }
            | Self::MineWork { start, goals, .. } | Self::TrapPatrol { start, goals, .. }
            | Self::RunToSafety { start, goals, .. } => Some(Search::Any(*start, goals)),
            Self::Patrol { start, goal, .. } => Some(Search::March(*start, *goal)),
            Self::Wander { start, goal, .. } => Some(Search::Single(*start, *goal)),
        }
    }
}

//仅在同一批只读地形上合并请求，失败也共享。各居民仍独立提交预约和移动队列。
pub(super) fn resolve(world: &GameWorld, pending: &[PendingAssignment]) -> Vec<Option<Vec<IVec3>>> {
    let search = |query, worker: usize| {
        let _resident = if profile::enabled() {
            profile::citizen(world.citizens[worker].id, "sim.scheduler.sending_people_find_way_out")
        } else { None };
        let owner = world.citizens[worker].owner;
        match query {
            Search::Site(start, goals) => world.site_path(owner, start, goals),
            Search::Any(start, goals) => work_path(world, Some(owner), start, goals),
            Search::March(start, goal) => crate::pathfinder::march_path(world, owner, start, &[goal]),
            Search::Single(start, goal) => find_path(&world.terrain, start, goal),
        }
    };
    //单人补派没有可合并的请求，直接在当前线程寻路。
    if let [job] = pending {
        let Some(query) = job.search(world) else { return vec![Some(Vec::new())]; };
        profile::count("sim.scheduler.i_ll_send_team_find", 1);
        return vec![search(query, job.worker())];
    }
    let mut first = FastMap::default();
    let mut repeated = Vec::new();
    let mut paths = vec![None; pending.len()];
    let mut jobs = Vec::with_capacity(pending.len());
    for (i, (job, path)) in pending.iter().zip(&mut paths).enumerate() {
        let Some(query) = job.search(world) else {
            *path = Some(Vec::new());
            continue;
        };
        let original = *first.entry((world.citizens[job.worker()].owner, query)).or_insert(i);
        if original != i {
            repeated.push((i, original));
            continue;
        }
        jobs.push((query, job.worker(), path));
    }
    profile::count("sim.scheduler.i_ll_send_team_find", jobs.len());
    profile::count("sim.scheduler.sending_worker_find_way_back", repeated.len());
    jobs.into_par_iter().for_each(|(query, worker, path)| *path = search(query, worker));
    for (i, original) in repeated {
        paths[i] = paths[original].clone();
    }
    paths
}
