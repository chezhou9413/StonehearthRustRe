use glam::{IVec3, Vec3};

use super::{BuildWorkKind, GameWorld, StandaloneLadder, standalone_covers_built};
use crate::SimEvent;
use crate::build_scheduler::hammer_path;
use crate::voxel_world::{NAV_LADDER, NAV_PORTAL, NAV_SCAFFOLD};

impl GameWorld {
    //检查除指定木梯外是否仍有已建成梯节占用该格
    fn has_other_built_ladder_at(&self, cell: IVec3, ignore_id: u32) -> bool {
        self.standalone_ladders
            .iter()
            .any(|l| l.id != ignore_id && standalone_covers_built(l, cell))
            || self
                .buildings
                .iter()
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

    //与工地共用挥锤遮挡检查，第一节须紧邻工人。
    fn can_reach_ladder_cell(&self, stand: IVec3, cell: IVec3, max_up: i32) -> bool {
        let delta = cell - stand;
        delta.x.abs() + delta.z.abs() <= 1 && (-1..=max_up).contains(&delta.y)
            && self.terrain.is_walkable(stand.x, stand.y, stand.z)
            && hammer_path(&self.terrain, stand, cell)
    }

    //若站在待拆梯节上，必须在撤掉梯节后仍能落地。
    fn stand_safe_without_ladder(&self, stand: IVec3, cell: IVec3) -> bool {
        stand != cell || self.terrain.walkable_after_teardown(stand, false)
    }

    //在两节之间攀爬时保护两端，同时避开其他人的行进路径和预约工位。
    fn ladder_cell_in_use(&self, cell: IVec3, worker: u32) -> bool {
        self.citizens.iter().any(|c| {
            if c.id == worker { return false; }
            let feet = c.cell_pos();
            let climbing = feet.x == cell.x && feet.z == cell.z
                && (c.pos.y.floor() as i32 == cell.y || c.pos.y.ceil() as i32 == cell.y);
            climbing || c.path.contains(&cell) || c.build_stand().is_some_and(|(_, stand)| stand == cell)
        })
    }

    //按连续已建梯段选出自由拆除端：落地段自顶向下拆，悬空段自底向上拆
    fn teardown_ends(&self, ladder: &StandaloneLadder) -> Vec<(usize, bool)> {
        let mut ends = Vec::new();
        let len = ladder.built.len();
        let mut i = 0;
        while i < len {
            if !ladder.built[i] {
                i += 1;
                continue;
            }
            let run_low = i;
            while i + 1 < len && ladder.built[i + 1] {
                i += 1;
            }
            let run_high = i;
            if run_low == run_high {
                ends.push((run_high, true));
            } else {
                let below = ladder.base + IVec3::Y * (run_low as i32 - 1);
                if self.terrain.fixture_support_at(below) {
                    ends.push((run_high, true));
                } else {
                    ends.push((run_low, false));
                }
            }
            i += 1;
        }
        ends
    }

    //从可到达的安全端搭梯或拆梯，避免拆空落脚点、干扰攀爬居民或切断退路
    pub(crate) fn next_ladder_job(&mut self, owner: u8, worker: u32, feet: Vec3) -> Option<(BuildWorkKind, Vec3, Vec<IVec3>)> {
        let start = feet.floor().as_ivec3();
        let mut best = None;
        let mut nearest = f32::INFINITY;
        for (index, ladder) in self.standalone_ladders.iter().enumerate() {
            if ladder.owner != owner || ladder.reserved_by.is_some() {
                continue;
            }
            let candidates: Vec<(usize, bool)> = if ladder.teardown {
                self.teardown_ends(ladder)
            } else {
                let Some(low) = ladder.built.iter().position(|&b| !b) else { continue };
                let high = ladder.built.iter().rposition(|&b| !b).unwrap_or(low);
                if low == high { vec![(low, false)] } else { vec![(low, false), (high, false)] }
            };
            for (segment, top_down) in candidates {
                let cell = ladder.base + IVec3::Y * segment as i32;
                let target = cell.as_vec3() + Vec3::splat(0.5);
                let distance = feet.distance_squared(target);
                if distance >= nearest {
                    continue;
                }
                if ladder.teardown {
                    if self.ladder_cell_in_use(cell, worker) {
                        continue;
                    }
                } else if !self.can_build_ladder_cell(cell)
                    || !self.segment_build_anchored(ladder, segment)
                {
                    continue;
                }
                let single_rung = (segment == 0 || !ladder.built[segment - 1])
                    && (segment + 1 >= ladder.built.len() || !ladder.built[segment + 1]);
                let mut preferred = Vec::new();
                let mut fallback = Vec::new();
                for dy in [0, -1, 1] {
                    for side in [IVec3::ZERO, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                        let stand = cell + side + IVec3::Y * dy;
                        if !self.can_reach_ladder_cell(stand, cell, 1)
                            || !self.topology.are_connected(start, stand)
                        {
                            continue;
                        }
                        if ladder.teardown {
                            if !self.stand_safe_without_ladder(stand, cell) {
                                continue;
                            }
                            let safe_side = single_rung || if top_down { stand.y <= cell.y } else { stand.y >= cell.y };
                            if safe_side {
                                preferred.push(stand);
                            } else {
                                fallback.push(stand);
                            }
                        } else {
                            preferred.push(stand);
                        }
                    }
                }
                let goals = if !preferred.is_empty() { preferred } else { fallback };
                if !goals.is_empty() {
                    nearest = distance;
                    best = Some((index, segment, target, goals, ladder.teardown));
                }
            }
        }
        let (index, segment, target, goals, is_teardown) = best?;
        let ladder = &mut self.standalone_ladders[index];
        ladder.reserved_by = Some(worker);
        let kind = if is_teardown {
            BuildWorkKind::TeardownStandaloneLadder { ladder_id: ladder.id, segment }
        } else {
            BuildWorkKind::BuildStandaloneLadder { ladder_id: ladder.id, segment }
        };
        Some((kind, target, goals))
    }

    //由执行动作的工人结算，已撤销或已改派的任务不能释放新工人的预约。
    pub(crate) fn finish_ladder_work(&mut self, id: u32, segment: usize, worker: usize, teardown: bool) {
        let worker_id = self.citizens[worker].id;
        let stand = self.citizens[worker].cell_pos();
        let Some(idx) = self.standalone_ladders.iter().position(|l| l.id == id && l.reserved_by == Some(worker_id)) else {
            return;
        };
        self.standalone_ladders[idx].reserved_by = None;
        let ladder = &self.standalone_ladders[idx];
        if ladder.teardown != teardown || ladder.built.get(segment) != Some(&teardown) { return; }
        let base = ladder.base;
        let down = if teardown {
            let Some((_, down)) = self.teardown_ends(ladder).into_iter().find(|&(s, _)| s == segment) else { return; };
            down
        } else {
            if !self.segment_build_anchored(ladder, segment) { return; }
            segment > 0 && !ladder.built[segment - 1]
        };
        //只连续处理同方向、相邻而且仍可够到的两节，逐节核对，不跨过空洞。
        let next = if down { segment.checked_sub(1) } else { Some(segment + 1) };
        let mut changed = false;
        for s in std::iter::once(segment).chain(next) {
            if self.standalone_ladders[idx].built.get(s) != Some(&teardown) { break; }
            let cell = base + IVec3::Y * s as i32;
            let reach = if !teardown && s != segment { 2 } else { 1 };
            if !self.can_reach_ladder_cell(stand, cell, reach) { break; }
            if teardown {
                if !self.stand_safe_without_ladder(stand, cell) || self.ladder_cell_in_use(cell, worker_id) { break; }
                if !self.has_other_built_ladder_at(cell, id) { self.terrain.remove_built_ladder(cell); }
            } else {
                if !self.can_build_ladder_cell(cell) { break; }
                self.terrain.add_built_ladder(cell);
            }
            self.standalone_ladders[idx].built[s] = !teardown;
            self.events.push(SimEvent::ScaffoldChanged { pos: cell.as_vec3() + Vec3::splat(0.5) });
            changed = true;
        }
        if !changed { return; }
        if teardown && !self.standalone_ladders[idx].built.contains(&true) {
            self.standalone_ladders.remove(idx);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
