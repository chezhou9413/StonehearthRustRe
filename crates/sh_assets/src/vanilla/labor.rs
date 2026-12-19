use serde::{Deserialize, Serialize};

use super::{NeedPriority, TaskGroupMask};
use crate::defs::ResourceCatalog;

//多个职业任务组可以共用一个名册开关。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkOrderTag {
    Haul,
    Mine,
    Build,
    Job,
}

//任务组的工作开关和评分区间。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LaborGroup {
    pub order: WorkOrderTag,
    pub priority: NeedPriority,
}

//通用劳作的权重与职业专属工作分开，物资箱和普通仓储沿用搬运规则的行程评分。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LaborRules {
    pub restock: LaborGroup,
    pub harvest: LaborGroup,
    pub farming_harvest: LaborGroup,
    pub clearing: LaborGroup,
    pub placement: LaborGroup,
    pub common_tasks: LaborGroup,
    pub light_fire: WorkOrderTag,
    pub build: LaborGroup,
    pub mining: LaborGroup,
    pub harvest_resource: NeedPriority,
    pub clear_item: NeedPriority,
}

impl LaborRules {
    //名册和派工通过同一张表将职业能力映射到个人与城镇开关。
    pub fn orders(&self) -> [(u32, WorkOrderTag); 9] {
        [
            (TaskGroupMask::RESTOCK, self.restock.order),
            (TaskGroupMask::HARVEST, self.harvest.order),
            (TaskGroupMask::FARMING_HARVEST, self.farming_harvest.order),
            (TaskGroupMask::CLEAR_ITEM, self.clearing.order),
            (TaskGroupMask::PLACEMENT, self.placement.order),
            (TaskGroupMask::COMMON_TASKS, self.common_tasks.order),
            (TaskGroupMask::LIGHT_FIRE, self.light_fire),
            (TaskGroupMask::BUILD, self.build.order),
            (TaskGroupMask::MINING, self.mining.order),
        ]
    }
}

impl ResourceCatalog {
    //派工过程只查询已编译的规则。
    pub fn labor_rules(&self) -> &LaborRules {
        &self.vanilla.as_ref().expect("通用劳作规则尚未编译").labor
    }
}
