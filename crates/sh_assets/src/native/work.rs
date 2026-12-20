use crate::i18n as lang;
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
                return Err(invalid(lang::trf("assets.native.work_placement_programme_quote_unknown", &[format_args!("{}", hook.def.id), format_args!("{job}")])));
            }
        }
        resources.native.hooks(Point::Work).iter().map(|hook| {
            let def = &hook.def;
            let subject = &def.subject;
            let work = def.work.as_ref().unwrap();
            if !subject.is_empty() && !vanilla.jobs.by_kingdom.iter().any(|jobs| jobs.contains_key(subject)) {
                return Err(invalid(lang::trf("assets.native.work_quote_unknown_occupation", &[format_args!("{}", def.id), format_args!("{subject}")])));
            }
            let station = work.station.as_deref().map(|key| {
                let kind = resources.find(key).ok_or_else(|| invalid(lang::trf("assets.native.work_workspace_found", &[format_args!("{}", def.id), format_args!("{key}")])))?;
                if resources.get(kind).meta.furniture.is_none() {
                    return Err(invalid(lang::trf("assets.native.work_number_places_work_s", &[format_args!("{}", def.id), format_args!("{key}")])));
                }
                Ok(kind)
            }).transpose()?;
            let mut inputs = Vec::with_capacity(work.inputs.len());
            let load_gizmo = work.load_gizmo.as_deref().map(|key| {
                if station.is_none() || work.inputs.is_empty() {
                    return Err(invalid(lang::trf("assets.native.load_tasks_we_have_specify", &[format_args!("{}", def.id)])));
                }
                resources.find(key).ok_or_else(|| invalid(lang::trf("assets.native.work_cannot_find_loaded_body", &[format_args!("{}", def.id), format_args!("{key}")])))
            }).transpose()?;
            let mut units = 0u32;
            for row in &work.inputs {
                let kind = resources.find(&row.item).ok_or_else(||
                    invalid(lang::trf("assets.native.work_raw_materials_does_exist", &[format_args!("{}", def.id), format_args!("{}", row.item)])))?;
                let count = row.count.get();
                units = units.checked_add(count).ok_or_else(|| invalid(lang::trf("assets.native.work_total_raw_materials_excess", &[format_args!("{}", def.id)])))?;
                if let Some((_, amount)) = inputs.iter_mut().find(|(id, _)| *id == kind) {
                    *amount += count;
                } else {
                    inputs.push((kind, count));
                }
            }
            let mut outputs = Vec::with_capacity(work.outputs.len());
            for row in &work.outputs {
                let kind = resources.find(&row.item).ok_or_else(||
                    invalid(lang::trf("assets.native.work_s_product_does_exist", &[format_args!("{}", def.id), format_args!("{}", row.item)])))?;
                if row.count.get() > u32::from(u16::MAX) {
                    return Err(invalid(lang::trf("assets.native.work_individual_production_exceeds_individual", &[format_args!("{}", def.id)])));
                }
                outputs.push((kind, row.count.get()));
            }
            let mut handlers = Vec::new();
            for (i, step) in work.steps.iter().enumerate() {
                if step.id.trim().is_empty() || step.id == "finish" || step.id.trim() != step.id
                    || work.steps[..i].iter().any(|s| s.id == step.id) {
                    return Err(invalid(lang::trf("assets.native.work_steps_invalid_repeated_name", &[format_args!("{}", def.id), format_args!("{}", step.id)])));
                }
                let index = step.handler.as_ref().map(|name| {
                    let id = format!("{}:{name}", hook.namespace);
                    resources.native.hooks(Point::WorkStep).iter().position(|h| h.def.id == id)
                        .ok_or_else(|| invalid(lang::trf("assets.native.work_steps_cannot_find_processor", &[format_args!("{}", def.id), format_args!("{}", step.id), format_args!("{id}")])))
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
