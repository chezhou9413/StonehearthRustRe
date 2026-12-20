use crate::i18n as lang;
use std::{collections::BTreeMap, num::NonZeroU32};
use serde::{Deserialize, Serialize};
use crate::{components::Kind, defs::{ResourceCatalog, ResourceId}};
use super::{Point, Result, WorkItem, invalid};

//职业工作在工坊和专业任务之后派发，空闲工作等常规劳动也未分配时再派发。
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage { Profession, Idle }

//组件数值在加载时解析成完整标识，调度时只查本人的覆盖值。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Number {
    pub component: String,
    pub field: String,
    #[serde(skip)] pub default: i64,
    #[serde(skip)] pub automatic: bool,
}

//固定权重和由 DLL 按居民填写的权重可以参与同一次排序。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Priority { Fixed(NonZeroU32), Field(Number) }

//只要有一条范围条件不满足，居民就跳过这项工作。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub value: Number,
    #[serde(default)] pub min: Option<i64>,
    #[serde(default)] pub max: Option<i64>,
}

//自动派工沿用手动工作的工时、职业等级、原料与产物。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AutoWork {
    pub stage: Stage,
    pub priority: Priority,
    #[serde(default)] pub hours: Option<[u8; 2]>,
    #[serde(default)] pub cooldown_ticks: u32,
    #[serde(default)] pub max_active: Option<NonZeroU32>,
    #[serde(default)] pub can_level: bool,
    #[serde(default)] pub when: Vec<Condition>,
    #[serde(default)] pub station_from: Option<Number>,
    #[serde(default)] pub maintain: Option<WorkItem>,
    #[serde(skip)] pub product: Option<ResourceId>,
}

//按职业与派工阶段查询工作槽位，槽位顺序沿用多个模组共同确定的绑定顺序。
#[derive(Clone, Debug, Default)]
pub struct Schedule {
    pub jobs: BTreeMap<String, [Vec<usize>; 2]>,
    pub rules: Vec<Option<AutoWork>>,
}

impl Schedule {
    //组件、工位和成品已经进入目录，加载失败时指出对应的工作定义。
    pub(crate) fn compile(r: &ResourceCatalog) -> Result<Self> {
        let mut out = Self::default();
        for (slot, hook) in r.native.hooks(Point::Work).iter().enumerate() {
            let d = &hook.def;
            let work = d.work.as_ref().unwrap();
            let Some(mut rule) = work.auto.clone() else {
                out.rules.push(None);
                continue;
            };
            let error = |why: &str| invalid(lang::trf("assets.native.work_invalid_auto_assigner_configuration", &[format_args!("{}", d.id), format_args!("{why}")]));
            if d.subject.is_empty() { return Err(error(lang::tr("assets.native.please_specify_profession_subject"))); }
            if let Some([start, end]) = rule.hours && (start >= 24 || end > 24 || start == end) {
                return Err(error(lang::tr("assets.native.starting_point_hours_should_end")));
            }
            let bind = |n: &mut Number| -> Result<()> {
                if !n.component.contains(':') { n.component = format!("{}:{}", hook.namespace, n.component); }
                let def = r.components.get(&n.component).ok_or_else(|| error(&lang::trf("assets.native.component_found", &[format_args!("{}", n.component)])))?;
                if def.entity != Kind::Citizen || !def.subject.is_empty() && def.subject != d.subject {
                    return Err(error(&lang::trf("assets.native.component_applicable_occupation", &[format_args!("{}", def.id), format_args!("{}", d.subject)])));
                }
                let default = def.defaults.numbers.get(&n.field).ok_or_else(||
                    error(&lang::trf("assets.native.component_numerical_fields", &[format_args!("{}", def.id), format_args!("{}", n.field)])))?;
                n.default = *default;
                n.automatic = def.automatic;
                Ok(())
            };
            if let Priority::Field(n) = &mut rule.priority { bind(n)?; }
            if let Some(n) = &mut rule.station_from {
                if work.station.is_none() { return Err(error(lang::tr("assets.native.organisation"))); }
                bind(n)?;
            }
            for condition in &mut rule.when {
                bind(&mut condition.value)?;
                if condition.min.is_none() && condition.max.is_none()
                    || condition.min.zip(condition.max).is_some_and(|(a, b)| a > b) {
                    return Err(error(lang::tr("assets.native.when_valid_min_max_range")));
                }
            }
            if let Some(target) = &rule.maintain {
                let id = r.find(&target.item).ok_or_else(|| error(&lang::trf("assets.native.object_found", &[format_args!("{}", target.item)])))?;
                if !r.mod_work[slot].outputs.iter().any(|(kind, _)| *kind == id) {
                    return Err(error(lang::tr("assets.native.i_m_gonna_need_point")));
                }
                rule.product = Some(id);
            }
            out.jobs.entry(d.subject.clone()).or_default()[rule.stage as usize].push(slot);
            out.rules.push(Some(rule));
        }
        Ok(out)
    }
}
