use crate::{defs::{ResourceCatalog, ResourceId}, vanilla::VanillaData};
use super::{Point, Result, invalid};

//保留物品索引与数量，不按件展开。模拟过程不解析 JSON 或重复查别名。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorkPlan {
    pub steps: Vec<super::WorkStep>,
    pub handlers: Vec<Option<usize>>,
    pub station: Option<ResourceId>,
    pub load_gizmo: Option<ResourceId>,
    pub inputs: Vec<(ResourceId, u32)>,
    pub units: u32,
    pub outputs: Vec<(ResourceId, u32)>,
}

impl WorkPlan {
    //在职业和实物目录加载后解析本次所有模组的工作要求。
    pub(crate) fn compile(resources: &ResourceCatalog, vanilla: &VanillaData) -> Result<Vec<Self>> {
        for hook in resources.native.hooks(Point::WorkPlanner).iter().chain(resources.native.hooks(Point::CombatPlanner)) {
            let job = &hook.def.subject;
            if !job.is_empty() && !vanilla.jobs.by_kingdom.iter().any(|jobs| jobs.contains_key(job)) {
                return Err(invalid(format!("派工计划 {} 引用了未知职业 {job}", hook.def.id)));
            }
        }
        resources.native.hooks(Point::Work).iter().map(|hook| {
            let def = &hook.def;
            let subject = &def.subject;
            let work = def.work.as_ref().unwrap();
            if !subject.is_empty() && !vanilla.jobs.by_kingdom.iter().any(|jobs| jobs.contains_key(subject)) {
                return Err(invalid(format!("工作 {} 引用了未知职业 {subject}", def.id)));
            }
            let station = work.station.as_deref().map(|key| {
                let kind = resources.find(key).ok_or_else(|| invalid(format!("工作 {} 找不到工位 {key}", def.id)))?;
                if resources.get(kind).meta.furniture.is_none() {
                    return Err(invalid(format!("工作 {} 的工位 {key} 不是可放置家具", def.id)));
                }
                Ok(kind)
            }).transpose()?;
            let mut inputs = Vec::with_capacity(work.inputs.len());
            let load_gizmo = work.load_gizmo.as_deref().map(|key| {
                if station.is_none() || work.inputs.is_empty() {
                    return Err(invalid(format!("装填工作 {} 必须指定底座和弹药", def.id)));
                }
                resources.find(key).ok_or_else(|| invalid(format!("工作 {} 找不到装填后的机关 {key}", def.id)))
            }).transpose()?;
            let mut units = 0u32;
            for row in &work.inputs {
                let kind = resources.find(&row.item).ok_or_else(||
                    invalid(format!("工作 {} 的原料 {} 不存在", def.id, row.item)))?;
                let count = row.count.get();
                units = units.checked_add(count).ok_or_else(|| invalid(format!("工作 {} 的原料总量超过 u32 范围", def.id)))?;
                if let Some((_, amount)) = inputs.iter_mut().find(|(id, _)| *id == kind) {
                    *amount += count;
                } else {
                    inputs.push((kind, count));
                }
            }
            let mut outputs = Vec::with_capacity(work.outputs.len());
            for row in &work.outputs {
                let kind = resources.find(&row.item).ok_or_else(||
                    invalid(format!("工作 {} 的产物 {} 不存在", def.id, row.item)))?;
                if row.count.get() > u32::from(u16::MAX) {
                    return Err(invalid(format!("工作 {} 单项产量超过制作系统的单批范围", def.id)));
                }
                outputs.push((kind, row.count.get()));
            }
            let mut handlers = Vec::new();
            for (i, step) in work.steps.iter().enumerate() {
                if step.id.trim().is_empty() || step.id == "finish" || step.id.trim() != step.id
                    || work.steps[..i].iter().any(|s| s.id == step.id) {
                    return Err(invalid(format!("工作 {} 的步骤 {} 名称无效或重复", def.id, step.id)));
                }
                let index = step.handler.as_ref().map(|name| {
                    let id = format!("{}:{name}", hook.namespace);
                    resources.native.hooks(Point::WorkStep).iter().position(|h| h.def.id == id)
                        .ok_or_else(|| invalid(format!("工作 {} 的步骤 {} 找不到处理器 {id}", def.id, step.id)))
                }).transpose()?;
                handlers.push(index);
            }
            Ok(Self { station, load_gizmo, inputs, units, outputs, steps: work.steps.clone(), handlers })
        }).collect()
    }

    //按已送达总件数决定下一件需要领取的原料。
    pub fn next_item(&self, mut delivered: u32) -> Option<ResourceId> {
        for &(kind, count) in &self.inputs {
            if delivered < count { return Some(kind); }
            delivered -= count;
        }
        None
    }
}
