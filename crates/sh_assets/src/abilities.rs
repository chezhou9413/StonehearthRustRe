use std::{collections::BTreeMap, num::NonZeroU32};
use serde::{Deserialize, Serialize};
use crate::{components::Kind, defs::ResourceCatalog, error::{AssetError, Result}, manifest::ModRegistry,
    native::automation::Number, vanilla::VanillaData, vfs::ModVfs};

//战斗定义只声明内容。伤害、自动选敌、持续时间和存档由模拟端处理。
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)] statuses: Vec<Status>,
    #[serde(default)] skills: Vec<Skill>,
}

//每层的加减幅度以百分数表示，脉冲生命变化为有符号的实际点数。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub id: String,
    pub label: String,
    pub ticks: NonZeroU32,
    #[serde(default)] pub max_stacks: Option<NonZeroU32>,
    #[serde(default)] pub dealt_pct: i32,
    #[serde(default)] pub taken_pct: i32,
    #[serde(default)] pub resident: crate::needs::Modifiers,
    #[serde(default)] pub silence: bool,
    #[serde(default)] pub pulse: Option<Pulse>,
}

//定时修改生命和困意，百分比按本次结算时的上限换算。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pulse {
    pub interval: NonZeroU32,
    #[serde(default)] pub hp: i32,
    #[serde(default)] pub hp_pct: i16,
    #[serde(default)] pub sleepiness: i16,
    #[serde(default)] pub sleepiness_pct: i16,
    #[serde(default)] pub immediate: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target { Enemy, Ally, Caster }

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aim { #[default] Current, Nearest, Weakest }

#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visual { #[default] Cast, Fire, Slow, Heal, Cleave, Impact, Aim }

//自动施放按当前职业建立索引，动态优先级从已校验的居民组件读取。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tactic {
    pub priority: NonZeroU32,
    #[serde(default)] pub priority_from: Option<Number>,
    #[serde(default)] pub aim: Aim,
    #[serde(default)] pub caster_hp_at_most: Option<u8>,
    #[serde(default)] pub target_hp_at_most: Option<u8>,
    #[serde(default)] pub avoid_refresh: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skill {
    pub id: String,
    pub label: String,
    pub job: String,
    pub target: Target,
    #[serde(default)] pub min_level: u8,
    pub range: f32,
    pub cooldown_ticks: NonZeroU32,
    pub recovery_ticks: NonZeroU32,
    #[serde(default)] pub radius: f32,
    #[serde(default)] pub damage: f32,
    #[serde(default)] pub attack_scale: f32,
    #[serde(default)] pub pierce: f32,
    #[serde(default)] pub heal: f32,
    #[serde(default)] pub apply: Vec<String>,
    #[serde(default)] pub remove: Vec<String>,
    #[serde(default)] pub visual: Visual,
    #[serde(default)] pub ai: Option<Tactic>,
    #[serde(skip)] pub applied: Vec<usize>,
    #[serde(skip)] pub removed: Vec<usize>,
}

//定义顺序对应存档中的槽位，运行时不重复解析状态和职业标识。
#[derive(Default, Debug, Clone)]
pub struct Catalog {
    pub skills: Vec<Skill>,
    pub statuses: Vec<Status>,
    pub skill_ids: BTreeMap<String, usize>,
    pub status_ids: BTreeMap<String, usize>,
    pub tactics: BTreeMap<String, Vec<usize>>,
}

//本包定义使用完整名称，跨包引用必须带上对方的命名空间。
fn check_id(id: &str, ns: &str, label: &str) -> Result<()> {
    if !id.split_once(':').is_some_and(|(owner, name)| owner == ns && !name.trim().is_empty()
        && name.trim() == name && !name.contains([':', '/'])) || label.trim().is_empty() {
        return Err(AssetError::Definition(format!("{ns} 的战斗定义 {id} 需要有效的本包标识和名称")));
    }
    Ok(())
}

impl Catalog {
    //先登记所有包的定义，再解析互相引用的技能与状态。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, r: &ResourceCatalog, vanilla: &VanillaData) -> Result<Self> {
        let mut out = Self::default();
        for package in registry.summaries() {
            let Some(path) = &package.combat_defs else { continue };
            let file: File = registry.definition(vfs, path)?;
            for status in file.statuses {
                check_id(&status.id, &package.namespace, &status.label)?;
                if status.pulse.as_ref().is_some_and(|p| {
                    (p.hp == 0 && p.hp_pct == 0 && p.sleepiness == 0 && p.sleepiness_pct == 0)
                        || (!p.immediate && p.interval > status.ticks)
                }) {
                    return Err(AssetError::Definition(format!("状态 {} 的脉冲必须有非零变化且能在到期前触发", status.id)));
                }
                if out.status_ids.insert(status.id.clone(), out.statuses.len()).is_some() {
                    return Err(AssetError::Definition(format!("重复的状态 {}", status.id)));
                }
                out.statuses.push(status);
            }
            for skill in file.skills {
                check_id(&skill.id, &package.namespace, &skill.label)?;
                if out.skill_ids.insert(skill.id.clone(), out.skills.len()).is_some() {
                    return Err(AssetError::Definition(format!("重复的技能 {}", skill.id)));
                }
                out.skills.push(skill);
            }
        }
        for (slot, s) in out.skills.iter_mut().enumerate() {
            let error = |why: &str| AssetError::Definition(format!("技能 {} {why}", s.id));
            if !vanilla.jobs.by_kingdom.iter().any(|jobs| jobs.contains_key(&s.job)) {
                return Err(error(&format!("引用了未知职业 {}", s.job)));
            }
            if [s.range, s.radius, s.damage, s.attack_scale, s.heal].iter().any(|v| !v.is_finite() || *v < 0.0)
                || !(0.0..=1.0).contains(&s.pierce) || s.target != Target::Caster && s.range == 0.0 {
                return Err(error("距离、伤害和治疗量必须有效，穿甲比例应在 0 到 1 之间"));
            }
            let offensive = s.damage > 0.0 || s.attack_scale > 0.0;
            if (s.target == Target::Enemy && s.heal > 0.0) || (s.target != Target::Enemy && offensive)
                || !offensive && s.heal == 0.0 && s.apply.is_empty() && s.remove.is_empty() {
                return Err(error("效果为空或与目标阵营冲突"));
            }
            let ns = s.id.split_once(':').unwrap().0;
            let resolve = |names: &[String]| -> Result<Vec<usize>> {
                let mut slots = Vec::new();
                for name in names {
                    let key = if name.contains(':') { name.clone() } else { format!("{ns}:{name}") };
                    let index = *out.status_ids.get(&key).ok_or_else(|| error(&format!("找不到状态 {key}")))?;
                    if slots.contains(&index) { return Err(error(&format!("重复引用状态 {key}"))); }
                    slots.push(index);
                }
                Ok(slots)
            };
            s.applied = resolve(&s.apply)?;
            s.removed = resolve(&s.remove)?;
            if let Some(ai) = &mut s.ai {
                if ai.caster_hp_at_most.into_iter().chain(ai.target_hp_at_most).any(|n| n > 100) {
                    return Err(error("生命百分比不能超过 100"));
                }
                if let Some(n) = &mut ai.priority_from {
                    if !n.component.contains(':') { n.component = format!("{ns}:{}", n.component); }
                    let d = r.components.get(&n.component).ok_or_else(|| error(&format!("找不到组件 {}", n.component)))?;
                    if d.entity != Kind::Citizen || !d.subject.is_empty() && d.subject != s.job {
                        return Err(error("优先级组件与职业不匹配"));
                    }
                    n.default = *d.defaults.numbers.get(&n.field).ok_or_else(|| error(&format!("缺少数值字段 {}", n.field)))?;
                    n.automatic = d.automatic;
                }
                out.tactics.entry(s.job.clone()).or_default().push(slot);
            }
        }
        Ok(out)
    }
}
