use crate::i18n as lang;
use serde::Serialize;
use serde_json::Value;

use crate::{manifest::ModRegistry, vanilla::{TaskGroupMask, jobs::read_task_groups}, vfs::ModVfs};

//石构助手由实体的初始职业决定分工。多工魔像与采矿魔像共用骨架。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum GolemJob { Harvest, Mine, Restock, Worker }

impl GolemJob {
    //放置窗口和选中框共用实际能领取的工作说明。
    pub fn description(self) -> &'static str {
        match self {
            Self::Harvest => lang::tr("assets.vanilla.collection_tagged_resources_harvesting_agricultu"),
            Self::Worker => lang::tr("assets.vanilla.harvesting_agricultural_land_mining_barrier"),
            Self::Mine => lang::tr("assets.vanilla.excavation_demarcated_mining_areas_construction"),
            Self::Restock => lang::tr("assets.vanilla.removal_replacements_removal_barriers_constructi"),
        }
    }
}

//随物品定义编译，回收后再次部署仍使用原来的名额规则。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct GolemSpec {
    pub job: GolemJob,
    pub limited: bool,
    pub max_health: u32,
    pub speed: u16,
    pub backpack_capacity: usize,
    pub groups: TaskGroupMask,
}

impl GolemSpec {
    //奖励版搬运魔像使用相同职业，但没有城镇部署上限标签。
    pub(super) fn read(doc: &Value, vfs: &ModVfs, registry: &ModRegistry) -> Option<Self> {
        let initial = doc.pointer("/components/stonehearth:job/initial_job")?.as_str()?;
        let job = match initial {
            "stonehearth:jobs:npc:harvester" => GolemJob::Harvest,
            "stonehearth:jobs:npc:miner" => GolemJob::Mine,
            "stonehearth:jobs:npc:restocker" => GolemJob::Restock,
            _ if doc.pointer("/entity_data/stonehearth:item_placement_limit/tag")?.as_str()? == "golem" => GolemJob::Worker,
            _ => return None,
        };
        let limited = doc.pointer("/entity_data/stonehearth:item_placement_limit/tag")
            .is_some_and(|tag| tag == "golem");
        let max_health = u32::try_from(doc.pointer("/components/stonehearth:attributes/max_health/value")?.as_u64()?).ok()?;
        let speed = u16::try_from(doc.pointer("/components/stonehearth:attributes/speed/value")?.as_u64()?).ok()?;
        let groups = registry.load_merged_json(vfs, initial)
            .and_then(|job_doc| read_task_groups(&job_doc, initial))
            .inspect_err(|e| log::error!("{}", lang::trf("assets.vanilla.read_work_magic_failed", &[format_args!("{initial}"), format_args!("{e}")]))).ok()?;
        let backpack_capacity = if groups.has(TaskGroupMask::RESTOCK) {
            let storage = doc.pointer("/components/stonehearth:storage")?;
            if storage["type"] != "backpack" { return None; }
            usize::try_from(storage["capacity"].as_u64()?).ok().filter(|&v| v > 0)?
        } else { 0 };
        (max_health > 0 && speed > 0 && groups.0 != 0)
            .then_some(Self { job, limited, max_health, speed, backpack_capacity, groups })
    }
}
