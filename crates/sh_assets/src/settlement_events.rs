use crate::i18n::{self as lang, ExpectText as _};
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
    pub campaign: Option<Campaign>,
    pub action: EventAction,
}

//战役条件随节点加载，倒计时在前置条件满足时才开始。
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Campaign {
    pub kingdom: String,
    pub peaceful: Option<bool>,
    #[serde(default)] pub peaceful_bypasses_jobs: bool,
    #[serde(default)] pub any_after: Vec<String>,
    #[serde(default)] pub jobs: std::collections::BTreeMap<String, u8>,
    pub placed: Option<String>,
    pub unless_placed: Option<String>,
    pub active_delivery: Option<String>,
    pub first_raid: Option<(String, bool)>,
    pub delay: Option<[u32; 2]>,
    pub hour: Option<u8>,
    pub shrine: Option<u8>,
    pub delivery: Option<(String, bool)>,
}

//守军的第一个成员是首领，只有出击队的战斗要求全灭。
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Battle {
    pub title: String,
    pub description: String,
    pub distance: [u32; 2],
    pub camp: Option<crate::vanilla::orc_war::Tier>,
    #[serde(default)] pub guards: Vec<crate::vanilla::orc_war::Role>,
    #[serde(default)] pub attackers: Vec<crate::vanilla::orc_war::Role>,
    #[serde(default)] pub attack_delay: u32,
    pub cycle: Option<RaidCycle>,
    pub leader: Option<String>,
    pub leader_model: Option<String>,
}

//营地的原始地标和遮罩与地术师共用体素转换逻辑。
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Landmark {
    pub brush: String,
    pub mask: Option<String>,
    pub translation: [i32; 3],
    #[serde(skip)] pub shape: Option<std::sync::Arc<crate::vanilla::geomancy::TerrainShape>>,
}

//周期袭击从战役营地出发，按出击次数、人口和本城战斗员人数控制兵力。
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct RaidCycle {
    pub interval: [u32; 2],
    pub timeout: [u32; 2],
    pub min_population: u16,
    pub cap: u16,
    pub soldier: Actor,
}

//营地人物保留自己的外观、属性和活动范围。
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Actor {
    pub name: String,
    pub model: String,
    pub outfit: Option<String>,
    pub health: u16,
    pub armor: u16,
    pub menace: u16,
    pub courage: u16,
    pub reward: u16,
    pub leash: u16,
}

//入籍只对当前事件的来客生效，不改变普通移民的种族和职业。
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settler {
    pub race: String,
    pub female: bool,
    pub name: String,
    pub job: String,
    pub level: u8,
    #[serde(default)] pub allowed_jobs: Vec<String>,
    #[serde(default)] pub equipment: Vec<String>,
    pub attributes: Option<[u8; 3]>,
    pub companion: Option<String>,
    #[serde(default)] pub traits: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum EventAction {
    TownChoice { tier: u8 },
    Battle { battle: Battle },
    Outpost { camp: crate::encounters::Camp, residents: Vec<Actor>, landmark: Option<Landmark> },
    OutpostHearth { model: String },
    DepartOutpost,
    Settler { settler: Settler },
    Grant {
        #[serde(default)] recipes: Vec<String>,
        #[serde(default)] items: std::collections::BTreeMap<String, u16>,
    },
    Trader,
    Merchant { merchant: String },
    Delivery { quest: String },
    Encounter,
    Native { handler: String },
    Bulletin {
        title: String,
        message: String,
        portrait: Option<String>,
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
            if let Some(c) = &node.campaign
                && (!node.id.starts_with(&format!("{}:", pack.namespace)) || node.repeat_days.is_some()
                    || c.delay.is_some_and(|[lo, hi]| lo > hi) || c.hour.is_some_and(|h| h > 23)
                    || !c.kingdom.starts_with(&format!("{}:", pack.namespace))) {
                return Err(AssetError::InvalidEvent(lang::trf("assets.settlement_events.operational_markings_timings_valid", &[format_args!("{}", node.id)])));
            }
            if let EventAction::Delivery { quest: id } | EventAction::Merchant { merchant: id } = &node.action
                && !id.starts_with(&format!("{}:", pack.namespace)) {
                return Err(AssetError::InvalidEvent(lang::trf("assets.settlement_events.only_triggers_package_merchants_commission", &[format_args!("{}", node.id), format_args!("{id}")])));
            }
            if let EventAction::Native { handler } = &node.action
                && !handler.starts_with(&format!("{}:", pack.namespace)) {
                return Err(AssetError::InvalidEvent(lang::trf("assets.settlement_events.only_call_mod_s_drama", &[format_args!("{}", node.id), format_args!("{handler}")])));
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
            n.after.iter().all(|p| ready.contains(p))
                && n.campaign.as_ref().is_none_or(|c| c.any_after.iter().all(|p| ready.contains(p)))
                && n.choice.as_ref().is_none_or(|(p, _)| ready.contains(p))
        }) else {
            return Err(AssetError::InvalidEvent(nodes[0].id.clone()));
        };
        let node = nodes.remove(i);
        ready.insert(node.id.clone());
        ordered.push(node);
    }
    Ok(ordered)
}

//在职业、城镇、物品和委托均完成编译后校验跨表引用。
pub(crate) fn validate(resources: &crate::defs::ResourceCatalog, vfs: &ModVfs) -> Result<()> {
    let data = resources.vanilla.as_ref().expect_text("assets.settlement_events.battle_compiled_after_kingdom");
    for node in &resources.settlement_events {
        let error = |why: &str| AssetError::InvalidEvent(format!("{} {why}", node.id));
        let campaign = node.campaign.as_ref();
        let profile = if let Some(c) = campaign {
            let k = data.kingdoms.iter().find(|d| d.id == c.kingdom && d.progression.is_some())
                .ok_or_else(|| error(lang::tr("assets.settlement_events.lack_independent_promotion_table")))?;
            if c.placed.iter().chain(&c.unless_placed).any(|uri| !resources.find(uri).is_some_and(|id| resources.get(id).meta.furniture.is_some()))
                || c.jobs.iter().any(|(id, n)| !data.jobs.get(k.base, id).is_some_and(|j| *n > 0 && *n <= j.max_level))
                || c.delivery.as_ref().is_some_and(|(id, _)| !resources.encounters.quests.contains_key(id))
                || c.active_delivery.as_ref().is_some_and(|id| !resources.encounters.quests.contains_key(id))
                || c.first_raid.as_ref().is_some_and(|(id, _)| !resources.settlement_events.iter().any(|n|
                    n.id == *id && matches!(&n.action, EventAction::Battle { battle } if battle.cycle.is_some())))
                || c.shrine.is_some_and(|p| p > 2) { return Err(error(lang::tr("assets.settlement_events.invalidity_placement_occupation_commission_route"))); }
            Some(k)
        } else { None };
        let valid_actor = |a: &Actor| a.health > 0 && !a.name.is_empty()
            && resources.encounters.visitors.contains_key(&a.model)
            && a.outfit.as_ref().is_none_or(|p| vfs.contains_file(p));
        let valid = match &node.action {
            EventAction::Outpost { camp, residents, .. } => profile.is_some() && camp.valid(vfs, residents.len())
                && residents.iter().all(&valid_actor),
            EventAction::OutpostHearth { model } => profile.is_some() && vfs.contains_file(model),
            EventAction::DepartOutpost => profile.is_some(),
            EventAction::TownChoice { tier } => profile.is_some() && (1..=3).contains(tier),
            EventAction::Battle { battle: b } => profile.is_some() && b.distance[0] > 0 && b.distance[0] <= b.distance[1]
                && b.distance[1] <= 512 && (1..=64).contains(&(b.guards.len() + b.attackers.len()))
                && b.leader_model.as_ref().is_none_or(|path| resources.encounters.visitors.contains_key(path))
                && b.cycle.as_ref().is_none_or(|c| valid_actor(&c.soldier) && c.cap > 0 && c.cap <= 64
                    && !b.guards.is_empty() && !b.attackers.is_empty() && b.camp.is_none()
                    && [c.interval, c.timeout].iter().all(|[lo, hi]| *lo > 0 && lo <= hi))
                && b.camp.is_none_or(|t| data.orc_war.camps.contains_key(&t) && !b.guards.is_empty())
                && b.guards.iter().chain(&b.attackers).all(|role| data.orc_war.units.contains_key(role)),
            EventAction::Settler { settler: s } => profile.is_some_and(|k| !s.name.is_empty()
                && data.races.resolve(&s.race).is_some_and(|race| data.races.allows(race, &s.job))
                && data.jobs.get(k.base, &s.job).is_some_and(|j| s.level > 0 && s.level <= j.max_level.max(1))
                && (s.allowed_jobs.is_empty() || s.allowed_jobs.contains(&s.job))
                && s.allowed_jobs.iter().all(|id| data.jobs.get(k.base, id).is_some())
                && s.equipment.iter().all(|uri| resources.find(uri).is_some_and(|id| resources.get(id).meta.equipment.is_some()))
                && s.companion.as_ref().is_none_or(|uri| resources.find(uri).is_some_and(|id| resources.get(id).meta.pet.is_some()))
                && s.traits.iter().all(|id| data.traits_thoughts.get_trait(id).is_some())),
            EventAction::Grant { items, recipes } => items.iter().all(|(id,n)| *n > 0 && resources.find(id).is_some())
                && recipes.iter().all(|id| data.recipes.recipes.iter().any(|r| r.manual_unlock && &r.full_id == id)),
            EventAction::Bulletin { portrait: Some(path), .. } => vfs.contains_file(path),
            _ => true,
        };
        if !valid { return Err(error(lang::tr("assets.settlement_events.invalid_battle_action_parameters_references"))); }
    }
    Ok(())
}
