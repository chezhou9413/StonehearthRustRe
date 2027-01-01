use crate::entity::{Citizen, CitizenTask};

//AI 效用分层（[0.0..1.0]，高优先级可安全抢占低优先级日常杂务）
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct TaskUtilityBand(pub f32);

impl TaskUtilityBand {
    pub const INCAPACITATED: f32 = 1.00;
    pub const RESCUE_ALLY: f32 = 0.98;
    pub const COMBAT_OR_STARVING: f32 = 0.95;
    pub const EXHAUSTED_SLEEP: f32 = 0.82;
    pub const HUNGRY_MEAL: f32 = 0.72;
    pub const JOB_SPECIALTY: f32 = 0.55;
    pub const GENERAL_LABOR: f32 = 0.40;
    pub const IDLE_SOCIAL: f32 = 0.15;
}

//根据居民当前的任务确定抢占优先级。
pub fn active_task_band(task: &CitizenTask) -> f32 {
    match task {
        CitizenTask::AwaitExit { .. } => TaskUtilityBand::INCAPACITATED,
        CitizenTask::Idle | CitizenTask::MoveTo | CitizenTask::PetChat { .. } | CitizenTask::Pray { .. } | CitizenTask::Celebrate { .. }
        | CitizenTask::Dance { .. } | CitizenTask::VictoryParty { .. } | CitizenTask::Farewell { .. }
        | CitizenTask::AdmireFire { .. } => TaskUtilityBand::IDLE_SOCIAL,
        CitizenTask::Fight { .. } | CitizenTask::Manual { .. } | CitizenTask::Panic { .. } | CitizenTask::Teleport { .. }
        | CitizenTask::DepartTown { .. } | CitizenTask::Promoting { .. } => TaskUtilityBand::COMBAT_OR_STARVING,
        CitizenTask::Rescue { .. } => TaskUtilityBand::RESCUE_ALLY,
        CitizenTask::Sleep { .. } | CitizenTask::SeekBed { .. } => TaskUtilityBand::EXHAUSTED_SLEEP,
        CitizenTask::ConsumeNeed(_) | CitizenTask::Eat { .. } | CitizenTask::SeekFood { .. } => TaskUtilityBand::HUNGRY_MEAL,
        CitizenTask::CollectTool(_) | CitizenTask::CollectGear(_) | CitizenTask::AnimalWork(_) | CitizenTask::WorkSupply(_) | CitizenTask::CraftWork { .. }
        | CitizenTask::CraftHandling(_) | CitizenTask::CraftDelivery(_) | CitizenTask::ModWork { .. }
        | CitizenTask::FarmWork { .. } | CitizenTask::DropHarvest { .. }
        | CitizenTask::TrapPatrol { .. }
        | CitizenTask::PatrolDuty { .. }
        | CitizenTask::TendPasture { .. }
        | CitizenTask::Planter(_)
        | CitizenTask::Activity(_)
        | CitizenTask::Alter(_)
        | CitizenTask::Fertilize(_)
        | CitizenTask::RepairSiege { .. }
        | CitizenTask::ClericCare { .. } | CitizenTask::HealPatient { .. } => TaskUtilityBand::JOB_SPECIALTY,
        CitizenTask::BuildWork { .. } | CitizenTask::LightFire(_)
        | CitizenTask::MineWork { .. }
        | CitizenTask::Harvest { .. }
        | CitizenTask::ClearItem { .. }
        | CitizenTask::HaulPickup { .. }
        | CitizenTask::PickingUp { .. }
        | CitizenTask::HaulDeliver { .. }
        | CitizenTask::HaulLoose { .. }
        | CitizenTask::PuttingDown { .. } => TaskUtilityBand::GENERAL_LABOR,
    }
}

//只有需求评分明显高于正在做的工作时，才允许中途切换任务。
pub fn should_preempt_task(c: &Citizen, need_score: f32) -> bool {
    if c.is_incapacitated() || c.casting_heal() {
        return false;
    }
    if matches!(c.task, CitizenTask::HealPatient { patient_id, .. } if patient_id == c.id) {
        return false;
    }
    let current = active_task_band(&c.task);
    !matches!(
        c.task,
        CitizenTask::MoveTo | CitizenTask::Manual { .. } | CitizenTask::CollectTool(_) | CitizenTask::Promoting { .. }
            | CitizenTask::SeekFood { .. }
            | CitizenTask::ConsumeNeed(_)
            | CitizenTask::Eat { .. }
            | CitizenTask::SeekBed { .. }
            | CitizenTask::Sleep { .. }
            | CitizenTask::AwaitExit { .. }
            | CitizenTask::Fight { .. }
            | CitizenTask::Panic { .. }
            | CitizenTask::Rescue { .. }
    ) && need_score > current + 0.10
}
