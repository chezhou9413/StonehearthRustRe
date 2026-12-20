use crate::i18n as lang;
use std::collections::BTreeMap;
use serde::Serialize;
use serde_json::Value;

use crate::error::Result;
use crate::vanilla::goblin_tribute::{invalid, range};
use crate::vanilla::monsters_gm::template_key;
use crate::vanilla::treasure::TableReader;
use crate::vanilla::{MonstersAndGmCatalog, orc_war, constants::parse_duration_hours};
use super::{ROOT, TIERS};

//生成器先抽档位，等候结束时再按当前群系和时间选出一支队伍。
#[derive(Debug, Clone, Serialize)]
pub struct Parties {
    pub tiers: Vec<Tier>,
    pub wild: super::wild::Rules,
    pub forest: super::forest::Rules,
    pub profiles: BTreeMap<String, Profile>,
    pub departure: Departure,
}

//不同任务的整队停留时间和成员逐个离场的延迟分别读表。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Departure {
    pub lifetime: f32,
    pub delay: [u32; 2],
}

impl Departure {
    //从等待节点沿出口读取后继的清场范围。
    pub(super) fn load(encounter: &impl Fn(&str) -> Result<Value>, key: &str) -> Result<Self> {
        let wait = encounter(key)?;
        let lifetime = wait["wait_info"]["duration"].as_str().and_then(parse_duration_hours)
            .filter(|h| *h > 0.0).ok_or_else(|| invalid(key))?;
        let cleanup = encounter(wait["out_edge"].as_str().ok_or_else(|| invalid(key))?)?;
        let delay = range(&cleanup["destroy_entity_info"]["random_delay"], key)?;
        Ok(Self { lifetime, delay })
    }
}

//同档位的多条出口只会触发一条。
#[derive(Debug, Clone, Serialize)]
pub struct Tier {
    pub delay: f32,
    pub choices: Vec<Party>,
}

//队伍用入口名记录累计出现次数和活跃任务。
#[derive(Debug, Clone, Serialize)]
pub struct Party {
    pub key: String,
    pub weight: u32,
    pub blocked_hours: Option<[u8; 2]>,
    pub biomes: Vec<u8>,
    pub distance: [i32; 2],
    pub pillage: [i32; 2],
    pub sighting: String,
    pub groups: Vec<Group>,
}

//位置和人数按成员组读取，重复遭遇的缩放只影响设有倍率的组。
#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub template: String,
    pub role: PartyRole,
    pub count: [u32; 2],
    pub scale: Option<(f32, u32)>,
    pub offset: [i32; 2],
    pub radius: i32,
    pub leash: Option<f32>,
}

//野外生物与亡灵由种群决定外观，兽人军团沿用同一套角色和装备定义。
#[derive(Debug, Clone, Copy, Serialize, serde::Deserialize)]
#[serde(rename_all(deserialize = "snake_case"))]
pub enum PartyRole {
    #[serde(skip_deserializing)]
    Orc(orc_war::Role),
    Wolf, Alligator, Entling, StoneGolem, LittleStoneGolem, Zilla, Skeleton,
    #[serde(alias = "zombie_giant")]
    Zombie,
}

//按袭击模板定位战役中的同一角色，外观和编队沿用其身份。
#[derive(Debug, Clone, Serialize)]
pub struct Profile {
    pub orc: Option<orc_war::Role>,
}

//场景中同一份亡灵调校可同时用于骷髅和僵尸，外观须由成员组决定。
pub(super) fn group(reader: &TableReader<'_>, gm: &MonstersAndGmCatalog, orcs: &orc_war::Rules,
    profiles: &mut BTreeMap<String, Profile>, member: &Value, origin: [i32; 2]) -> Result<Group> {
    let uri = member["tuning"].as_str().ok_or_else(|| invalid(lang::tr("assets.vanilla.environmental_attack_member")))?;
    let spawn = reader.resources.creatures.spawns.get(uri);
    let template = if spawn.is_some() { uri.to_owned() } else { template_key(reader.registry, reader.vfs, uri)? };
    if !gm.monsters.contains_key(&template) { return Err(invalid(uri)); }
    let profile = match profiles.entry(template.clone()) {
        std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::btree_map::Entry::Vacant(entry) => {
            let orc = orcs.units.iter().find_map(|(&role, unit)| (unit.template == template).then_some(role));
            entry.insert(Profile { orc })
        }
    };
    let from = &member["from_population"];
    let role = if let Some(body) = spawn { body.role } else if let Some(role) = profile.orc { PartyRole::Orc(role) } else {
        serde_json::from_value(from["role"].clone())
            .map_err(|_| invalid(&lang::trf("assets.vanilla.role_species", &[format_args!("{uri}"), format_args!("{}", from["role"])])))?
    };
    let offset = position(&from["location"], uri)?;
    let leash = member.get("combat_leash_range").map(|v| v.as_f64().filter(|&r| r > 0.0)
        .map(|r| r as f32).ok_or_else(|| invalid(uri))).transpose()?;
    let count = if from.get("min").is_none() && from.get("max").is_none() {
        [1, 1]
    } else { range(from, uri)? };
    let radius = from.get("range").map(|v| v.as_u64().and_then(|r| i32::try_from(r).ok())
        .ok_or_else(|| invalid(uri))).transpose()?.unwrap_or(0);
    let scale = from.get("scale_with_run").map(|s| {
        let factor = s["scale_factor"].as_f64().filter(|v| *v > 0.0).ok_or_else(|| invalid(uri))?;
        let cap = s["encounter_cap"].as_u64().and_then(|v| u32::try_from(v).ok())
            .filter(|v| *v > 0).ok_or_else(|| invalid(uri))?;
        Ok::<_, crate::error::AssetError>((factor as f32, cap))
    }).transpose()?;
    Ok(Group { template, role, count, leash, scale, radius,
        offset: [origin[0] + offset[0], origin[1] + offset[1]] })
}

//任务和成员的平面坐标均以集结点为原点。
pub(super) fn position(v: &Value, key: &str) -> Result<[i32; 2]> {
    let axis = |name: &str| v[name].as_i64().and_then(|n| i32::try_from(n).ok()).ok_or_else(|| invalid(key));
    Ok([axis("x")?, axis(if v.get("z").is_some() { "z" } else { "y" })?])
}

//环境袭击和树精追讨共用掠夺任务的编队、出发位置和目击警报。
pub(super) fn party(reader: &TableReader<'_>, gm: &MonstersAndGmCatalog, orcs: &orc_war::Rules,
    profiles: &mut BTreeMap<String, Profile>, key: &str, weight: u32, mission: &Value) -> Result<Party> {
    let info = &mission["create_mission_info"];
    let data = &info["mission"];
    let tests = &mission["can_start"]["test_1"];
    let blocked_hours = tests.pointer("/time_of_day_check/value").map(|v| range(v, key)).transpose()?;
    //不同测试组是并列入口，保留完整群系标识以区分共用气候的地图。
    let biomes = mission["can_start"].as_object().into_iter().flat_map(|tests| tests.values())
        .filter_map(|test| test["biome_check"]["value"].as_str())
        .map(|id| reader.resources.biomes.iter().find(|b| b.id == id)
            .map(|b| b.kind.slot).ok_or_else(|| invalid(id))).collect::<Result<Vec<_>>>()?;
    let origin = position(&data["offset"], key)?;
    let members = data["members"].as_object().ok_or_else(|| invalid(key))?;
    let mut groups = Vec::new();
    for member in members.values().filter(|m| m["from_population"]["max"] != 0) {
        groups.push(group(reader, gm, orcs, profiles, member, origin)?);
    }
    if groups.is_empty() { return Err(invalid(key)); }
    //固定位置的成员优先落地，避免可散开的队友占去唯一的格子。
    groups.sort_by_key(|g| g.radius);
    Ok(Party {
        key: key.to_owned(), weight, blocked_hours, biomes, groups,
        distance: range(&info["spawn_range"], key)?, pillage: range(&data["pillage_radius"], key)?,
        sighting: data["sighted_bulletin"]["title"].as_str().ok_or_else(|| invalid(key))?.to_owned(),
    })
}

impl Parties {
    //读取实际连接到生成器的任务，保留候选权重。
    pub(in crate::vanilla) fn load(reader: &TableReader<'_>, gm: &MonstersAndGmCatalog, orcs: &orc_war::Rules,
        materials: &crate::vanilla::MaterialRegistry) -> Result<Self> {
        let encounter = |name: &str| reader.registry.load_merged_json(reader.vfs, &format!("{ROOT}/{name}.json"));
        let wait = |doc: &Value| doc["wait_info"]["duration"].as_str().and_then(parse_duration_hours)
            .filter(|h| *h > 0.0).ok_or_else(|| invalid(lang::tr("assets.vanilla.environmental_attack_waiting_time")));
        let mut profiles = BTreeMap::new();
        let story = gm.campaigns.iter().find(|c| c.key == "ambient_threats").ok_or_else(|| invalid("ambient_threats"))?;
        let mut tiers = Vec::new();
        for tier in TIERS {
            let doc = encounter(&format!("trash_mobs/raid_difficulty/{tier}_raids"))?;
            let edges = doc["out_edge"]["out_edges"].as_array().filter(|v| !v.is_empty()).ok_or_else(|| invalid(tier))?;
            let mut choices = Vec::new();
            for edge in edges {
                let (key, weight) = if let Some(key) = edge.as_str() { (key, 1) } else {
                    let key = edge["out_edge"].as_str().ok_or_else(|| invalid(tier))?;
                    let weight = edge["weight"].as_u64().and_then(|w| u32::try_from(w).ok())
                        .filter(|w| *w > 0).ok_or_else(|| invalid(key))?;
                    (key, weight)
                };
                let mission = story.encounter_by_edge(key).ok_or_else(|| invalid(key))?;
                choices.push(party(reader, gm, orcs, &mut profiles, key, weight, mission)?);
            }
            tiers.push(Tier { delay: wait(&doc)?, choices });
        }
        let departure = Departure::load(&encounter, "wait_to_destroy_raiding_party")?;
        let wild = super::wild::Rules::load(reader, gm, orcs, &mut profiles)?;
        let forest = super::forest::Rules::load(reader, gm, orcs, &mut profiles, materials)?;
        Ok(Self { tiers, wild, forest, profiles, departure })
    }
}
