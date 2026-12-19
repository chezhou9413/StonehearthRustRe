use std::collections::HashSet;
use std::num::NonZeroU32;

use crate::error::{AssetError, Result};
use crate::vfs::ModVfs;
use serde::Deserialize;

//节点可以依赖前序事件，也可以只在玩家作出指定选择后解锁。
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct EventNode {
    pub id: String,
    #[serde(default)]
    pub after: Vec<String>,
    pub choice: Option<(String, u8)>,
    #[serde(default)]
    pub min_day: u32,
    #[serde(default)]
    pub min_population: usize,
    #[serde(default)]
    pub min_worth: u32,
    #[serde(default)]
    pub min_tier: u8,
    #[serde(default)]
    pub requires_conflict: bool,
    pub repeat_days: Option<NonZeroU32>,
    pub action: EventAction,
}

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum EventAction {
    Trader,
    Merchant { merchant: String },
    Delivery { quest: String },
    Encounter,
    Native { handler: String },
    Bulletin {
        title: String,
        message: String,
        #[serde(default)]
        choices: Vec<String>,
    },
}

//只在加载资源时校验引用并按前置关系排序，运行中不重复解析图。
pub fn load(vfs: &ModVfs, registry: &crate::manifest::ModRegistry) -> Result<Vec<EventNode>> {
    let mut nodes: Vec<EventNode> = Vec::new();
    for pack in vfs.mounted_packs().iter().filter(|pack| pack.namespace != "stonehearth") {
        let path = format!("{}/data/settlement_events.json", pack.namespace);
        if pack.namespace != "sh_core" && !vfs.contains_file(&path) { continue; }
        let mut doc = registry.load_merged_json(vfs, &path)?;
        let list = if doc.is_object() { doc["nodes"].take() } else { doc };
        let data: Vec<EventNode> = serde_json::from_value(list).map_err(|source| AssetError::Json { uri: path, source })?;
        for node in &data {
            if let EventAction::Delivery { quest: id } | EventAction::Merchant { merchant: id } = &node.action
                && !id.starts_with(&format!("{}:", pack.namespace)) {
                return Err(AssetError::InvalidEvent(format!("{} 只能触发本包商人和交付委托 {id}", node.id)));
            }
            if let EventAction::Native { handler } = &node.action
                && !handler.starts_with(&format!("{}:", pack.namespace)) {
                return Err(AssetError::InvalidEvent(format!("{} 只能调用本模组的剧情处理器 {handler}", node.id)));
            }
        }
        nodes.extend(data);
    }
    let mut ids = HashSet::new();
    for n in &nodes {
        if n.id.is_empty() || !ids.insert(&n.id) {
            return Err(AssetError::InvalidEvent(n.id.clone()));
        }
        if let EventAction::Bulletin { choices, .. } = &n.action
            && choices.len() > 256
        {
            return Err(AssetError::InvalidEvent(n.id.clone()));
        }
    }
    for n in &nodes {
        if let Some((parent, index)) = &n.choice
            && !nodes.iter().any(|p| {
                &p.id == parent
                    && matches!(&p.action, EventAction::Bulletin { choices, .. } if usize::from(*index) < choices.len())
            })
        {
            return Err(AssetError::InvalidEvent(n.id.clone()));
        }
    }
    let mut ordered = Vec::with_capacity(nodes.len());
    let mut ready = HashSet::new();
    while !nodes.is_empty() {
        let Some(i) = nodes.iter().position(|n| {
            n.after.iter().all(|p| ready.contains(p)) && n.choice.as_ref().is_none_or(|(p, _)| ready.contains(p))
        }) else {
            return Err(AssetError::InvalidEvent(nodes[0].id.clone()));
        };
        let node = nodes.remove(i);
        ready.insert(node.id.clone());
        ordered.push(node);
    }
    Ok(ordered)
}
