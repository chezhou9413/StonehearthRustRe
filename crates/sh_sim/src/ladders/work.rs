use glam::{IVec3, Vec3};

use super::{BuildWorkKind, GameWorld, StandaloneLadder, standalone_covers_built};
use crate::{CitizenTask, SimEvent};
use crate::voxel_world::{NAV_LADDER, NAV_PORTAL, NAV_SCAFFOLD};

impl StandaloneLadder {
    //搭梯从身边向另一端延伸，拆梯从远端向工人收回。
    fn next_rung(&self, from_top: bool) -> Option<usize> {
        let pending = |&built: &bool| built == self.teardown;
        if from_top != self.teardown {
            self.built.iter().rposition(pending)
        } else {
            self.built.iter().position(pending)
        }
    }

    //拆除未完工的木梯时，上端工位在最高一节的上方。
    fn work_end(&self, from_top: bool) -> IVec3 {
        if !from_top { return self.base; }
        let height = if self.teardown {
            self.built.iter().rposition(|&built| built).map_or(0, |n| n + 1)
        } else { self.built.len() };
        self.base + IVec3::Y * height as i32
    }

    //工单保留下一节编号，撤销或改向后旧工单无法继续落锤。
    fn rung_job(&self, segment: usize) -> BuildWorkKind {
        if self.teardown {
            BuildWorkKind::TeardownStandaloneLadder { ladder_id: self.id, segment }
        } else {
            BuildWorkKind::BuildStandaloneLadder { ladder_id: self.id, segment }
        }
    }
}

impl GameWorld {
    //有快速施工能力的职业只需首轮动作，普通工人按核心包规定的节数施工。
    pub(crate) fn ladder_batch(&self, worker: usize, remaining: usize) -> usize {
        let c = &self.citizens[worker];
        if self.job_definition(c.owner, c.job).is_some_and(|job| job.perks.iter()
            .any(|p| p.id == "increased_construction_rate" && p.level <= c.job_level)) {
            remaining
        } else {
            remaining.min(self.resources.construction_rules().ladder_rungs_per_cycle)
        }
    }

    //检查除指定木梯外是否仍有已建成梯节占用该格
    fn has_other_built_ladder_at(&self, cell: IVec3, ignore_id: u32) -> bool {
        self.standalone_ladders
            .iter()
            .any(|l| l.id != ignore_id && standalone_covers_built(l, cell))
            || self.unfinished_buildings()
                .any(|site| site.ladders.iter().any(|l| l.built && !l.removed && l.cell == cell))
    }

    //施工开始与落锤前都检查净空，不能顶着新墙、脚手架或临时梯施工。
    fn can_build_ladder_cell(&self, cell: IVec3) -> bool {
        self.terrain.in_bounds(cell.x, cell.y + 2, cell.z)
            && !self.terrain.is_blocked(cell.x, cell.y, cell.z)
            && !self.terrain.is_blocked(cell.x, cell.y + 1, cell.z)
            && self.terrain.nav_flags(cell.x, cell.y, cell.z) & (NAV_LADDER | NAV_PORTAL | NAV_SCAFFOLD) == 0
            && !self.building_uses_column(cell, 1)
    }

    //校验新搭梯节具备相邻已建梯节、永久底面或永久墙面依托
    fn segment_build_anchored(&self, ladder: &StandaloneLadder, segment: usize) -> bool {
        let cell = ladder.base + IVec3::Y * segment as i32;
        let wall = cell - IVec3::new(ladder.normal_xz.x, 0, ladder.normal_xz.y);
        (segment > 0 && ladder.built[segment - 1])
            || (segment + 1 < ladder.built.len() && ladder.built[segment + 1])
            || self.terrain.fixture_support_at(cell - IVec3::Y)
            || self.terrain.fixture_support_at(wall)
    }

    //拆掉任何一节都可能切断去路。梯脚有永久地面时，路过或停在地面不占用梯子。
    fn ladder_in_use(&self, ladder: &StandaloneLadder, worker: u32) -> bool {
        let needs_ladder = |p| standalone_covers_built(ladder, p) && !self.terrain.walkable_after_teardown(p, false);
        self.citizens.iter().any(|c| {
            if c.id == worker { return false; }
            let feet = c.cell_pos();
            needs_ladder(feet.with_y(c.pos.y.floor() as i32)) || needs_ladder(feet.with_y(c.pos.y.ceil() as i32))
                || c.path.iter().copied().any(needs_ladder) || c.build_stand().is_some_and(|(_, stand)| needs_ladder(stand))
        })
    }

    //逐节核对支撑和净空，避免续梯穿过新墙。
    fn can_add_rung(&self, ladder: &StandaloneLadder, segment: usize) -> bool {
        self.can_build_ladder_cell(ladder.base + IVec3::Y * segment as i32)
            && self.segment_build_anchored(ladder, segment)
    }

    //搭梯仍须贴近端点。地板或家具盖住梯脚时，可从旁边够到露出的梯段，落脚处不能依赖梯子。
    fn ladder_stands(&self, ladder: &StandaloneLadder, from_top: bool) -> impl Iterator<Item = IVec3> + '_ {
        let end = ladder.work_end(from_top);
        let raised = ladder.teardown && !from_top && ladder.height > 1;
        let teardown = ladder.teardown;
        std::iter::once(end).chain(raised.then_some(end + IVec3::Y * 2))
            .flat_map(|p| crate::build_scheduler::work_stations(&self.terrain, p))
            .filter(move |&p| {
                if teardown { return self.terrain.walkable_after_teardown(p, false); }
                p.y == end.y && (p - end).length_squared() <= 1
            })
    }

    //整根木梯只预约一次，选取距离工人最近且可到达的一端。
    pub(crate) fn next_ladder_job(&mut self, owner: u8, worker: u32, feet: Vec3) -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
        let start = feet.floor().as_ivec3();
        let mut best = None;
        let mut nearest = f32::INFINITY;
        for (index, ladder) in self.standalone_ladders.iter().enumerate() {
            if ladder.owner != owner || ladder.reserved_by.is_some() { continue; }
            if ladder.teardown && self.ladder_in_use(ladder, worker) { continue; }
            for from_top in [false, true] {
                let Some(segment) = ladder.next_rung(from_top) else { break };
                let end = ladder.work_end(from_top);
                let target = end.as_vec3() + Vec3::splat(0.5);
                let distance = feet.distance_squared(target);
                if distance >= nearest || !ladder.teardown && !self.can_add_rung(ladder, segment) { continue; }
                let goals: Vec<_> = self.ladder_stands(ladder, from_top)
                    .filter(|&p| self.topology.are_connected(start, p))
                    .collect();
                if !goals.is_empty() {
                    nearest = distance;
                    best = Some((index, segment, target, goals));
                }
            }
        }
        let (index, segment, target, goals) = best?;
        let ladder = &mut self.standalone_ladders[index];
        ladder.reserved_by = Some(worker);
        Some((ladder.rung_job(segment), target, goals))
    }

    //每轮挥锤后原地续接下一轮。工作中断、施工端变化或下一节受阻时才交回派工。
    pub(crate) fn finish_ladder_work(&mut self, id: u32, segment: usize, worker: usize, teardown: bool) -> bool {
        let c = &self.citizens[worker];
        let who = c.id;
        let stand = c.cell_pos();
        let Some(idx) = self.standalone_ladders.iter().position(|l| l.id == id && l.reserved_by == Some(who)) else {
            return false;
        };
        self.standalone_ladders[idx].reserved_by = None;
        let ladder = &self.standalone_ladders[idx];
        if ladder.owner != c.work_player() || ladder.teardown != teardown { return false; }
        let Some(from_top) = [false, true].into_iter().find(|&top| ladder.next_rung(top) == Some(segment)
            && self.ladder_stands(ladder, top).any(|p| p == stand)) else { return false; };
        let end = ladder.work_end(from_top);
        if teardown && self.ladder_in_use(ladder, who) { return false; }

        let count = self.ladder_batch(worker, self.standalone_ladders[idx].built.len());
        let duration = self.resources.construction_rules().duration;
        let mut next = Some(segment);
        let mut changed = false;
        for _ in 0..count {
            let Some(s) = next else { break };
            let ladder = &self.standalone_ladders[idx];
            if !teardown && !self.can_add_rung(ladder, s) { break; }
            let cell = ladder.base + IVec3::Y * s as i32;
            if teardown {
                if !self.has_other_built_ladder_at(cell, id) { self.terrain.remove_built_ladder(cell); }
            } else {
                self.terrain.add_built_ladder(cell);
            }
            let ladder = &mut self.standalone_ladders[idx];
            ladder.built[s] = !teardown;
            next = ladder.next_rung(from_top);
            self.events.push(SimEvent::ScaffoldChanged { pos: cell.as_vec3() + Vec3::splat(0.5) });
            changed = true;
        }
        if !changed { return false; }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        let Some(segment) = next else {
            if teardown { self.standalone_ladders.remove(idx); }
            return false;
        };
        let ladder = &self.standalone_ladders[idx];
        if ladder.work_end(from_top) != end || !teardown && !self.can_add_rung(ladder, segment) { return false; }
        let kind = ladder.rung_job(segment);
        self.standalone_ladders[idx].reserved_by = Some(who);
        self.citizens[worker].task = CitizenTask::BuildWork {
            stand, kind, target_pos: end.as_vec3() + Vec3::splat(0.5), remaining: duration, swing_timer: 0.0,
        };
        true
    }
}
