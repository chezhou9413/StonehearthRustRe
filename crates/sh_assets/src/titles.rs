use crate::i18n as lang;
use crate::{error::{AssetError, Result}, manifest::ModRegistry, vfs::ModVfs};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Table = BTreeMap<String, Title>;

//同一累计值在人物和随身装备上可以有不同的名字和门槛。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Catalog {
    pub population: Table,
    pub equipment: Table,
    pub renown_percent: BTreeMap<String, u16>,
    pub conversation: Option<Conversation>,
    pub enemies: BTreeMap<String, Vec<String>>,
    pub job_actions: BTreeMap<String, String>,
    pub supplies: BTreeMap<String, String>,
    pub harvest: BTreeMap<String, String>,
    pub batches: BTreeMap<String, String>,
}

//对话双方各自比较对方声望，按千分比区分七档印象。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Conversation {
    pub minimum: u32,
    pub thresholds: [u32; 6],
    pub thoughts: [String; 7],
}

impl Conversation {
    //同等声望一档包含两端，低于和高于该区间时按各自的阈值分档。
    pub fn impression(&self, own: u32, other: u32) -> Option<&str> {
        if other < self.minimum { return None; }
        let score = u64::from(other) * 1000;
        let base = u64::from(own.max(self.minimum));
        let level = self.thresholds.iter().enumerate().take_while(|&(i, &threshold)| {
            let limit = base * u64::from(threshold);
            if i < 3 { score >= limit } else { score > limit }
        }).count();
        Some(&self.thoughts[level])
    }
}

//统计名是跨存档的标识，语言切换不会更改它。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Title {
    pub group: String,
    pub ranks: Vec<Rank>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rank {
    pub name: String,
    pub description: String,
    pub required: u32,
    pub renown: u32,
}

impl Title {
    //一次行动可能跨越多级，声望只计算最高一级。
    pub fn achieved(&self, progress: u32) -> Option<&Rank> {
        self.ranks.iter().rev().find(|r| progress >= r.required)
    }
}

//不同模组可以补充其他类别，同一计数的覆盖由原有定义补丁处理。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Catalog> {
    let mut out = Catalog::default();
    for path in registry.summaries().iter().filter_map(|m| m.title_defs.as_ref()) {
        let defs: Catalog = registry.definition(vfs, path)?;
        let error = |id: &str| AssetError::Definition(lang::trf("assets.titles.invalid_repeated_terms_reference", &[format_args!("{path}"), format_args!("{id}")]));
        for (source, table) in [(defs.population, &mut out.population), (defs.equipment, &mut out.equipment)] {
            for (id, title) in source {
                if !id.split_once('/').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
                    || title.group.is_empty() || title.ranks.is_empty()
                    || title.ranks.iter().any(|r| r.name.is_empty() || r.required == 0)
                    || title.ranks.windows(2).any(|p| p[0].required >= p[1].required)
                    || table.insert(id.clone(), title).is_some() {
                    return Err(error(&id));
                }
            }
        }
        out.renown_percent.extend(defs.renown_percent);
        if let Some(rule) = defs.conversation {
            if out.conversation.is_some() || rule.minimum == 0 || rule.thoughts.iter().any(|id| id.is_empty())
                || rule.thresholds.windows(2).any(|pair| pair[0] >= pair[1]) {
                return Err(error("conversation"));
            }
            out.conversation = Some(rule);
        }
        out.enemies.extend(defs.enemies);
        out.job_actions.extend(defs.job_actions);
        out.supplies.extend(defs.supplies);
        out.harvest.extend(defs.harvest);
        out.batches.extend(defs.batches);
    }
    for id in out.enemies.values().flatten().chain(out.job_actions.values()).chain(out.supplies.values())
        .chain(out.harvest.values()).chain(out.batches.values()) {
        if !out.population.contains_key(id) && !out.equipment.contains_key(id) {
            return Err(AssetError::Definition(lang::trf("assets.titles.unregistered_designation_statistics", &[format_args!("{id}")])));
        }
    }
    Ok(out)
}
