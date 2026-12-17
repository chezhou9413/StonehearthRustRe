use super::herd::topology_can_reach_any;
use crate::scheduler::adjacent_or_self_cells;
use crate::world_gameplay::step_along_voxel_path;
use super::*;

impl AnimalWork {
    //继续吹哨时，先前已经应召的动物仍跟随同一位领队。
    pub(super) fn escorting(self) -> bool {
        matches!(self.action, Action::Approach(_) | Action::Whistle(_) | Action::Lead(_)
            | Action::Look(_) | Action::Settle(_))
    }

    //取整队中最慢的移动速度，并留出让队尾追上的余量。
    pub(crate) fn lead_speed(self, world: &GameWorld, shepherd: &crate::Citizen) -> Option<f32> {
        if !matches!(self.action, Action::Lead(_)) { return None; }
        let rules = &world.resources.herding;
        let bonus = world.job_benefits(shepherd).speed;
        let slowest = world.livestock.iter()
            .filter(|a| a.activity == HerdAction::Following(shepherd.id) && a.pasture_id == self.pasture && a.hp > 0)
            .map(|a| a.movement_speed(&world.resources, bonus)).reduce(f32::min)?;
        Some((slowest.min(rules.lead_speed_cap * SPEED_UNIT) - rules.lead_speed_gap * SPEED_UNIT).max(SPEED_UNIT))
    }
}

impl LivestockAnimal {
    //已经入栏的动物恢复自由活动，仍在外面的保留原栏归属，等待重新寻回。
    pub(super) fn leave_group(&mut self, pasture: Option<&PastureZone>) {
        let cell = Vec3::from_array(self.pos).floor().as_ivec3();
        self.stray = !pasture.is_some_and(|p| p.contains(cell));
        self.stop_for(HerdAction::Roam);
        self.idle_timer = 1.0;
    }
}

//已到栏的优先安置，同一批次按离牧羊人的距离和动物编号挑选。
fn next_animal(world: &GameWorld, i: usize, p: &PastureZone, skip: Option<u32>) -> Option<(u32, bool, Vec3)> {
    let c = &world.citizens[i];
    world.livestock.iter().filter(|a| a.activity == HerdAction::Following(c.id)
        && a.pasture_id == p.id && Some(a.kind) == p.animal_kind && a.hp > 0 && Some(a.id) != skip)
        .map(|a| {
            let pos = Vec3::from_array(a.pos);
            (a.id, p.contains(pos.floor().as_ivec3()), c.pos.distance_squared(pos), pos)
        })
        .min_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.total_cmp(&b.2)).then(a.0.cmp(&b.0)))
        .map(|(id, arrived, _, pos)| (id, arrived, pos))
}

//先安置已经跟进围栏的个体，避免队尾还在绕路时整群原地等待。
pub(super) fn arrived(world: &GameWorld, i: usize, p: &PastureZone) -> Option<(u32, Vec3)> {
    let (id, true, pos) = next_animal(world, i, p, None)? else { return None; };
    Some((id, pos))
}

//安顿一只或失去当前目标后转向余下的同栏动物。整队都已离开才结束任务。
pub(super) fn finish_one(world: &mut GameWorld, i: usize, work: AnimalWork) {
    let c = &world.citizens[i];
    let who = c.id;
    let next = world.pasture_zones.iter().find(|p| p.id == work.pasture && p.owner == c.owner)
        .filter(|_| work.escorting() && c.job == JobId::Shepherd && !c.is_incapacitated())
        .and_then(|p| next_animal(world, i, p, work.animal()).map(|(id, ..)| (id, p.contains(c.cell_pos()))));
    let Some((id, inside)) = next else {
        interrupt_citizen_task(world, i, false);
        return;
    };
    release_target(world, work, who);
    let c = &mut world.citizens[i];
    let action = if inside {
        c.path.clear();
        c.set_anim(AnimState::LookAround, true);
        Action::Look(id)
    } else {
        c.set_anim(AnimState::Idle, true);
        Action::Lead(id)
    };
    c.task = CitizenTask::AnimalWork(AnimalWork { action, ..work });
}

//掉队或断路只解除这一只的跟随状态，其他成员继续返程。
pub(super) fn lost(world: &mut GameWorld, ci: usize, animal: usize, pasture: usize) {
    let CitizenTask::AnimalWork(work) = world.citizens[ci].task else { return; };
    let id = world.livestock[animal].id;
    dispatch::defer_stock(world, id);
    if work.animal() == Some(id) {
        finish_one(world, ci, work);
    } else {
        world.livestock[animal].leave_group(Some(&world.pasture_zones[pasture]));
    }
}

impl GameWorld {
    //领取信物前记下还未安置的动物，等到真正换岗时才解除牧场归属。
    pub(crate) fn stop_for_promotion(&mut self, i: usize) {
        let c = &self.citizens[i];
        if c.job == JobId::Shepherd && matches!(c.task, CitizenTask::AnimalWork(w) if w.escorting()) {
            for a in &mut self.livestock {
                if a.activity == HerdAction::Following(c.id) {
                    a.stop_for(HerdAction::AwaitingChange(c.id));
                }
            }
        }
        self.stop_work(i);
    }

    //抵达牧场后优先进牧羊人旁栏内格，受阻时改找其他可达栏内格。
    pub(super) fn follow_shepherd(&mut self, i: usize, pi: usize, dt: f32) {
        let animal = &self.livestock[i];
        let HerdAction::Following(who) = animal.activity else { return; };
        let pasture = &self.pasture_zones[pi];
        let pos = Vec3::from_array(animal.pos);
        let start = pos.floor().as_ivec3();
        let in_pasture = pasture.contains(start);
        let Some(ci) = self.citizens.iter().position(|c| c.id == who && c.owner == pasture.owner
            && c.job == JobId::Shepherd && !c.is_incapacitated() && pasture.animal_kind == Some(animal.kind)
            && matches!(c.task, CitizenTask::AnimalWork(w) if w.pasture == pasture.id && w.escorting()))
        else {
            self.livestock[i].leave_group(Some(pasture));
            return;
        };
        let c = &self.citizens[ci];
        let (c_pos, c_cell, speed_bonus) = (c.pos, c.cell_pos(), self.job_benefits(c).speed);
        let arrived = c.path.is_empty() && self.pasture_zones[pi].contains(c_cell);
        if !in_pasture && pos.distance_squared(c_pos) > self.resources.herding.lost_distance.powi(2) {
            lost(self, ci, i, pi);
            return;
        }
        if arrived && in_pasture {
            self.livestock[i].path.clear();
            self.livestock[i].moving = false;
            return;
        }
        //牧羊人已入栏但旧路径终点仍在栏外时，改寻直接入栏的路线。
        if arrived && !in_pasture
            && self.livestock[i].path.back().is_some_and(|&end| !self.pasture_zones[pi].contains(end))
        {
            self.livestock[i].path.clear();
        }
        if self.livestock[i].path.is_empty() {
            if !arrived && pos.distance_squared(c_pos) <= self.resources.herding.follow_distance.powi(2) { return; }
            let path = if arrived {
                let mut goals = adjacent_or_self_cells(&self.terrain, c_cell);
                goals.retain(|&cell| self.pasture_zones[pi].contains(cell));
                let direct = (!goals.is_empty() && topology_can_reach_any(&self.terrain, &self.topology, start, &goals))
                    .then(|| find_path_to_any(&self.terrain, start, &goals))
                    .flatten();
                direct.or_else(|| {
                    let alts = self.pasture_zones[pi].reachable_cells_for(&self.terrain, &self.topology, start, None, None);
                    (!alts.is_empty()).then(|| find_path_to_any(&self.terrain, start, &alts)).flatten()
                })
            } else {
                let goals = adjacent_or_self_cells(&self.terrain, c_cell);
                (!goals.is_empty() && topology_can_reach_any(&self.terrain, &self.topology, start, &goals))
                    .then(|| find_path_to_any(&self.terrain, start, &goals))
                    .flatten()
            };
            let Some(path) = path else {
                lost(self, ci, i, pi);
                return;
            };
            self.livestock[i].path = path.into();
        }
        let a = &mut self.livestock[i];
        let speed = a.movement_speed(&self.resources, speed_bonus);
        a.moving = step_along_voxel_path(&self.terrain, &mut a.pos, &mut a.yaw, &mut a.path, speed, dt);
    }
}
