use crate::i18n as lang;
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use super::{MonstersAndGmCatalog, GmArcDef, constants::parse_duration_hours, raids::duration};
use super::goblin_tribute::{Dialog, Node, dialog, invalid, range};
use super::treasure::TableReader;
use crate::error::{AssetError, Result};

mod camps;
mod raids;
mod recruits;
pub use camps::{Camp, Fighter, Group, Role};
pub use raids::{Raid, Raids};
pub use recruits::{Recruit, Recruitment, Replacement};

//挑战顺序由战役对话和配方出口决定，存档不依赖营地的生成序号。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier { Green, Blue, Red, Purple, Warchief }

impl Tier {
    pub const COLORS: [Self; 4] = [Self::Green, Self::Blue, Self::Red, Self::Purple];

    //原包给各级任务使用相同的颜色前缀。
    pub fn key(self) -> &'static str {
        match self {
            Self::Green => "green", Self::Blue => "blue", Self::Red => "red",
            Self::Purple => "purple", Self::Warchief => "warchief",
        }
    }
}

//每级要求在场的战锣和解锁下一阶段用的来信。
#[derive(Clone, Debug, Serialize)]
pub struct Challenge {
    pub gong: String,
    pub item: crate::defs::ResourceId,
    #[serde(skip)]
    pub recipes: [Option<super::recipes::RecipeId>; 3],
    pub unlock: Option<(String, String)>,
    pub begin: Dialog,
    pub victory: Option<Dialog>,
    pub raids: Raids,
    pub repeat_weight: u32,
}

//蓝锣营地可选择缴纳实物，收取过程与哥布林酋长共用。
#[derive(Clone, Debug, Serialize)]
pub struct Tribute {
    pub initial: f64,
    pub fillers: Vec<crate::defs::ResourceId>,
    pub hours: f32,
    pub repeat: f32,
    pub successes: u8,
    pub letters: BTreeMap<String, Node>,
}

//通关后的锣和说明使用原任务规定的等待条件。
#[derive(Clone, Debug, Serialize)]
pub struct Rules {
    pub worth: u32,
    pub check_hours: f32,
    pub hard_delay_modifier: f32,
    pub delay: [f32; 2],
    pub intro: Dialog,
    pub camps: BTreeMap<Tier, Camp>,
    pub units: BTreeMap<Role, Fighter>,
    pub challenges: BTreeMap<Tier, Challenge>,
    pub tribute: Tribute,
    pub return_delay: [f32; 2],
    pub chief: Dialog,
    pub defeated: Dialog,
    pub victory_check: f32,
    pub repeat_delay: [f32; 2],
    pub titan_delay: [f32; 2],
    pub titan: Dialog,
    pub titan_sites: [([u32; 2], u32); 4],
    pub already_killed: Dialog,
    pub already_delay: f32,
    pub instructions: Dialog,
    pub gong: String,
    pub gong_check: f32,
    pub recruitment: Recruitment,
}

#[derive(Deserialize)]
struct Definition {
    campaign: String,
    arc: String,
    titan_campaign: String,
    titan_arc: String,
    default_filler: String,
    check_hours: f32,
    camps: BTreeMap<Tier, String>,
    units: BTreeMap<String, Role>,
}

//按入口取合并后的定义，缺失目标时直接指出战役节点。
fn scene<'a>(arc: &'a GmArcDef, edge: &str) -> Result<&'a Value> {
    arc.encounters.iter().find(|e| e.in_edge == edge).map(|e| &e.raw)
        .ok_or_else(|| invalid(&format!("{}.{edge}", arc.key)))
}

//时限带分钟和秒时保留小数，随机区间单独处理。
fn hours(value: &Value, key: &str) -> Result<f32> {
    value.as_str().and_then(parse_duration_hours).filter(|h| *h > 0.0).ok_or_else(|| invalid(key))
}

//锣必须有可摆放的实体，避免库存中的图标误触发下一幕。
fn gong(reader: &TableReader<'_>, check: &Value) -> Result<String> {
    let item = &check["requirements"]["item_placed_requirement"];
    let uri = item["uri"].as_str().ok_or_else(|| invalid("item_placed_requirement.uri"))?;
    if item["item"] != "exists_in_world" || !reader.resources.find(uri)
        .is_some_and(|id| reader.resources.get(id).meta.furniture.is_some()) { return Err(invalid(uri)); }
    Ok(uri.into())
}

impl Tribute {
    //索取数额和轮数直接来自蓝锣的收集任务和计数器。
    fn load(arc: &GmArcDef, reader: &TableReader<'_>, default_filler: &str) -> Result<Self> {
        let demand = &scene(arc, "blue_tier_shakedown")?["collection_quest_info"];
        let counter = &scene(arc, "shakedown_success_counter")?["counter_info"];
        let letters: BTreeMap<String, Node> = serde_json::from_value(demand["nodes"].clone())
            .map_err(|e| AssetError::Definition(lang::trf("assets.vanilla.blue_trophy_dialogue_working", &[format_args!("{e}")])))?;
        for page in ["shakedown", "collection_progress", "collection_due", "shakedown_refused", "collection_failed", "collection_success"] {
            if letters.get(page).is_none_or(|n| n.bulletin.message.is_empty()) { return Err(invalid(page)); }
        }
        //蓝锣索取脚本为未指定生物群落使用橡木。
        let mut fillers = Vec::new();
        for biome in crate::palette::BiomeKind::ALL {
            let key = format!("stonehearth:biome:{}", biome.key());
            let uri = demand["filler_material"].get(&key).map_or(Ok(default_filler), |v| v.as_str().ok_or_else(|| invalid(&key)))?;
            let id = reader.resources.find(uri).filter(|&id| reader.resources.get(id).meta.net_worth_gold > 0)
                .ok_or_else(|| invalid(uri))?;
            fillers.push(id);
        }
        Ok(Self {
            fillers,
            initial: demand["initial_tribute_value"].as_f64().filter(|n| *n > 0.0).ok_or_else(|| invalid("blue.initial_tribute_value"))?,
            hours: hours(&demand["duration"], "blue_tier_shakedown.duration")?,
            repeat: hours(&scene(arc, "wait_for_next_shakedown")?["wait_info"]["duration"], "wait_for_next_shakedown")?,
            successes: counter["times"].as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| *n > 0)
                .ok_or_else(|| invalid("shakedown_success_counter.times"))?,
            letters,
        })
    }
}

impl Rules {
    //客户端与服务端在装载核心包时一起解析全部营地、对白、兵种和战利品。
    pub(super) fn load(gm: &MonstersAndGmCatalog, reader: &TableReader<'_>, recipes: &super::RecipeCatalog,
        jobs: &super::JobCatalog) -> Result<Self> {
        let d: Definition = reader.registry.definition(reader.vfs, "sh_core:orc_war")?;
        let arc = gm.campaigns.iter().find(|c| c.key == d.campaign).and_then(|c| c.arcs.iter().find(|a| a.key == d.arc))
            .ok_or_else(|| invalid("sh_core:orc_war.arc"))?;
        let titan = gm.campaigns.iter().find(|c| c.key == d.titan_campaign).and_then(|c| c.arcs.iter().find(|a| a.key == d.titan_arc))
            .ok_or_else(|| invalid("sh_core:orc_war.titan_arc"))?;
        let need = &scene(arc, "start")?["wait_for_requirements_met_info"]["requirements"];
        if need["campaign_requirement"]["campaign_name"] != "combat" || d.check_hours <= 0.0 {
            return Err(invalid("old_khan.wait_to_start"));
        }
        let page = |key: &str| dialog(scene(arc, key)?, key);
        let wait = |key: &str| duration(&scene(arc, key)?["wait_info"]["duration"], 1.0);
        let mut units = BTreeMap::new();
        for (uri, role) in &d.units {
            let unit = Fighter::load(reader, uri)?;
            if !gm.monsters.contains_key(&unit.template) || units.insert(*role, unit).is_some() {
                return Err(invalid(uri));
            }
        }
        if !units.contains_key(&Role::Archer) { return Err(invalid("orc_war.units.archer")); }
        let mut camps = BTreeMap::new();
        let mut challenges = BTreeMap::new();
        let repeat = &scene(arc, "generate_color_tier_raids")?["generator_info"];
        let weights = repeat["spawn_edge"]["out_edges"].as_array().ok_or_else(|| invalid("generate_color_tier_raids"))?;
        for tier in Tier::COLORS.into_iter().chain([Tier::Warchief]) {
            let key = tier.key();
            let name = d.camps.get(&tier).ok_or_else(|| invalid(key))?;
            let entry = if tier == Tier::Warchief { "create_warchief_boss_camp".into() } else { format!("create_{key}_tier_camp") };
            let camp = Camp::load(reader, &scene(arc, &entry)?["create_camp_info"], name, &d.units)?;
            camps.insert(tier, camp);
            if tier == Tier::Warchief { continue; }
            let token = &scene(arc, &format!("wait_for_first_{key}_token"))?["wait_for_requirements_met_info"];
            let gong = gong(reader, token)?;
            let item = reader.resources.find(&gong).unwrap();
            let recipe_ids = std::array::from_fn(|i| recipes.recipes.iter()
                .find(|r| r.kingdom_mask & (1 << i) != 0 && r.produces.iter().any(|&(id, _)| id == item)).map(|r| r.id));
            let unlock = if tier == Tier::Green { None } else {
                let info = &scene(arc, &format!("unlock_{key}_token_recipe"))?["unlock_recipe_info"];
                let recipe = super::recipes::recipe_grant(info, key)?;
                let title = info["bulletin_title"].as_str().ok_or_else(|| invalid(key))?;
                Some((recipe, title.to_owned()))
            };
            let target = format!("check_{key}_token");
            let repeat_weight = weights.iter().find(|w| w["out_edge"] == target)
                .and_then(|w| w["weight"].as_u64()).and_then(|v| u32::try_from(v).ok())
                .filter(|v| *v > 0).ok_or_else(|| invalid(&target))?;
            challenges.insert(tier, Challenge {
                gong, item, recipes: recipe_ids, unlock, repeat_weight,
                begin: page(&format!("{key}_tier_begin_dialog"))?,
                victory: if tier == Tier::Blue { None } else { Some(page(&format!("{key}_tier_end_dialog"))?) },
                raids: Raids::load(arc, key, &d.units)?,
            });
        }
        let check = &scene(arc, "wait_for_titan_summoner_placed")?["wait_for_requirements_met_info"];
        let instructions = page("display_titan_summoner_instructions")?;
        let opening = &instructions.nodes[&instructions.start_node].bulletin;
        let second = opening.choices.values().next().and_then(|c| c.next_node.as_ref());
        if opening.choices.len() != 1 || second.is_none_or(|id| instructions.nodes[id].bulletin.choices.len() != 1) {
            return Err(invalid("display_titan_summoner_instructions"));
        }
        //四种传送营地分别使用各自战役节点的距离和半径。
        let site = |key: &str| -> Result<_> {
            let info = &scene(titan, key)?["create_camp_info"];
            let radius = info["radius"].as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(|| invalid(key))?;
            Ok((range(&info["spawn_range"], key)?, u32::from(radius)))
        };
        let hard = reader.registry.load_merged_json(reader.vfs, "stonehearth/data/game_mode/hard/hard.json")?;
        Ok(Self {
            check_hours: d.check_hours,
            hard_delay_modifier: hard["encounter_tuning_overrides"]["default"]["generator_delay_modifier"]
                .as_f64().filter(|v| *v > 0.0).ok_or_else(|| invalid("hard.generator_delay_modifier"))? as f32,
            worth: need["net_worth_requirement"]["value"].as_u64().and_then(|n| n.try_into().ok()).ok_or_else(|| invalid("net_worth"))?,
            delay: wait("delay_dialog")?, intro: page("warchief_intro_dialog")?,
            camps, challenges, units, tribute: Tribute::load(arc, reader, &d.default_filler)?,
            return_delay: wait("wait_for_warchief_return")?, chief: page("warchief_boss_dialog")?,
            defeated: page("warchief_defeat_dialog")?,
            victory_check: hours(&scene(arc, "wait_for_warchief_defeated")?["wait_for_requirements_met_info"]["recheck_delay"], "wait_for_warchief_defeated")?,
            repeat_delay: duration(&repeat["delay"], 1.0)?,
            titan_delay: wait("delay_titan_dialog")?, titan: page("titan_dialog")?,
            titan_sites: [site("spawn_camp")?, site("spawn_camp_wolves")?, site("spawn_camp_mix")?, site("spawn_camp_zilla")?],
            already_killed: page("titan_already_killed_dialog")?,
            already_delay: hours(&scene(arc, "wait_group_titan_already_killed")?["wait_info"]["duration"], "wait_group_titan_already_killed")?,
            instructions,
            gong: gong(reader, check)?, gong_check: hours(&check["recheck_delay"], "titan_summoner.recheck_delay")?,
            recruitment: Recruitment::load(arc, titan, reader, jobs)?,
        })
    }
}
