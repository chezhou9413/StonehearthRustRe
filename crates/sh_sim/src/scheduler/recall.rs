use crate::ai::JobCapabilities;
use crate::{CitizenTask, GameWorld, JobId};

//每座城按新工作量唤醒闲工，避免一件散货让整座城重新查仓。
#[derive(Default)]
pub(crate) struct LaborRequests {
    pub harvest: usize,
    pub clear: usize,
    pub mine: usize,
    pub install: usize,
    pub ladder: usize,
    haul: usize,
}

impl LaborRequests {
    //没有新工作时沿用居民原来的休闲时钟。
    pub(super) fn is_empty(&self) -> bool {
        self.harvest == 0 && self.clear == 0 && self.mine == 0 && self.haul == 0
            && self.install == 0 && self.ladder == 0
    }

    //一次召回只占一个名额，同一居民能接的多种工作仍按原有评分选择。
    fn take(&mut self, caps: JobCapabilities, work: &mut JobCapabilities) -> bool {
        work.harvest = self.harvest > 0 && caps.harvest;
        work.clear = self.clear > 0 && caps.clear;
        work.mine = self.mine > 0 && caps.mine;
        work.haul = self.haul > 0 && caps.haul;
        let install = self.install > 0 && caps.place;
        work.place |= install;
        work.common = self.ladder > 0 && caps.common;
        work.regular_harvest = caps.regular_harvest;
        if work.harvest { self.harvest -= 1; }
        else if work.clear { self.clear -= 1; }
        else if work.mine { self.mine -= 1; }
        else if work.haul { self.haul -= 1; }
        else if install { self.install -= 1; }
        else if work.common { self.ladder -= 1; }
        else { return false; }
        true
    }
}

impl GameWorld {
    //出现散货或重新开放货位时，通知本城可搬运的闲工。
    pub(crate) fn request_hauling(&mut self, owner: u8) {
        self.labor_requests[owner as usize].haul += 1;
    }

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
            JobId::Extension { .. } if self.job_definition(owner, job).is_some_and(|d|
                d.task_groups.has(sh_assets::vanilla::jobs::TaskGroupMask::FARMING)) => {
                self.farm_requests[owner as usize] = true;
            }
            JobId::Shepherd | JobId::Trapper | JobId::Herbalist | JobId::Cleric | JobId::Engineer => self.request_job(owner, job),
            _ => {}
        }
    }
}

//普通名单尚未轮转，按下标递增。召回名单仅保留收到通知且允许接手的工作。
pub(super) fn collect(world: &mut GameWorld, idle: &mut Vec<usize>, failed: &[bool], mut build_slots: usize)
    -> Vec<Option<JobCapabilities>> {
    let jobs = &world.job_requests;
    let fields = std::mem::take(&mut world.farm_requests);
    let mut labor = if build_slots > 0 { std::mem::take(&mut world.labor_requests) } else { Default::default() };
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
    let has_roles = jobs.iter().any(|jobs| !jobs.is_empty()) || fields.contains(&true) || sites.contains(&true);
    if !has_roles && labor.iter().all(LaborRequests::is_empty) { return Vec::new(); }
    let simple_slots = build_slots;
    let mut awakened = 0;
    let ordinary = idle.len();
    let mut recalled = Vec::new();
    for (i, c) in world.citizens.iter().enumerate() {
        let owner = c.owner as usize;
        let employer = c.work_player() as usize;
        let notified = c.working_for.is_none() && jobs[owner].contains(c.job);
        let on_patrol = matches!(c.task, CitizenTask::PatrolDuty { .. });
        let construction = build_slots > 0 && sites[employer] && c.path_fail_streak == 0;
        let simple = awakened < simple_slots && !on_patrol && c.path_fail_streak == 0 && !labor[employer].is_empty();
        let farming = c.working_for.is_none() && fields[owner];
        if (!notified && !farming && !construction && !simple)
            || !(on_patrol || matches!(c.task, CitizenTask::Idle | CitizenTask::AdmireFire { .. }))
            || failed.get(i).copied().unwrap_or(false) || idle[..ordinary].binary_search(&i).is_ok()
            || c.is_incapacitated() || c.conversation.is_some() || c.carrying.is_some()
            || c.carrying_reserve.is_some() || !c.backpack.is_empty()
            || world.town(c.owner).town_alert || world.current_order(c).0 != crate::PartyOrder::None
            || world.campaigns.titan.snared(c.id) || c.buffs.has(crate::buffs::BuffKind::Lightning) { continue; }
        let caps = JobCapabilities::for_citizen(world, c);
        //巡逻中的牧师仅在有护理通知时尝试接诊，确认有药且通路可达才退出巡逻。
        let heal = notified && caps.heal;
        if on_patrol && !heal { continue; }
        let repair = notified && caps.repair;
        let herd = notified && c.job == JobId::Shepherd && caps.herd;
        let trap = notified && c.job == JobId::Trapper && caps.trap;
        let field = farming && caps.harvest_field;
        let build = construction && caps.build;
        let place = construction && caps.place;
        //厨师和工程师等兼任其他工作的工匠先检查已到料的本职订单。
        let craft = caps.craft && (notified || field || build || place);
        if build || place { build_slots -= 1; }
        let mut work = JobCapabilities {
            craft, herd, trap, heal, repair, build, place, farm: field && caps.farm, harvest_field: field,
            ..JobCapabilities::default()
        };
        if simple && labor[employer].take(caps, &mut work) {
            awakened += 1;
        } else if !craft && !herd && !trap && !heal && !repair && !field && !build && !place { continue; }
        if recalled.is_empty() { recalled.resize(world.citizens.len(), None); }
        recalled[i] = Some(work);
        idle.push(i);
        if !has_roles && (awakened == simple_slots || labor.iter().all(LaborRequests::is_empty)) { break; }
    }
    sh_assets::profile::count("sim.scheduler.s_normal_work_awakens_people", awakened);
    for notices in &mut world.job_requests { notices.clear(); }
    recalled
}

//本轮已经排满路径时，下一步继续处理尚未派出的职业通知。
pub(super) fn defer(world: &mut GameWorld, i: usize, caps: JobCapabilities) {
    let c = &world.citizens[i];
    let request = &mut world.labor_requests[c.work_player() as usize];
    if caps.harvest { request.harvest += 1; }
    else if caps.clear { request.clear += 1; }
    else if caps.mine { request.mine += 1; }
    else if caps.haul { request.haul += 1; }
    else if caps.common { request.ladder += 1; }
    else if caps.place && !caps.build { request.install += 1; }
    if caps.harvest_field { world.farm_requests[c.owner as usize] = true; }
    if caps.trap || caps.herd || caps.repair { world.request_job(c.owner, c.job); }
}
