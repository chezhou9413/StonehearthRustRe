use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{CampStockpile, Dialog, LootTable, Result, TableReader, dialog, invalid, parse_duration_hours, range};
use crate::vanilla::raids::duration;

//观察器和行军脚本中指定的对象与超时，放在核心包中供扩展替换。
#[derive(Deserialize)]
pub(super) struct Settings {
    camp: String,
    chime: String,
    mountain: String,
    retry_hours: f32,
}

//编队按调校标识分类，避免根据队员名称或生成顺序辨认首领。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Rank {
    #[serde(rename = "stonehearth:monster_tuning:goblins:ogo_boss")]
    Ogo,
    #[serde(rename = "stonehearth:monster_tuning:ogres:ogos_mountain")]
    Mountain,
    #[serde(rename = "stonehearth:monster_tuning:goblins:miniboss")]
    Champion,
    #[serde(rename = "stonehearth:monster_tuning:goblins:guard")]
    Guard,
    #[serde(rename = "stonehearth:monster_tuning:goblins:marauder")]
    Marauder,
    #[serde(rename = "stonehearth:monster_tuning:goblins:wolf")]
    Wolf,
}

//每组独立抽人数，按集结点偏移和散布范围落位。
#[derive(Clone, Debug, Serialize)]
pub struct Battalion {
    pub rank: Rank,
    pub counts: [u32; 2],
    pub offset: [i32; 2],
    pub radius: i32,
    pub outfit: Option<String>,
    pub loot: LootTable,
}

//主力和报复队的来源相同，出击范围、警报和队伍组成独立。
#[derive(Clone, Debug, Serialize)]
pub struct Army {
    pub distance: [i32; 2],
    pub pillage: [i32; 2],
    pub groups: Vec<Battalion>,
    #[serde(skip)]
    pub sighting: String,
}

//终幕使用的判定、动画、台词和掉落均在挂载时读取。
#[derive(Clone, Debug, Serialize)]
pub struct Invasion {
    pub stores: [CampStockpile; 2],
    pub main: Army,
    pub revenge: Army,
    pub retry_hours: f32,
    pub extra_radius: i32,
    pub search_delay: f32,
    pub trophy: String,
    pub check_hours: f32,
    pub chime: String,
    pub chime_rig: String,
    pub chime_effect: String,
    pub sight: f32,
    pub retribution: Dialog,
    pub parley: Dialog,
    pub mourning: Dialog,
    pub dying: Dialog,
    pub donation: Dialog,
    pub gifts: LootTable,
    pub departure_seconds: [u32; 2],
    pub congratulations: Dialog,
    pub herald_hours: [f32; 2],
    pub population: usize,
}

//布局坐标允许负数，人数、持续时间和搜索半径不允许负值。
fn integer(value: &Value, key: &str) -> Result<i32> {
    value.as_i64().and_then(|n| n.try_into().ok()).ok_or_else(|| invalid(key))
}

impl Army {
    //沿用任务的来源调校，首领和山岳必须各有一名，后续事件才能唯一定位。
    fn load(reader: &TableReader<'_>, doc: &Value, main: bool) -> Result<Self> {
        let info = &doc["create_mission_info"];
        let mission = &info["mission"];
        if mission["role"] != "pillage" { return Err(invalid("pillage.role")); }
        let members = mission["members"].as_object().filter(|m| !m.is_empty()).ok_or_else(|| invalid("pillage.members"))?;
        let mut groups = Vec::new();
        for (name, group) in members {
            let rank: Rank = serde_json::from_value(group["tuning"].clone()).map_err(|_| invalid(name))?;
            let tuning = group["tuning"].as_str().ok_or_else(|| invalid(name))?;
            let def = reader.registry.load_merged_json(reader.vfs, tuning)?;
            let loot = reader.read(tuning, &def["loot_drops"])?;
            let gear = &def["equipment"];
            let outfit = gear["outfit"].as_str().or_else(|| gear["armor"][0].as_str()).map(|uri| {
                let doc = reader.registry.load_merged_json(reader.vfs, uri)?;
                crate::vanilla::items::extract_qb_path(reader.vfs, reader.registry, &doc, uri)
                    .ok_or_else(|| invalid(uri))
            }).transpose()?;
            let source = &group["from_population"];
            let at = &source["location"];
            let counts = range::<u32>(source, name)?;
            let radius = integer(&source["range"], name)?;
            if radius < 0 || counts[1] == 0 { return Err(invalid(name)); }
            groups.push(Battalion {
                rank, counts, radius, loot, outfit,
                offset: [integer(&at["x"], name)?, integer(&at["z"], name)?],
            });
        }
        for role in [Rank::Ogo, Rank::Mountain] {
            let mut candidates = groups.iter().filter(|g| g.rank == role);
            let expected = if main { Some([1, 1]) } else { None };
            if candidates.next().map(|g| g.counts) != expected || candidates.next().is_some() {
                return Err(invalid("ogo_army_raid.members"));
            }
        }
        let sighting = mission["sighted_bulletin"]["title"].as_str().ok_or_else(|| invalid("sighted_bulletin"))?;
        Ok(Self {
            distance: range(&info["spawn_range"], "spawn_range")?,
            pillage: range(&mission["pillage_radius"], "pillage_radius")?,
            groups, sighting: sighting.to_owned(),
        })
    }
}

//赠礼页用 result 表示收下，转成同一个对话处理器可以识别的出口。
fn donation(doc: &Value) -> Result<Dialog> {
    let mut nodes = doc["nodes"].clone();
    let choices = nodes.pointer_mut("/simple_message/bulletin/choices").and_then(Value::as_object_mut)
        .filter(|c| c.len() == 1).ok_or_else(|| invalid("mountains_gift.choices"))?;
    let choice = choices.values_mut().next().unwrap();
    if choice["result"] != "accept" { return Err(invalid("mountains_gift.result")); }
    *choice = serde_json::json!({"out_edge":"accept_mountain_gift"});
    dialog(&serde_json::json!({"dialog_tree_info":{"start_node":"simple_message","nodes":nodes}}), "mountains_gift")
}

impl Invasion {
    //同一批远征数据供房主、独立服务端和客户端查询。
    pub(super) fn load<'a>(reader: &TableReader<'_>, settings: &Settings, scene: impl Fn(&str) -> Result<&'a Value>) -> Result<Self> {
        let check = &scene("check_honor_token")?["wait_for_requirements_met_info"];
        let item = &check["requirements"]["item_placed_requirement"];
        let wait = &scene("wait_for_erdene")?["wait_for_requirements_met_info"];
        let gift = &scene("mountains_gift")?["donation_dialog_info"];
        let text = |v: &Value, key: &str| v.as_str().map(str::to_owned).ok_or_else(|| invalid(key));
        let hours = |v: &Value, key: &str| v.as_str().and_then(parse_duration_hours).filter(|h| *h > 0.0)
            .ok_or_else(|| invalid(key));
        let trophy = text(&item["uri"], "item_placed_requirement.uri")?;
        if item["item"] != "exists_in_world" || check["max_checks"] != 1 || settings.retry_hours <= 0.0 {
            return Err(invalid("check_honor_token"));
        }
        for uri in [&trophy, &settings.chime] {
            if !reader.resources.find(uri).is_some_and(|id| reader.resources.get(id).meta.furniture.is_some()) {
                return Err(invalid(uri));
            }
        }
        let camp = reader.registry.load_merged_json(reader.vfs, &settings.camp)?;
        let pieces = &camp["create_camp_info"]["pieces"];
        let chime = reader.registry.load_merged_json(reader.vfs, &settings.chime)?;
        let mountain = reader.registry.load_merged_json(reader.vfs, &settings.mountain)?;
        let constants = reader.registry.load_merged_json(reader.vfs, "stonehearth/data/constants.json")?;
        let encounters = &constants["constants"]["encounters"];
        let sight = mountain["components"]["sensor_list"]["sensors"]["sight"]["radius"].as_f64()
            .filter(|n| *n > 0.0).ok_or_else(|| invalid("mountain.sight"))? as f32;
        let page = |key: &str| dialog(scene(key)?, key);
        Ok(Self {
            stores: [CampStockpile::read(reader, pieces, "stockpile")?, CampStockpile::firewood(reader, pieces)?],
            main: Army::load(reader, scene("ogo_army_raid")?, true)?,
            revenge: Army::load(reader, scene("goblin_retribution_raid")?, false)?,
            retry_hours: settings.retry_hours,
            extra_radius: integer(&encounters["PILLAGE_MAX_OFFSET"], "PILLAGE_MAX_OFFSET")?,
            search_delay: hours(&encounters["DEFAULT_SEARCHER_DELAY"], "DEFAULT_SEARCHER_DELAY")?,
            trophy, check_hours: hours(&check["recheck_delay"], "check_honor_token.recheck_delay")?,
            chime: settings.chime.clone(), sight,
            chime_rig: text(&chime["components"]["render_info"]["animation_table"], "mountains_windchime.rig")?,
            chime_effect: text(&chime["components"]["effect_list"]["default"], "mountains_windchime.idle")?,
            retribution: page("goblin_retribution_dialog")?, parley: page("ogo_mountain_alive_dialog")?,
            mourning: page("ogo_dead_dialog")?, dying: page("ogo_dying_dialog")?,
            donation: donation(gift)?, gifts: reader.read("mountains_gift", &gift["loot_table"])?,
            departure_seconds: range(&scene("destroy_goblins")?["destroy_entity_info"]["random_delay"], "destroy_goblins")?,
            congratulations: page("erdenes_congratulations")?,
            herald_hours: duration(&wait["recheck_delay"], 1.0)?,
            population: wait["requirements"]["citizens_requirement"]["value"].as_u64()
                .and_then(|n| n.try_into().ok()).ok_or_else(|| invalid("wait_for_erdene"))?,
        })
    }
}
