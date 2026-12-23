use crate::i18n as lang;
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Result;
use crate::vanilla::{MonstersAndGmCatalog, crypt, orc_war, treasure::TableReader};
use crate::vanilla::constants::parse_duration_hours;
use crate::vanilla::goblin_tribute::{CampStockpile, Piece, Raid, invalid, raid, range};
use super::{Group, parties::{Profile, group}};

//每日威胁与普通袭击独立计时，事件标识用于存档和活动数量检查。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Kind { Thieves, Wolves, Chest, Raiders, Golem, Crypt, Scouts, Alligators, Pack(u16) }

impl Kind {
    //游戏中的据点和发现警报共用名称。
    pub fn label(self) -> &'static str {
        match self {
            Self::Thieves => lang::tr("assets.vanilla.coblin_thieves_camp"), Self::Wolves => lang::tr("assets.vanilla.wolves"),
            Self::Chest => lang::tr("assets.vanilla.treasure_box_zombies"), Self::Raiders => lang::tr("assets.vanilla.goblin_looting_camp"),
            Self::Golem => lang::tr("assets.vanilla.swimming_stones"), Self::Crypt => lang::tr("assets.vanilla.tomb_dead_wilderness"),
            Self::Scouts => lang::tr("assets.vanilla.doghead_scout_camp"), Self::Alligators => lang::tr("assets.vanilla.giant_lizards"),
            Self::Pack(_) => lang::tr("assets.vanilla.wild_herds"),
        }
    }
}

//先按城镇发展抽取普通、高级或空事件，再抽具体遭遇。
#[derive(Clone, Debug, Serialize)]
pub struct Rules {
    pub days: u32,
    pub military: u32,
    pub worth: u32,
    pub weights: [u32; 3],
    #[serde(serialize_with = "serialize_sites")]
    pub sites: BTreeMap<Kind, Site>,
    pub golem: Wander,
}

//兽群标识包含编号，联机摘要按键序写入完整的标识和据点，避免用复合值作 JSON 键。
fn serialize_sites<S: serde::Serializer>(sites: &BTreeMap<Kind, Site>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    serializer.collect_seq(sites)
}

//只有营地使用火塘和堆场，野外兽群按活动半径驻守。
#[derive(Clone, Debug, Serialize)]
pub struct Site {
    pub advanced: bool,
    pub weight: u32,
    pub active_limit: u32,
    pub biome: Option<(String, bool)>,
    pub excluded_kingdom: Option<String>,
    pub delay: [f32; 2],
    pub at_clock: bool,
    pub distance: [u32; 2],
    pub radius: u32,
    pub groups: Vec<Group>,
    pub fire: Option<Piece>,
    pub supplies: Vec<([i32; 2], crate::defs::ResourceId)>,
    pub stock: Option<CampStockpile>,
    pub raids: Option<Sorties>,
    pub alert: Option<String>,
}

//夜间忍者先等待指定时刻，其他队伍随生成器出发。
#[derive(Clone, Debug, Serialize)]
pub struct Sorties {
    pub interval: [f32; 2],
    pub game_mode_tuning: bool,
    pub missions: Vec<(Option<[f32; 2]>, Raid)>,
    pub cleanup: f32,
}

//游荡石魔在八个巡游点之间移动，阵亡时在倒下处生成小石魔。
#[derive(Clone, Debug, Serialize)]
pub struct Wander {
    pub interval: [f32; 2],
    pub radius: [i32; 2],
    pub lifetime: f32,
    pub departure: [u32; 2],
    pub children: Group,
}

//日常威胁的等待包含按分钟计的间隔，不按整小时取整。
pub(super) fn hours(v: &Value) -> Result<[f32; 2]> {
    let time = v.as_str().ok_or_else(|| invalid(lang::tr("assets.vanilla.time_frame_field_events")))?;
    let (base, extra) = time.split_once('+').unwrap_or((time, "0h"));
    let parse = |s| parse_duration_hours(s).ok_or_else(|| invalid(time));
    Ok([parse(base)?, parse(extra)?])
}

//从事件入口读取相同出口下的所有变体。
struct Scenes<'a>(&'a crate::vanilla::GmArcDef);

impl Scenes<'_> {
    //通过入口名查找，营地名称和文件名中允许包含空格。
    fn node(&self, key: &str) -> Result<&Value> {
        self.0.encounters.iter().find(|e| e.in_edge == key).map(|e| &e.raw).ok_or_else(|| invalid(key))
    }

    //窃贼和劫掠者有各自的袭扰池，只有带等待节点的队伍才在夜间出发。
    fn sorties(&self, key: &str) -> Result<Sorties> {
        let info = &self.node(key)?["generator_info"];
        let edge = info["spawn_edge"].as_str().ok_or_else(|| invalid(key))?;
        let mut missions = Vec::new();
        let mut cleanup = None;
        for e in self.0.encounters.iter().filter(|e| e.in_edge == edge) {
            let (at, doc) = if e.raw["encounter_type"] == "wait_for_time_of_day" {
                (Some(crypt::clock(&e.raw)?), self.node(e.raw["out_edge"].as_str().ok_or_else(|| invalid(edge))?)?)
            } else { (None, &e.raw) };
            let end = self.node(doc["out_edge"].as_str().ok_or_else(|| invalid(edge))?)?;
            cleanup = Some(hours(&end["wait_info"]["duration"])?[0]);
            missions.push((at, raid(doc)?));
        }
        Ok(Sorties { interval: hours(&info["delay"])?, game_mode_tuning: info["game_mode_tuning"] == true,
            missions, cleanup: cleanup.ok_or_else(|| invalid(edge))? })
    }
}

//火塘使用实际碰撞范围，周围原木以可搬运的物品落地。
fn camp_parts(reader: &TableReader<'_>, layout: &Value, site: &mut Site) -> Result<()> {
    let path = layout["info"].as_str().ok_or_else(|| invalid(lang::tr("assets.vanilla.camp_fire")))?;
    let piece = reader.registry.load_merged_json(reader.vfs, path)?;
    let entities = &piece["entities"];
    let fire = Piece::read(reader, layout, &entities["campfire"])?;
    for v in entities.as_object().ok_or_else(|| invalid(path))?.values().filter(|v| v["lootable"] == true) {
        let offset = super::parties::position(&v["location"], path)?;
        let item = v["uri"].as_str().and_then(|key| reader.resources.find(key)).ok_or_else(|| invalid(path))?;
        site.supplies.push(([fire.offset[0] + offset[0], fire.offset[1] + offset[1]], item));
    }
    site.fire = Some(fire);
    Ok(())
}

impl Rules {
    //保留两层抽签和空事件，未达到门槛的分支不占权重。
    pub(super) fn load(reader: &TableReader<'_>, gm: &MonstersAndGmCatalog, orcs: &orc_war::Rules,
        profiles: &mut BTreeMap<String, Profile>) -> Result<Self> {
        let scenes = Scenes(gm.campaigns.iter().find(|c| c.key == "ambient_threats")
            .and_then(|c| c.arcs.iter().find(|a| a.key == "ambient_threats")).ok_or_else(|| invalid("ambient_threats"))?);
        let daily = scenes.node("randomize_daily_threat")?;
        let advanced = scenes.node("randomize_advanced_threats")?;
        let root = &scenes.node("generate_daily_threat")?["generator_info"]["spawn_edge"];
        let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| invalid(lang::tr("assets.vanilla.field_incident_conditions")));
        let weight = |name: &str| {
            let link = root["out_edges"].as_array().and_then(|v| v.iter().find(|e| e["out_edge"] == name))
                .ok_or_else(|| invalid(name))?;
            number(&link["weight"])
        };
        let mut sites = BTreeMap::new();
        for branch in [daily, advanced] {
            for edge in branch["out_edge"]["out_edges"].as_array().ok_or_else(|| invalid(lang::tr("assets.vanilla.field_event_exit")))? {
                let key = edge["out_edge"].as_str().ok_or_else(|| invalid(lang::tr("assets.vanilla.field_task_name")))?;
                let kind = match key {
                    "goblin_thief_camp" => Kind::Thieves, "pack_of_wolves" => Kind::Wolves,
                    "zombie_chest_camp" => Kind::Chest, "goblin_raider_camp" => Kind::Raiders,
                    "wandering_golem" => Kind::Golem, "necromancer_crypt" => Kind::Crypt,
                    "kobold_scout_camp" => Kind::Scouts, "pack_of_alligators" => Kind::Alligators,
                    _ if key.starts_with("pack_of_") => Kind::Pack(u16::try_from(sites.len()).map_err(|_| invalid(key))?),
                    _ => return Err(invalid(key)),
                };
                let entry = scenes.node(key)?;
                let tests = &entry["can_start"]["test_1"];
                let biome = &tests["biome_check"];
                let excluded_kingdom = tests.as_object().into_iter().flat_map(|t| t.values())
                    .find(|v| v["item"] == "kingdom" && v["type"] == "deny_if")
                    .and_then(|v| v["value"].as_str()).map(str::to_owned);
                let at_clock = entry["encounter_type"] == "wait_for_time_of_day";
                let delay = if at_clock { crypt::clock(entry)? }
                    else if entry["encounter_type"] == "wait" { hours(&entry["wait_info"]["duration"])? }
                    else { [0.0; 2] };
                let doc = if at_clock || entry["encounter_type"] == "wait" {
                    scenes.node(entry["out_edge"].as_str().ok_or_else(|| invalid(key))?)?
                } else { entry };
                let (info, data) = if let Some(camp) = doc.get("create_camp_info") {
                    (camp, camp)
                } else {
                    let mission = &doc["create_mission_info"];
                    (mission, &mission["mission"])
                };
                let mut site = Site {
                    advanced: branch["in_edge"] == "randomize_advanced_threats", weight: number(&edge["weight"])?,
                    active_limit: number(&tests["number_active_check"]["value"])?,
                    biome: biome["value"].as_str().map(|id| (id.to_owned(), biome["type"] == "deny_if_not")),
                    excluded_kingdom,
                    delay, at_clock, distance: range(&info["spawn_range"], key)?,
                    radius: info.get("radius").map(number).transpose()?.unwrap_or(0),
                    fire: None, stock: None, supplies: Vec::new(), groups: Vec::new(), raids: None,
                    alert: data["combat_bulletin"]["title"].as_str().map(str::to_owned),
                };
                if kind != Kind::Crypt {
                    let members = data.get("citizens").or_else(|| data.get("members")).and_then(Value::as_object);
                    for member in data.get("boss").into_iter().chain(members.into_iter().flat_map(|m| m.values())) {
                        site.groups.push(group(reader, gm, orcs, profiles, member, [0, 0])?);
                    }
                    if site.groups.is_empty() { return Err(invalid(key)); }
                    site.groups.sort_by_key(|g| g.radius);
                }
                let pieces = &data["pieces"];
                match kind {
                    Kind::Scouts => camp_parts(reader, &pieces["kobold_camp_structures"], &mut site)?,
                    Kind::Thieves | Kind::Raiders => {
                        camp_parts(reader, &pieces["campfire"], &mut site)?;
                        site.stock = Some(CampStockpile::read(reader, pieces, "stockpile")?);
                        site.raids = Some(scenes.sorties(if kind == Kind::Thieves { "spawn_thieves" } else { "spawn_raiders" })?);
                    }
                    _ => {}
                }
                sites.insert(kind, site);
            }
        }
        let wander = &scenes.node("golem_raid")?["create_mission_info"]["mission"];
        let child = &scenes.node("spawn_stonelings")?["create_mission_info"]["mission"]["members"]["golems"];
        let golem = Wander {
            interval: hours(&wander["walk_interval"])?,
            radius: range(&wander["wander_radius"], "wander_radius")?,
            lifetime: hours(&scenes.node("wait_for_three_days")?["wait_info"]["duration"])?[0],
            departure: range(&scenes.node("destroy_golem")?["destroy_entity_info"]["random_delay"], "destroy_golem")?,
            children: group(reader, gm, orcs, profiles, child, [0, 0])?,
        };
        Ok(Self {
            days: number(&daily["can_start"]["test_1"]["days_elapsed_check"]["value"])?,
            military: number(&daily["can_start"]["test_2"]["military_strength_check"]["value"])?,
            worth: number(&advanced["can_start"]["test_1"]["net_worth_check"]["value"])?,
            weights: [weight("randomize_daily_threat")?, weight("randomize_advanced_threats")?, weight("none")?],
            sites, golem,
        })
    }
}
