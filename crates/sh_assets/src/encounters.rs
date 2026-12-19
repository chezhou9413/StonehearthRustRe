use std::{collections::{BTreeMap, BTreeSet}, num::NonZeroU16};
use serde::{Deserialize, Serialize};
use crate::{defs::{ResourceCatalog, ResourceId}, error::{AssetError, Result}, manifest::ModRegistry,
    native::Point, settlement_events::EventAction, vfs::ModVfs};

//商人和委托使用完整定义名。保留词典键，在生成来访和委托时才取显示文本。
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Catalog {
    pub merchants: BTreeMap<String, Merchant>,
    pub quests: BTreeMap<String, Quest>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Merchant {
    pub name: String,
    pub title: String,
    pub gold: u32,
    pub min_tier: u8,
    pub stall: Option<ResourceId>,
    pub offers: Vec<(ResourceId, u16, u16)>,
    pub buys: Option<BTreeSet<ResourceId>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Quest {
    pub title: String,
    pub description: String,
    pub speaker: String,
    pub min_tier: u8,
    pub deadline_hours: Option<u16>,
    pub repeatable: bool,
    pub requires: Vec<(ResourceId, u16)>,
    pub rewards: Vec<(ResourceId, u16)>,
    pub gold: u32,
    pub on_complete: Option<String>,
    pub on_failure: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definitions {
    #[serde(default)] merchants: Vec<Visitor>,
    #[serde(default)] quests: Vec<Delivery>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Visitor {
    id: String,
    name: String,
    title: String,
    gold: u32,
    #[serde(default)] min_tier: u8,
    stall: Option<String>,
    offers: Vec<Offer>,
    buys: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    item: String,
    count: NonZeroU16,
    price_percent: Option<NonZeroU16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    item: String,
    count: NonZeroU16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delivery {
    id: String,
    title: String,
    description: String,
    #[serde(default)] speaker: String,
    #[serde(default)] min_tier: u8,
    deadline_hours: Option<NonZeroU16>,
    #[serde(default)] repeatable: bool,
    requires: Vec<Item>,
    #[serde(default)] rewards: Vec<Item>,
    #[serde(default)] gold: u32,
    on_complete: Option<String>,
    on_failure: Option<String>,
}

//按包校验商人、摊位、货品、委托和后继处理器，拒绝含糊的重复货单。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog) -> Result<Catalog> {
    let mut out = Catalog::default();
    for package in registry.summaries() {
        let Some(path) = &package.encounter_defs else { continue };
        let defs: Definitions = registry.definition(vfs, path)?;
        let err = |why: &str| AssetError::Definition(format!("{path} 的剧情定义无效，{why}"));
        let local = |id: &str| id.split_once(':').is_some_and(|(ns, key)| ns == package.namespace
            && !key.is_empty() && key.len() <= 128 && key.trim() == key && !key.contains([':', '/']));
        let resolve = |s: &str| resources.find(s).ok_or_else(|| err(&format!("找不到物品 {s}")));
        for d in defs.merchants {
            if !local(&d.id) || d.min_tier > 3 || d.offers.is_empty() || d.name.is_empty() || d.title.is_empty() {
                return Err(err(&format!("检查商人 {} 的标识、名称、城镇等级和货单", d.id)));
            }
            let stall = d.stall.as_deref().map(resolve).transpose()?;
            if stall.is_some_and(|id| resources.get(id).meta.furniture.is_none()) {
                return Err(err(&format!("{} 的摊位必须是可放置家具", d.id)));
            }
            let mut seen = BTreeSet::new();
            let mut offers = Vec::new();
            for offer in d.offers {
                let item = resolve(&offer.item)?;
                if !resources.get(item).meta.shop_buyable || !seen.insert(item) {
                    return Err(err(&format!("{} 的商品 {} 禁售或重复", d.id, offer.item)));
                }
                offers.push((item, offer.count.get(), offer.price_percent.map_or(100, NonZeroU16::get)));
            }
            let buys = d.buys.map(|keys| keys.into_iter().map(|key| {
                let id = resolve(&key)?;
                if !resources.get(id).meta.shop_sellable { return Err(err(&format!("不能收购 {key}"))); }
                Ok(id)
            }).collect::<Result<BTreeSet<_>>>()).transpose()?;
            let def = Merchant { name: d.name, title: d.title, gold: d.gold, min_tier: d.min_tier, stall, offers, buys };
            if out.merchants.insert(d.id.clone(), def).is_some() { return Err(err(&format!("商人重复 {}", d.id))); }
        }
        for d in defs.quests {
            if !local(&d.id) || d.min_tier > 3 || d.requires.is_empty() || d.title.is_empty() {
                return Err(err(&format!("检查委托 {} 的标识、标题、城镇等级和交付要求", d.id)));
            }
            for handler in d.on_complete.iter().chain(&d.on_failure) {
                if !local(handler) || !resources.native.hooks(Point::Story).iter().any(|h| h.def.id == *handler) {
                    return Err(err(&format!("委托 {} 缺少本包 story 处理器 {handler}", d.id)));
                }
            }
            let list = |items: Vec<Item>| -> Result<Vec<_>> {
                let mut seen = BTreeSet::new();
                items.into_iter().map(|row| {
                    let item = resolve(&row.item)?;
                    if !seen.insert(item) { return Err(err(&format!("委托 {} 重复列出 {}", d.id, row.item))); }
                    Ok((item, row.count.get()))
                }).collect()
            };
            let def = Quest { title: d.title, description: d.description, speaker: d.speaker, min_tier: d.min_tier,
                deadline_hours: d.deadline_hours.map(NonZeroU16::get), repeatable: d.repeatable,
                requires: list(d.requires)?, rewards: list(d.rewards)?, gold: d.gold,
                on_complete: d.on_complete, on_failure: d.on_failure };
            if out.quests.insert(d.id.clone(), def).is_some() { return Err(err(&format!("委托重复 {}", d.id))); }
        }
    }
    for node in &resources.settlement_events {
        match &node.action {
            EventAction::Delivery { quest } if !out.quests.contains_key(quest) =>
                return Err(AssetError::InvalidEvent(format!("{} 引用未知委托 {quest}", node.id))),
            EventAction::Merchant { merchant } if !out.merchants.contains_key(merchant) =>
                return Err(AssetError::InvalidEvent(format!("{} 引用未知商人 {merchant}", node.id))),
            _ => {}
        }
    }
    Ok(out)
}
