use super::*;

//每帧核查在途牧羊人任务的处理结果。
enum CheckOutcome {
    Keep,
    Interrupt,
    ClearPath,
}

impl GameWorld {
    //首次领养、找回和剪毛时，按本次接触动物的牧羊人同情心判定关怀。
    pub(super) fn care_for_livestock(&mut self, worker: usize, animal: usize) {
        let roll = 1 + (self.next_rand_u32() >> 8) % 100;
        let chance = self.citizens[worker].compassion(self) * self.resources.animal_care().care_chance;
        if roll as f32 <= chance {
            let improved = self.job_benefits(&self.citizens[worker]).improved_care;
            self.livestock[animal].care(&self.resources, false, improved);
        }
    }

    //核查单个牧羊人在途任务是否仍有效，避免持锁期间修改世界状态。
    fn check_animal_work(&self, ci: usize, work: AnimalWork) -> CheckOutcome {
        let c = &self.citizens[ci];
        if c.job != JobId::Shepherd || c.is_incapacitated() {
            return CheckOutcome::Interrupt;
        }
        let Some(p) = self.pasture_zones.iter().find(|p| p.id == work.pasture && p.owner == c.owner) else {
            return CheckOutcome::Interrupt;
        };
        let c_cell = c.cell_pos();
        match work.action {
            Action::Fetch { feed, .. } => {
                if p.definition(&self.resources).is_some_and(|d| d.feeds.contains_key(&feed))
                    && p.has_hungry_animals(&self.livestock, &self.resources)
                {
                    CheckOutcome::Keep
                } else {
                    CheckOutcome::Interrupt
                }
            }
            Action::Search => {
                if p.animal_kind.is_some() { CheckOutcome::Keep } else { CheckOutcome::Interrupt }
            }
            Action::Approach(id) | Action::Whistle(id) => {
                let Some(pos) = valid_approach_target(self, c.id, p, id) else {
                    return CheckOutcome::Interrupt;
                };
                let a_cell = pos.floor().as_ivec3();
                if p.reachable_destination_for(&self.terrain, &self.topology, c_cell, Some(a_cell)).is_some() {
                    CheckOutcome::Keep
                } else {
                    CheckOutcome::Interrupt
                }
            }
            Action::Lead(id) => {
                let Some((pos, a_cell)) = valid_following_livestock(self, p, c.id, id) else {
                    return CheckOutcome::Interrupt;
                };
                let a_in_pasture = p.contains(a_cell);
                let lost = !a_in_pasture && pos.distance_squared(c.pos) > self.resources.herding.lost_distance.powi(2);
                if lost || !p.contains(c_cell)
                    && p.reachable_destination_for(&self.terrain, &self.topology, c_cell, (!a_in_pasture).then_some(a_cell)).is_none()
                {
                    CheckOutcome::Interrupt
                } else if !c.path.is_empty()
                    && (c.path.back().is_some_and(|&end| !p.contains(end))
                        || c.path.front().is_some_and(|cell| !self.terrain.is_walkable(cell.x, cell.y, cell.z)))
                {
                    //路径中途受阻或原落点失效时清空路径，交由推进阶段在预算内改寻可达落点。
                    CheckOutcome::ClearPath
                } else {
                    CheckOutcome::Keep
                }
            }
            Action::Look(id) => {
                let Some((pos, a_cell)) = valid_following_livestock(self, p, c.id, id) else {
                    return CheckOutcome::Interrupt;
                };
                let a_in_pasture = p.contains(a_cell);
                if !p.contains(c_cell)
                    || (!a_in_pasture && (pos.distance_squared(c.pos) > self.resources.herding.lost_distance.powi(2)
                        || p.reachable_destination_for(&self.terrain, &self.topology, a_cell, None).is_none()))
                {
                    CheckOutcome::Interrupt
                } else {
                    CheckOutcome::Keep
                }
            }
            Action::Settle(id) => {
                let Some((_, a_cell)) = valid_following_livestock(self, p, c.id, id) else {
                    return CheckOutcome::Interrupt;
                };
                if p.contains(c_cell) && p.contains(a_cell) {
                    CheckOutcome::Keep
                } else {
                    CheckOutcome::Interrupt
                }
            }
            Action::Shear(id) => {
                let ok = self.livestock.iter().any(|a| a.id == id && a.pasture_id == p.id
                    && p.animal_kind == Some(a.kind) && a.hp > 0
                    && a.activity == HerdAction::Waiting && a.wool_ready(&self.resources));
                if ok { CheckOutcome::Keep } else { CheckOutcome::Interrupt }
            }
            Action::Butcher(id) => {
                let ok = self.livestock.iter().any(|a| a.id == id && a.pasture_id == p.id
                    && p.animal_kind == Some(a.kind) && a.hp > 0
                    && a.activity == HerdAction::Waiting && a.slaughter_marked && !a.malnourished(&self.resources));
                if ok { CheckOutcome::Keep } else { CheckOutcome::Interrupt }
            }
        }
    }

    //每帧同步牧羊人任务与动物占用，及时中断失效目标、牧场变更、失联或不可达路径。
    pub(crate) fn reconcile_animal_work(&mut self) {
        for ci in 0..self.citizens.len() {
            let CitizenTask::AnimalWork(work) = self.citizens[ci].task else { continue };
            match self.check_animal_work(ci, work) {
                CheckOutcome::Keep => {}
                CheckOutcome::Interrupt => trailing::finish_one(self, ci, work),
                CheckOutcome::ClearPath => self.citizens[ci].path.clear(),
            }
        }
        //释放已无对应接管任务的野生动物，防止永久冻结在原地。
        for w in &mut self.wild_critters {
            let Some(who) = w.handler else { continue };
            let held = self.citizens.by_id(who).is_some_and(|c| c.job == JobId::Shepherd && !c.is_incapacitated()
                && matches!(c.task, CitizenTask::AnimalWork(work)
                    if matches!(work.action, Action::Approach(id) | Action::Whistle(id) if id == w.id)));
            if !held {
                w.handler = None;
                w.path.clear();
                w.moving = false;
            }
        }
        //释放已无对应牧羊人跟进的等待或跟随牲畜，保留既有归属。
        for a in &mut self.livestock {
            if !matches!(a.activity, HerdAction::Waiting | HerdAction::Following(_)) { continue; }
            let pasture = self.pasture_zones.iter().find(|p| p.id == a.pasture_id && p.animal_kind == Some(a.kind));
            let active = pasture.is_some_and(|p| {
                let work = |c: &crate::entity::Citizen| match c.task {
                    CitizenTask::AnimalWork(w) if c.owner == p.owner && c.job == JobId::Shepherd
                        && !c.is_incapacitated() && w.pasture == a.pasture_id => Some(w),
                    _ => None,
                };
                match a.activity {
                    HerdAction::Following(who) => self.citizens.by_id(who).and_then(work).is_some_and(|w| w.escorting()),
                    HerdAction::Waiting => self.citizens.iter().filter_map(work).any(|w|
                        matches!(w.action, Action::Approach(id) | Action::Whistle(id) | Action::Shear(id) | Action::Butcher(id) if id == a.id)),
                    _ => false,
                }
            });
            if !active {
                let in_pasture = pasture.is_some_and(|p| p.contains(Vec3::from_array(a.pos).floor().as_ivec3()));
                if a.following() || !in_pasture { a.stray = !in_pasture; }
                a.stop_for(HerdAction::Roam);
                a.idle_timer = 1.0;
            }
        }
    }

}

//吹哨前核实目标仍有效：已入册走失牲畜须仍在栏外等待，野生动物须仍归当前牧羊人接管且牧场未满引种额。
fn valid_approach_target(world: &GameWorld, who: u32, p: &PastureZone, id: u32) -> Option<Vec3> {
    if let Some(a) = world.livestock.iter().find(|a| a.id == id) {
        let pos = Vec3::from_array(a.pos);
        let ok = a.pasture_id == p.id && p.animal_kind == Some(a.kind)
            && a.hp > 0 && !a.is_egg(&world.resources) && a.stray && a.activity == HerdAction::Waiting
            && !p.contains(pos.floor().as_ivec3());
        return ok.then_some(pos);
    }
    let kind = p.animal_kind?;
    if !p.needs_stock(&world.resources, &world.livestock, 0) { return None; }
    world.wild_critters.iter().find(|w| w.id == id && w.handler == Some(who)
        && can_join_pasture(w, p.owner, kind))
        .map(|w| Vec3::from_array(w.pos))
}

//核实正在跟进的牲畜仍有效且畜种与牧场一致。
fn valid_following_livestock(world: &GameWorld, p: &PastureZone, who: u32, id: u32) -> Option<(Vec3, IVec3)> {
    let a = world.livestock.iter().find(|a| a.id == id && a.pasture_id == p.id
        && p.animal_kind == Some(a.kind) && a.hp > 0 && !a.is_egg(&world.resources) && a.activity == HerdAction::Following(who))?;
    let pos = Vec3::from_array(a.pos);
    Some((pos, pos.floor().as_ivec3()))
}

//确认返栏路线可达后才登记牧场归属。已登记的走失动物保留原记录，不重复招募或发放驯养经验。
fn claim(world: &mut GameWorld, i: usize, p: &PastureZone, id: u32) -> bool {
    let who = world.citizens[i].id;
    let index = if let Some(index) = world.livestock.iter().position(|a| a.id == id) {
        let a = &world.livestock[index];
        if a.pasture_id != p.id || p.animal_kind != Some(a.kind)
            || a.hp == 0 || a.is_egg(&world.resources) || !a.stray || a.activity != HerdAction::Waiting
        {
            return false;
        }
        index
    } else {
        if !p.needs_stock(&world.resources, &world.livestock, 0) { return false; }
        let Some(kind) = p.animal_kind else { return false };
        let Some(wi) = world.wild_critters.iter().position(|w| w.id == id && w.handler == Some(who)
            && can_join_pasture(w, p.owner, kind)) else { return false };
        let w = world.wild_critters.swap_remove(wi);
        let mut a = LivestockAnimal::new(id, p.id, kind, w.pos, 0.0, &world.resources, world.world_seed);
        a.yaw = w.yaw;
        if a.kind == LivestockKind::Sheep {
            a.renewal_left = w.wool_left;
        }
        world.livestock.push(a);
        world.award_job_action(i, "tame_animal");
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
        world.livestock.len() - 1
    };
    world.livestock[index].stop_for(HerdAction::Following(who));
    world.livestock[index].stray = false;
    world.care_for_livestock(i, index);
    true
}

//靠近后面向动物吹哨，确认可达落点后再认领带回；途中改道或久等失联时释放本次任务。
pub(super) fn advance(world: &mut GameWorld, i: usize, p: &PastureZone, work: AnimalWork, budget: &mut usize) {
    let (who, c_pos, start, anim_state, anim_time) = {
        let c = &world.citizens[i];
        (c.id, c.pos, c.cell_pos(), c.anim_state, c.anim_time)
    };
    if let Action::Approach(id) | Action::Whistle(id) = work.action {
        let Some(pos) = valid_approach_target(world, who, p, id) else {
            trailing::finish_one(world, i, work);
            return;
        };
        let delta = pos - c_pos;
        if delta.length_squared() > world.resources.herding.whistle_distance.powi(2) {
            trailing::finish_one(world, i, work);
            return;
        }
        let a_cell = pos.floor().as_ivec3();
        if p.reachable_destination_for(&world.terrain, &world.topology, start, Some(a_cell)).is_none() {
            trailing::finish_one(world, i, work);
            return;
        }
        if matches!(work.action, Action::Approach(_)) {
            let c = &mut world.citizens[i];
            c.yaw = delta.x.atan2(delta.z);
            c.set_anim(AnimState::Whistle, true);
            c.task = CitizenTask::AnimalWork(AnimalWork { action: Action::Whistle(id), ..work });
            return;
        }
        if anim_state != AnimState::Whistle {
            world.citizens[i].set_anim(AnimState::Whistle, true);
            return;
        }
        if anim_time < world.resources.animal_work.action_seconds() || *budget == 0 { return; }
        let Some(path) = route_to_pasture(world, p, start, Some(a_cell), budget) else {
            dispatch::defer_stock(world, id);
            trailing::finish_one(world, i, work);
            world.citizens[i].idle_timer = 1.0;
            return;
        };
        if claim(world, i, p, id) {
            if dispatch::call_nearby(world, i, p) { return; }
            let c = &mut world.citizens[i];
            c.path = path.into();
            c.set_anim(AnimState::Idle, true);
            c.task = CitizenTask::AnimalWork(AnimalWork { action: Action::Lead(id), ..work });
        } else {
            trailing::finish_one(world, i, work);
        }
        return;
    }
    let Some(id) = work.animal() else { trailing::finish_one(world, i, work); return };
    let Some((pos, a_cell)) = valid_following_livestock(world, p, who, id) else {
        trailing::finish_one(world, i, work);
        return;
    };
    let a_in_pasture = p.contains(a_cell);
    if !a_in_pasture && pos.distance_squared(c_pos) > world.resources.herding.lost_distance.powi(2) {
        trailing::finish_one(world, i, work);
        return;
    }
    match work.action {
        Action::Lead(_) if !p.contains(start) => {
            let companion = (!a_in_pasture).then_some(a_cell);
            if p.reachable_destination_for(&world.terrain, &world.topology, start, companion).is_none() {
                trailing::finish_one(world, i, work);
                return;
            }
            if *budget == 0 { return; }
            if let Some(path) = route_to_pasture(world, p, start, companion, budget) && !path.is_empty() {
                let c = &mut world.citizens[i];
                c.path = path.into();
                c.set_anim(AnimState::Idle, false);
            } else {
                dispatch::defer_stock(world, id);
                trailing::finish_one(world, i, work);
                world.citizens[i].idle_timer = 1.0;
            }
        }
        Action::Lead(id) => {
            let c = &mut world.citizens[i];
            c.set_anim(AnimState::LookAround, true);
            c.task = CitizenTask::AnimalWork(AnimalWork { action: Action::Look(id), ..work });
        }
        Action::Look(_) => {
            if !p.contains(start) {
                trailing::finish_one(world, i, work);
                return;
            }
            if anim_state != AnimState::LookAround {
                world.citizens[i].set_anim(AnimState::LookAround, true);
                return;
            }
            if anim_time < world.resources.animal_work.action_seconds() { return; }
            if let Some((id, pos)) = trailing::arrived(world, i, p) {
                let c = &mut world.citizens[i];
                let dir = pos - c.pos;
                c.yaw = dir.x.atan2(dir.z);
                c.set_anim(AnimState::Fiddle, true);
                c.task = CitizenTask::AnimalWork(AnimalWork { action: Action::Settle(id), ..work });
            } else if anim_time >= world.resources.herding.wait_seconds {
                dispatch::defer_stock(world, id);
                trailing::finish_one(world, i, work);
            }
        }
        Action::Settle(id) => {
            if !p.contains(start) || !a_in_pasture {
                trailing::finish_one(world, i, work);
                return;
            }
            if anim_state != AnimState::Fiddle {
                world.citizens[i].set_anim(AnimState::Fiddle, true);
            } else if anim_time >= world.citizens[i].fiddle_seconds(&world.resources) {
                trailing::finish_one(world, i, work);
                world.settle_at_bed(p, id);
            }
        }
        _ => {}
    }
}
