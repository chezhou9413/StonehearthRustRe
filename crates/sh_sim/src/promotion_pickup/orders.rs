use sh_assets::i18n as lang;
use crate::ai::{active_task_band, TaskUtilityBand};
use crate::calendar::TICKS_PER_HOUR;
use crate::scheduler::interrupt_citizen_task;
use crate::{Citizen, CitizenTask, GameWorld, JobId, ResourceId};

//委任一直保留到实际换装。寻路时间随世界时钟存档，读档后继续排队。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PromotionOrder {
    pub job: JobId,
    requested_at: u64,
    retry_at: u64,
}

//同一份委任在等候、领取和换装时占用的物品不同。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromotionStage {
    Waiting,
    Collecting,
    Changing,
}

impl Citizen {
    //完成换装后即使动画还没结束也不能再撤回。
    pub fn pending_promotion(&self) -> Option<JobId> {
        self.promotion_order.map(|order| order.job)
    }

    //职业树和委任状只展示目标职业的实际进度。
    pub fn promotion_stage(&self, job: JobId) -> Option<PromotionStage> {
        if self.pending_promotion() != Some(job) { return None; }
        Some(match self.task {
            CitizenTask::CollectTool(trip) if trip.job == job => PromotionStage::Collecting,
            CitizenTask::Promoting { job: target, .. } if target == job => PromotionStage::Changing,
            _ => PromotionStage::Waiting,
        })
    }

    //领货任务已有独立的预约，换装时信物已经离库，只有等候中的委任还需预留数量。
    pub(crate) fn waiting_promotion(&self) -> Option<JobId> {
        let job = self.pending_promotion()?;
        (self.promotion_stage(job) == Some(PromotionStage::Waiting)).then_some(job)
    }

    //居民可从普通工作转去领取，避开就餐、休养、救援、离场和人工移动等任务。
    fn may_resume_promotion(&self) -> bool {
        !self.is_incapacitated() && self.conversation.is_none()
            && active_task_band(&self.task) <= TaskUtilityBand::JOB_SPECIALTY
            && !matches!(self.task, CitizenTask::MoveTo | CitizenTask::Farewell { .. }
                | CitizenTask::HealPatient { .. } | CitizenTask::ClericCare { .. })
    }
}

impl GameWorld {
    //撤回等候中的委任时保留手头工作。领取或换装时则交回预约或原物。
    pub(crate) fn withdraw_promotion(&mut self, i: usize) {
        if self.citizens[i].waiting_promotion().is_none() {
            interrupt_citizen_task(self, i, false);
        }
        self.citizens[i].promotion_order = None;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //等候期间只按核心定义的间隔尝试寻路。
    fn next_promotion_check(&self) -> u64 {
        let minutes = u64::from(self.resources.careers.promotion_retry_minutes);
        self.tick_count + (TICKS_PER_HOUR * minutes).div_ceil(60)
    }

    //通过新委任的资格和库存检查之后，才撤销旧委任。
    pub(crate) fn assign_promotion(&mut self, i: usize, job: JobId, kind: ResourceId, ready: bool) {
        if self.citizens[i].promotion_order.is_some() { self.withdraw_promotion(i); }
        self.citizens[i].promotion_order = Some(PromotionOrder {
            job, requested_at: self.tick_count, retry_at: self.next_promotion_check(),
        });
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        if ready {
            self.topology.ensure_fresh(&mut self.terrain);
            self.try_promotion_pickup(i, job, kind);
        }
    }

    //货位失效时释放预约，等下轮寻路时再选择可达货源。
    pub(crate) fn reroute_promotion(&mut self, i: usize) {
        if !matches!(self.citizens[i].task, CitizenTask::CollectTool(_)) { return; }
        interrupt_citizen_task(self, i, false);
        let retry_at = self.next_promotion_check();
        if let Some(order) = &mut self.citizens[i].promotion_order { order.retry_at = retry_at; }
    }

    //到货时唤醒对应委任，真正寻路仍在下一轮统一安排，不打断卸货动作。
    pub(crate) fn promotion_tool_arrived(&mut self, owner: u8, kind: ResourceId) {
        if self.resources.get(kind).meta.talisman_job.is_none() { return; }
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            if c.owner != owner { continue; }
            let Some(job) = c.waiting_promotion() else { continue };
            if self.physical_talisman_res(owner, job) == Some(kind)
                && let Some(order) = &mut self.citizens[i].promotion_order {
                order.retry_at = order.retry_at.min(self.tick_count);
            }
        }
    }

    //同一轮先处理已等候较久的居民，寻路总数计入全城派工配额。
    pub(crate) fn resume_promotions(&mut self, budget: &mut usize) {
        let mut due = Vec::new();
        for (i, c) in self.citizens.iter().enumerate() {
            let Some(order) = c.promotion_order else { continue };
            if order.retry_at > self.tick_count || c.waiting_promotion().is_none()
                || !c.may_resume_promotion() || self.town(c.owner).town_alert
                || self.campaigns.titan.snared(c.id) || c.buffs.has(crate::buffs::BuffKind::Lightning) {
                continue;
            }
            due.push((order.retry_at, order.requested_at, c.id, i));
        }
        if due.is_empty() { return; }
        due.sort_unstable();
        let retry_at = self.next_promotion_check();
        for (_, _, _, i) in due {
            if *budget == 0 { break; }
            let Some(order) = &mut self.citizens[i].promotion_order else { continue };
            order.retry_at = retry_at;
            let job = order.job;
            if self.promotion_requirement(&self.citizens[i], job).is_some_and(|rule| !rule.met()) { continue; }
            match self.promotion_qualification(&self.citizens[i], job) {
                Ok(Some(kind)) => {
                    *budget -= 1;
                    self.try_promotion_pickup(i, job, kind);
                }
                Ok(None) => self.promotion_failed(i, job, lang::tr("sim.promotion_pickup.profession_longer_requires_token")),
                Err(reason) => self.promotion_failed(i, job, &reason),
            }
        }
    }
}
