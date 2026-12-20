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
        if self.on_expedition(c) { return Err("远征队员已确定随行职业和装备".into()); }
        if c.race == CitizenRace::Construct { return Err("石构助手只能承担劳作任务".into()); }
        if matches!(target, JobId::Extension { .. }) && self.job_definition(c.owner, target).is_none() {
            return Err("该王国未开放此职业".into());
        }
        if !c.allows_job(target) {
            return Err(if c.race == CitizenRace::Rabbit {
                "琥珀石氏族居民只能担任工人、弓箭手、石匠或地术师".into()
            } else { "这名居民不能担任该职业".into() });
        }
        if c.is_incapacitated() { return Err("居民需要先恢复行动能力".into()); }
        if c.job == target { return Err("该居民已是当前职业".into()); }
        Ok(())
    }

    //在委任、取件和换装时都核对本人的资格。已预约的信物不再占用第二份库存。
    pub(crate) fn promotion_qualification(&self, c: &Citizen, target: JobId) -> Result<Option<ResourceId>, String> {
        self.job_change_allowed(c, target)?;
        if target == JobId::Worker { return Ok(None); }
        let def = self.job_definition(c.owner, target).filter(|d| d.display_order > 0)
            .ok_or("该王国未开放此职业")?;
        let kind = def.talisman_resource.ok_or("缺少该职业的工具定义")?;
        let rule = self.promotion_requirement(c, target).ok_or("该职业的前置路线无效")?;
        if !rule.met() {
            let name = self.job_display_name(c.owner, rule.parent);
            return Err(format!("需要前置职业「{name}」达到 {} 级", rule.required));
        }
        Ok(Some(kind))
    }

    //委任状和服务端按同一份实物余额判断能否委任。
    pub(crate) fn check_promotion(&self, c: &Citizen, target: JobId, tools: u32) -> Result<Option<ResourceId>, String> {
        if let Some(stage) = c.promotion_stage(target) {
            return Err(match stage {
                PromotionStage::Waiting => "已委任，等待信物送达或通路恢复",
                PromotionStage::Collecting => "居民正在领取该职业的工具",
                PromotionStage::Changing => "居民正在就任该职业",
            }.into());
        }
        let kind = self.promotion_qualification(c, target)?;
        if tools == 0 && let Some(id) = kind {
            return Err(format!("没有可供委任的转职信物「{}」", self.resources.get(id).display_name));
        }
        Ok(kind)
    }

    //居民或职业定义在路上发生变动时，由任务中断逻辑释放预约或退还原物。
    pub(crate) fn validate_promotion_tool(&mut self, i: usize, target: JobId, kind: ResourceId) -> bool {
        let reason = match self.promotion_qualification(&self.citizens[i], target) {
            Ok(Some(id)) if id == kind => return true,
            Ok(_) => "所需的转职信物已变更".to_owned(),
            Err(reason) => reason,
        };
        interrupt_citizen_task(self, i, false);
        self.promotion_failed(i, target, &reason);
        false
    }

    //单机与联机统一按所属城镇处理委任和撤回，换装完成后不再退还已装备的信物。
    pub fn request_promotion(&mut self, owner: u8, citizen_id: u32, request: PromotionRequest) -> Result<(), String> {
        let i = self.citizens.iter().position(|c| c.id == citizen_id && c.owner == owner)
            .ok_or("只能委任本城居民")?;
        let c = &self.citizens[i];
        match request {
            PromotionRequest::Withdraw(expected) => {
                if c.pending_promotion() != Some(expected) {
                    return Err("原委任已结束或已改派，无法撤回".into());
                }
                self.withdraw_promotion(i);
                Ok(())
            }
            PromotionRequest::Appoint(job) => {
                if JobId::from_index(&self.resources, job.index()) != Some(job) { return Err("职业编号与当前目录不一致".into()); }
                let (ready, incoming) = match self.physical_talisman_res(owner, job) {
                    Some(id) => PromotionStock::new(self, c).counts(Some(id)),
                    None => (0, 0),
                };
                if let Some(id) = self.check_promotion(c, job, ready + incoming)? {
                    self.assign_promotion(i, job, id, ready > 0);
                } else {
                    self.change_job_immediately(i, job)?;
                }
                Ok(())
            }
        }
    }

    //无需领取工具时，在原地结束旧任务并换装。
    pub(crate) fn change_job_immediately(&mut self, i: usize, job: JobId) -> Result<(), String> {
        if self.departure_cell(i).is_none() {
            return Err("床椅周围没有可站立的出口，疏通后才能转职".into());
        }
        self.stop_for_promotion(i);
        self.complete_promotion(i, job, None);
        Ok(())
    }
}
