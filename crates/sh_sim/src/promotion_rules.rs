use sh_assets::i18n as lang;
use sh_assets::defs::ResourceId;

use crate::promotion_pickup::{PromotionStage, PromotionStock};
use crate::scheduler::interrupt_citizen_task;
use crate::{Citizen, CitizenRace, GameWorld, JobId};

//撤回指令指定原委任的职业，避免延迟到达时中断居民已改派的其他工作。
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub enum PromotionRequest {
    Appoint(JobId),
    Withdraw(JobId),
}

//职业树、委任状和服务端共用同一份前置经历。
#[derive(Clone, Copy)]
pub struct PromotionRequirement {
    pub parent: JobId,
    pub required: u8,
    pub reached: u8,
    pub returning: bool,
}

impl PromotionRequirement {
    //曾担任过目标职业的居民可以凭信物复职。
    pub fn met(self) -> bool {
        self.returning || self.reached >= self.required
    }
}

impl GameWorld {
    //前置等级包含过去从事该职业的记录。
    pub fn promotion_requirement(&self, c: &Citizen, job: JobId) -> Option<PromotionRequirement> {
        let (parent, required) = self.promotion_parent(c, job)?;
        let key = job.alias(&self.resources);
        let mut call = c.mod_call(key, f64::from(required));
        call.args[0] = f64::from(c.highest_level_for(parent));
        let required = self.resources.native.numeric(sh_assets::native::Point::Promotion, call, key, |n| n)
            .round().clamp(0.0, 255.0) as u8;
        Some(PromotionRequirement {
            parent, required, reached: c.highest_level_for(parent), returning: c.highest_level_for(job) > 0,
        })
    }

    //正常委任和调试转职共用居民状态与种族限制。
    pub fn job_change_allowed(&self, c: &Citizen, target: JobId) -> Result<(), String> {
        if self.on_expedition(c) { return Err(lang::tr("sim.promotion_rules.expeditioners_have_identified_accompanying_occup").into()); }
        if c.race == CitizenRace::Construct { return Err(lang::tr("sim.promotion_rules.stone_assistant_only_perform_work").into()); }
        if matches!(target, JobId::Extension { .. }) && self.job_definition(c.owner, target).is_none() {
            return Err(lang::tr("sim.promotion_rules.profession_open_kingdom").into());
        }
        if !c.allows_job(target, &self.resources) {
            return Err(if c.race == CitizenRace::Rabbit {
                lang::tr("sim.promotion_rules.amber_stone_hearthlings_only_work").into()
            } else { lang::tr("sim.promotion_rules.resident_cannot_employed_profession").into() });
        }
        if c.is_incapacitated() { return Err(lang::tr("sim.promotion_rules.hearthlings_need_recover_their_mobility").into()); }
        if c.job == target { return Err(lang::tr("sim.promotion_rules.resident_current_occupation").into()); }
        Ok(())
    }

    //预约只允许延后满足前置等级，种族、职业开放情况和信物定义仍在下单时验证。
    pub(crate) fn promotion_candidate(&self, c: &Citizen, target: JobId) -> Result<Option<ResourceId>, String> {
        self.job_change_allowed(c, target)?;
        if target == JobId::Worker { return Ok(None); }
        let def = self.job_definition(c.owner, target).filter(|d| d.display_order > 0)
            .ok_or(lang::tr("sim.promotion_rules.profession_open_kingdom"))?;
        let kind = def.talisman_resource.ok_or(lang::tr("sim.promotion_rules.lack_tool_definition_profession"))?;
        self.promotion_parent(c, target).ok_or(lang::tr("sim.promotion_rules.career_s_path_invalid"))?;
        Ok(Some(kind))
    }

    //领取和换装都需要满足实际等级。
    pub(crate) fn promotion_qualification(&self, c: &Citizen, target: JobId) -> Result<Option<ResourceId>, String> {
        let Some(kind) = self.promotion_candidate(c, target)? else { return Ok(None) };
        let rule = self.promotion_requirement(c, target).ok_or(lang::tr("sim.promotion_rules.career_s_path_invalid"))?;
        if !rule.met() {
            let name = self.job_display_name(c.owner, rule.parent);
            return Err(lang::trf("sim.promotion_rules.pre_vocational_requirements_achieved_levels", &[format_args!("{name}"), format_args!("{}", rule.required)]));
        }
        Ok(Some(kind))
    }

    //信物不足时仍可预约，前置职业、种族和当前状态必须满足要求。
    pub(crate) fn check_promotion(&self, c: &Citizen, target: JobId) -> Result<Option<ResourceId>, String> {
        if let Some(stage) = c.promotion_stage(target) {
            return Err(match stage {
                PromotionStage::Waiting => lang::tr("sim.promotion_rules.mandated_awaiting_delivery_restoration"),
                PromotionStage::Collecting => lang::tr("sim.promotion_rules.hearthlings_receiving_tools_profession"),
                PromotionStage::Changing => lang::tr("sim.promotion_rules.hearthlings_profession"),
            }.into());
        }
        self.promotion_qualification(c, target)
    }

    //居民或职业定义在路上发生变动时，由任务中断逻辑释放预约或退还原物。
    pub(crate) fn validate_promotion_tool(&mut self, i: usize, target: JobId, kind: ResourceId) -> bool {
        let reason = match self.promotion_qualification(&self.citizens[i], target) {
            Ok(Some(id)) if id == kind => return true,
            Ok(_) => lang::tr("sim.promotion_rules.required_transfers_have_changed").to_owned(),
            Err(reason) => reason,
        };
        interrupt_citizen_task(self, i, false);
        self.promotion_failed(i, target, &reason);
        false
    }

    //单机与联机统一按所属城镇处理委任和撤回，换装完成后不再退还已装备的信物。
    pub fn request_promotion(&mut self, owner: u8, citizen_id: u32, request: PromotionRequest) -> Result<(), String> {
        let i = self.owned_citizen_index(owner, citizen_id)
            .ok_or(lang::tr("sim.promotion_rules.only_hearthlings_city_appointed"))?;
        let c = &self.citizens[i];
        match request {
            PromotionRequest::Withdraw(expected) => {
                if c.pending_promotion() != Some(expected) {
                    return Err(lang::tr("sim.promotion_rules.original_assignment_terminated_reassigned_cannot").into());
                }
                self.withdraw_promotion(i);
            }
            PromotionRequest::Appoint(job) => {
                if JobId::from_index(&self.resources, job.index()) != Some(job) { return Err(lang::tr("sim.promotion_rules.occupational_number_does_match_current").into()); }
                if c.promotion_stage(job).is_some() { self.check_promotion(c, job)?; }
                if let Some(id) = self.promotion_candidate(c, job)? {
                    let (ready, _) = PromotionStock::new(self, c).counts(Some(id));
                    let qualified = self.promotion_requirement(c, job).is_some_and(|r| r.met());
                    self.assign_promotion(i, job, id, ready > 0 && qualified);
                } else {
                    self.change_job_immediately(i, job)?;
                }
            }
        }
        Ok(())
    }

    //无需领取工具时，在原地结束旧任务并换装。
    pub(crate) fn change_job_immediately(&mut self, i: usize, job: JobId) -> Result<(), String> {
        if self.departure_cell(i).is_none() {
            return Err(lang::tr("sim.promotion_rules.s_standable_exit_around_bed").into());
        }
        self.stop_for_promotion(i);
        self.complete_promotion(i, job, None);
        Ok(())
    }
}
