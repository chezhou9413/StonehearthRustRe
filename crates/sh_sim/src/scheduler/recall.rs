use crate::ai::JobCapabilities;
use super::PendingAssignment;
use crate::{CitizenTask, GameWorld, JobId};

impl GameWorld {
    //同一城镇、同一职业的一批变化只发一次通知。
    pub(crate) fn request_job(&mut self, owner: u8, job: JobId) {
        self.job_requests[owner as usize].insert(job);
    }

    //两种接诊职业共享本城的药品和病床队列。
    pub(crate) fn request_medics(&mut self, owner: u8) {
        self.request_job(owner, JobId::Herbalist);
        self.request_job(owner, JobId::Cleric);
    }

    //转职、升级和借调归来后，按实际在任职业重新检查区域任务。
    pub(crate) fn reconsider_zone_work(&mut self, owner: u8, job: JobId) {
        match job {
            JobId::Farmer => self.farm_requests[owner as usize] = true,
            JobId::Shepherd | JobId::Trapper | JobId::Herbalist | JobId::Cleric | JobId::Engineer => self.request_job(owner, job),
            _ => {}
        }
    }
}

//提前收到派工通知的居民只尝试相应工序，未接到工作时保留原路线。
#[derive(Clone, Copy, Default)]
pub(super) struct Notice {
    pub craft: bool,
    pub animal: bool,
    pub heal: bool,
    pub repair: bool,
    pub field: bool,
    pub build: bool,
    pub place: bool,
    pub harvest_only: bool,
}

//普通派工名单尚未轮转，按下标递增。每名居民至多加入一次。
pub(super) fn collect(world: &mut GameWorld, idle: &mut Vec<usize>, failed: &[bool], mut build_slots: usize) -> Vec<Notice> {
    let jobs = &world.job_requests;
    let fields = std::mem::take(&mut world.farm_requests);
    //同一城镇这一轮完成的砌块和梯段只通知一次，无寻路名额时留到下一步处理。
    let mut sites = [false; crate::MAX_TOWNS];
    if build_slots > 0 {
        for &index in &world.spatial.buildings.open {
            let site = &mut world.buildings[index];
            if std::mem::take(&mut site.plan.request_workers)
                && matches!(site.phase, crate::ConstructionPhase::Clearing | crate::ConstructionPhase::Building
                    | crate::ConstructionPhase::PlacingFixtures) {
                sites[site.owner as usize] = true;
            }
        }
    }
    if jobs.iter().all(|jobs| jobs.is_empty()) && !fields.contains(&true) && !sites.contains(&true) { return Vec::new(); }
    let ordinary = idle.len();
    let mut recalled = Vec::new();
    for (i, c) in world.citizens.iter().enumerate() {
        let owner = c.owner as usize;
        let notified = jobs[owner].contains(c.job);
        let on_patrol = matches!(c.task, CitizenTask::PatrolDuty { .. });
        let construction = build_slots > 0 && sites[owner] && c.path_fail_streak == 0;
        if (!notified && !fields[owner] && !construction)
            || !(on_patrol || matches!(c.task, CitizenTask::Idle | CitizenTask::AdmireFire { .. }))
            || failed.get(i).copied().unwrap_or(false) || idle[..ordinary].binary_search(&i).is_ok()
            || c.is_incapacitated() || c.conversation.is_some() || c.carrying.is_some()
            || c.carrying_reserve.is_some() || !c.backpack.is_empty() || c.working_for.is_some()
            || world.town(c.owner).town_alert || world.current_order(c).0 != crate::PartyOrder::None
            || world.campaigns.titan.snared(c.id) || c.buffs.has(crate::buffs::BuffKind::Lightning) { continue; }
        let caps = JobCapabilities::for_citizen(world, c);
        //巡逻中的牧师仅在有护理通知时尝试接诊，确认有药且通路可达才退出巡逻。
        let heal = notified && caps.heal;
        if on_patrol && !heal { continue; }
        let craft = notified && caps.craft;
        let repair = notified && caps.repair;
        let animal = notified && ((c.job == JobId::Shepherd && caps.herd) || (c.job == JobId::Trapper && caps.trap));
        let field = fields[owner] && caps.harvest_field;
        let build = construction && caps.build;
        let place = construction && caps.place;
        if build || place { build_slots -= 1; }
        if !craft && !animal && !heal && !repair && !field && !build && !place { continue; }
        if recalled.is_empty() { recalled.resize(world.citizens.len(), Notice::default()); }
        recalled[i] = Notice { craft, animal, heal, repair, field, build, place, harvest_only: !caps.farm };
        idle.push(i);
    }
    for notices in &mut world.job_requests { notices.clear(); }
    recalled
}

//普通派工与提前接单共用寻路配额，已进入并行寻路队列的居民保留名额。
pub(super) fn assign_animals(world: &mut GameWorld, i: usize, pending: &mut Vec<PendingAssignment>,
                             budget: &mut usize) -> bool {
    match world.citizens[i].job {
        JobId::Shepherd => {
            let mut remaining = *budget - pending.len();
            let assigned = crate::animal_work::dispatch(world, i, &mut remaining);
            *budget = remaining + pending.len();
            assigned
        }
        JobId::Trapper => {
            let Some((zone_id, cell, survey)) = world.trap_patrol_goal(i, |id| pending.iter()
                .any(|p| matches!(p, PendingAssignment::TrapPatrol { zone_id, .. } if *zone_id == id)))
            else { return false; };
            pending.push(PendingAssignment::TrapPatrol {
                citizen_idx: i,
                zone_id, cell, survey,
                start: world.citizens[i].cell_pos(),
                goals: crate::scheduler::adjacent_preferred_cells(&world.terrain, cell),
            });
            true
        }
        _ => false,
    }
}
