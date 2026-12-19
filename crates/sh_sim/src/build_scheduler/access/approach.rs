use glam::IVec3;

use super::{Access, Column, SIDES, Target};
use crate::build_scheduler::{hammer, stations};
use crate::nav::topology::can_step_between;
use crate::pathfinder::{FastMap, FastSet};
use crate::voxel_world::{NAV_SCAFFOLD, NAV_LADDER};

//同一落脚点能解锁的任务数量，宽门窗按整件计一次。
struct Landing {
    normal: IVec3,
    jobs: usize,
    last_job: usize,
}

impl Access<'_> {
    //站板建成后必须能从现有通道走上去。孤立的高台先用梯子打通。
    fn can_board(&self, stand: IVec3, home: u32) -> bool {
        let terrain = &self.world.terrain;
        SIDES.into_iter().any(|d| [0, -1, 1].into_iter().any(|dy| {
            let p = stand + d + IVec3::Y * dy;
            self.world.topology.region_of(p) == home && can_step_between(terrain, p, stand)
        }))
    }

    //先从可站立的楼面找公共入口，再合并各目标的挥锤范围。
    pub(super) fn approach(&self, targets: &[usize], kind: Target) -> Option<(Column, Vec<IVec3>)> {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::approach"));
        let terrain = &self.world.terrain;
        let home = self.world.topology.region_of(self.feet);
        if home == 0 { return None; }
        let ladders = self.site.ladders.iter().filter(|l| !l.built && l.reserved_by.is_some());
        let connecting: FastSet<_> = ladders.clone().filter_map(|l| l.landing)
            .map(|p| self.world.topology.region_of(p)).filter(|&r| r != 0).collect();
        //只等待已预约通道实际能触及的目标，低楼层的梯脚不占用整面高墙。
        let busy: FastSet<_> = ladders.map(|l| l.cell.with_y(l.target_y.max(l.cell.y)))
            .chain(self.site.scaffolds.iter().filter(|s| !s.built && s.reserved_by.is_some())
                .map(|s| s.cell + IVec3::Y)).collect();
        let mut landings = FastMap::default();
        let mut disconnected = FastMap::default();
        let mut regions = FastSet::default();
        let mut candidate_stands = Vec::new();
        let reach = if kind == Target::Voxel { self.site.plan.reach } else { hammer::TOOL };
        'job: for &idx in targets {
            let edges = match kind {
                Target::Fixture => self.site.plan.fixture_edges[idx].as_slice(),
                Target::Voxel => std::slice::from_ref(&self.site.voxels[idx].world_cell),
                Target::Foundation => std::slice::from_ref(&self.site.excavation[idx].cell),
            };
            let footprint = (kind == Target::Fixture).then(|| stations::fixture_footprint(self.world, &self.site.fixtures[idx]));
            regions.clear();
            candidate_stands.clear();
            for &target in edges {
                for stand in hammer::stands(target, reach) {
                    let d = stand - target;
                    if kind == Target::Voxel && d.x == 0 && d.z == 0 && d.y > -3 { continue; }
                    if kind == Target::Foundation && (d.x.abs() + d.z.abs() != 1
                        || !crate::mining::clear_swing(terrain, target, stand)) { continue; }
                    let region = self.world.topology.region_of(stand);
                    if region == home || terrain.is_blocked(stand.x, stand.y, stand.z)
                        || terrain.is_blocked(stand.x, stand.y + 1, stand.z)
                        || footprint.as_ref().is_some_and(|(strict, inside)| *strict && inside(stand))
                        || !hammer::allows(terrain, stand, target, reach) { continue; }
                    if busy.contains(&stand) { continue 'job; }
                    if region != 0 {
                        //已有工人在接通这片楼面，整件工作都能借用该入口，不再从另一面起梯。
                        if connecting.contains(&region) { continue 'job; }
                        regions.insert(region);
                        continue;
                    }
                    candidate_stands.push((stand, d));
                }
            }
            for &region in &regions { *disconnected.entry(region).or_default() += 1; }
            for &(stand, d) in &candidate_stands {
                let landing = landings.entry(stand).or_insert_with(|| {
                    let normal = if d.x != 0 { IVec3::X * d.x.signum() }
                        else if d.z != 0 { IVec3::Z * d.z.signum() } else { IVec3::Z };
                    Landing { normal, jobs: 0, last_job: usize::MAX }
                });
                if landing.last_job != idx {
                    landing.jobs += 1;
                    landing.last_job = idx;
                }
            }
        }
        //只避开正在施工的梯列，另一面墙和其他断开的楼层可以同时搭架。
        let mut options = self.connect(&disconnected);
        for (&stand, landing) in &landings {
            let normal = landing.normal;
            if self.can_board(stand, home)
                && let Some(col) = self.project(stand - IVec3::Y, normal, false) {
                options.push((col, landing.jobs));
            }
            if let Some(col) = self.project(stand, normal, true) {
                options.push((col, landing.jobs));
            }
        }
        //先打通一锤可用的工位，其余优先连接能让多人同时开工的楼面。
        options.sort_unstable_by_key(|(c, jobs)| {
            let p = c.next;
            let reusable = terrain.nav_flags(p.x, p.y - 1, p.z) & (NAV_LADDER | NAV_SCAFFOLD) != 0;
            (c.height > 1, std::cmp::Reverse(*jobs), c.height, !reusable, c.ladder,
                (p - self.feet).length_squared(), p.y, p.z, p.x, c.normal.x, c.normal.z)
        });
        let column = self.job(options.into_iter().map(|(column, _)| column));
        let steps = column.as_ref().map_or(i32::MAX, |(c, _)| c.height);
        if steps == 1 { return column; }
        self.span(landings.into_iter().map(|(p, l)| (p, l.jobs)), home, steps).or(column)
    }
}
