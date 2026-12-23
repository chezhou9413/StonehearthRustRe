use crate::i18n as lang;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::constants::parse_duration_hours;
use super::treasure::{LootTable, TableReader};
use super::{MaterialRegistry, MonstersAndGmCatalog};
use crate::defs::ResourceId;
use crate::error::{AssetError, Result};
use crate::palette::BiomeKind;

mod mission;
mod scouts;
mod outpost;
mod invasion;
pub use invasion::{Invasion, Army, Rank, Battalion};
pub use mission::{CampStockpile, Mission, Motions, Orders};
pub use scouts::{Aftermath, Speech};
pub use outpost::{Outpost, Piece};

//核心包提供脚本中的抽样参数，任务时限、对白和赠礼仍来自挂载的战役。
#[derive(Deserialize)]
struct Definition {
    campaign: String,
    arc: String,
    scouts: String,
    invasion: String,
    expedition: invasion::Settings,
    orders: Orders,
    initial_value: f64,
    extortion_gold: u32,
    growth: f64,
    attempts: u8,
    max_per_draw: u16,
    exempt_materials: Vec<String>,
    exempt_categories: Vec<String>,
}

//文字保留语言键，选项按键排序，答复时使用同一顺序。
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Letter {
    #[serde(skip_serializing)]
    pub title: String,
    #[serde(skip_serializing)]
    pub dialog_title: String,
    #[serde(default, skip_serializing)]
    pub portrait: String,
    #[serde(skip_serializing)]
    pub message: Vec<String>,
    #[serde(default)]
    pub choices: BTreeMap<String, Reply>,
}

//同一项答复可以同时触发剧情事件和翻至下一页。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub next_node: Option<String>,
    pub out_edge: Option<Exit>,
}

//目前已接入战役的对话出口。
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Exit {
    RewardLoot,
    #[serde(rename = "destroy_goblin_raiding_camp_1")]
    Depart,
    WaitForHelp,
    UnlockWindchimes,
    OgoArmyRaid,
    GoblinRetributionRaid,
    MountainsGift,
    AcceptMountainGift,
    GoblinHostility,
    WaitForFirstGreenToken,
    GenerateGreenTierRaids,
    UnlockBlueTokenRecipe,
    BlueTierShakedown,
    GenerateRedTierRaids,
    UnlockPurpleTokenRecipe,
    GeneratePurpleTierRaids,
    WaitForWarchiefReturn,
    CreateWarchiefBossCamp,
    MakeOrcNpcsFriendly,
    GrantTitanSummoner,
    GrantOrcCitizen,
    GrantRecurringOrcCitizen,
    DestroySubtree,
    ScriptUninjectAiTrio,
    DoNothing,
    HealTown,
    DialogEnds,
    DestroyGenerator,
    #[serde(rename = "arc:finish")]
    Finish,
}

//同一营地在三次支付后切换到召回对话，拒绝则进入撤离对话。
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Dialog {
    pub start_node: String,
    pub nodes: BTreeMap<String, Node>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Node {
    pub bulletin: Letter,
}

//行动成员由营地任务指定，模拟端只处理已识别的兵种。
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub enum Role {
    #[serde(rename = "stonehearth:monster_tuning:goblins:worker_thief")]
    Thief,
    #[serde(rename = "stonehearth:monster_tuning:goblins:ninja_thief")]
    Ninja,
    #[serde(rename = "stonehearth:monster_tuning:goblins:marauder")]
    Marauder,
    #[serde(rename = "stonehearth:monster_tuning:goblins:guard")]
    Guard,
    #[serde(rename = "stonehearth:monster_tuning:goblins:thug")]
    Thug,
    #[serde(rename = "stonehearth:monster_tuning:goblins:wolf")]
    Wolf,
}

#[derive(Clone, Debug, Serialize)]
pub struct Raid {
    pub denied_hours: Option<[u8; 2]>,
    pub mission: Mission,
    pub units: Vec<Group>,
}

//同一任务里的护卫和窃贼分开编队，只有标明上限的组随出场次数增员。
#[derive(Clone, Debug, Serialize)]
pub struct Group {
    pub role: Role,
    pub counts: [u8; 2],
    pub offset: [i32; 2],
    pub radius: Option<u8>,
    pub scale_cap: Option<u8>,
}

//物品编号按本次加载的目录生成，联机摘要包含实际价值、补足材料和出兵表。
#[derive(Clone, Debug, Serialize)]
pub struct Rules {
    pub threshold: [u32; 2],
    pub check_hours: f32,
    pub camp_range: [u32; 2],
    pub camp_radius: u32,
    pub camp_retry: Option<[f32; 2]>,
    pub initial_value: f64,
    pub extortion_gold: u32,
    pub growth: f64,
    pub attempts: u8,
    pub max_per_draw: u16,
    pub values: Vec<u32>,
    pub fillers: Vec<ResourceId>,
    pub collect_hours: f32,
    pub next_hours: f32,
    pub successes: u8,
    pub call_hours: f32,
    pub move_hours: f32,
    pub return_hours: f32,
    pub raid_delay: [f32; 2],
    pub raid_count: u8,
    pub raids: Vec<Raid>,
    pub orders: Orders,
    pub stockpiles: Vec<CampStockpile>,
    pub cleanup_hours: [f32; 2],
    pub aftermath: Aftermath,
    pub motions: Motions,
    pub letters: BTreeMap<String, Node>,
    pub recall: Dialog,
    pub departure: Dialog,
    pub gift: LootTable,
}

//无效定义在读包时定位到对应战役节点。
pub(super) fn invalid(key: &str) -> AssetError {
    AssetError::Definition(lang::trf("assets.vanilla.battle_node_missing_invalid", &[format_args!("{key}")]))
}

//使用包含首尾的抽样范围。
pub(super) fn range<T: TryFrom<u64> + PartialOrd>(v: &Value, key: &str) -> Result<[T; 2]> {
    let read = |name: &str| v[name].as_u64().and_then(|n| T::try_from(n).ok()).ok_or_else(|| invalid(key));
    let (min, max) = (read("min")?, read("max")?);
    if min > max { return Err(invalid(key)); }
    Ok([min, max])
}

//解析实际挂入营地的各组成员与禁止出发的时段。
pub(super) fn raid(v: &Value) -> Result<Raid> {
    let denied_hours = v.pointer("/can_start/test_1/time_of_day_check/value")
        .map(|v| range(v, "time_of_day_check")).transpose()?;
    let members = v.pointer("/city_raid_info/missions/raid_stockpiles/members")
        .and_then(Value::as_object).filter(|m| !m.is_empty()).ok_or_else(|| invalid("raid_stockpiles"))?;
    let mut units = Vec::new();
    for group in members.values() {
        let role = serde_json::from_value(group["tuning"].clone())
            .map_err(|e| AssetError::Definition(lang::trf("assets.vanilla.goblin_s_taunting_team_invalid", &[format_args!("{e}")])))?;
        let spec = &group["from_population"];
        let counts = range(spec, "from_population")?;
        let coord = |key: &str| spec["location"][key].as_i64().and_then(|n| i32::try_from(n).ok())
            .ok_or_else(|| invalid("from_population.location"));
        let number = |key: &str, v: &Value| v.as_u64().and_then(|n| u8::try_from(n).ok())
            .filter(|n| *n > 0).ok_or_else(|| invalid(key));
        let radius = spec.get("range").map(|v| number("range", v)).transpose()?;
        let scale_cap = spec.get("scale_with_run").map(|v| number("encounter_cap", &v["encounter_cap"])).transpose()?;
        units.push(Group { role, counts, offset: [coord("x")?, coord("z")?], radius, scale_cap });
    }
    let mission = Mission::read(&v["city_raid_info"]["missions"]["raid_stockpiles"])?;
    Ok(Raid { denied_hours, mission, units })
}

//对白必须有可选文本，翻页只能指向同一棵对话树的节点。
pub(super) fn dialog(v: &Value, key: &str) -> Result<Dialog> {
    let mut doc = v["dialog_tree_info"].clone();
    if let Some(nodes) = doc["nodes"].as_object_mut() {
        for node in nodes.values_mut() {
            let message = &mut node["bulletin"]["message"];
            if message.is_string() { *message = Value::Array(vec![message.take()]); }
        }
    }
    let tree: Dialog = serde_json::from_value(doc)
        .map_err(|e| AssetError::Definition(lang::trf("assets.vanilla.dialogue_invalid", &[format_args!("{key}"), format_args!("{e}")])))?;
    if !tree.nodes.contains_key(&tree.start_node) { return Err(invalid(key)); }
    for node in tree.nodes.values() {
        let page = &node.bulletin;
        if page.message.is_empty() || page.choices.is_empty() || page.choices.len() > 256 ||
            page.choices.values().any(|r| r.next_node.as_ref().is_some_and(|k| !tree.nodes.contains_key(k))) {
            return Err(invalid(key));
        }
    }
    Ok(tree)
}

impl Rules {
    //按战役入口读取合并后的定义，载入时一次性编译抽样过滤表。
    pub(super) fn load(gm: &MonstersAndGmCatalog, reader: &TableReader<'_>, materials: &MaterialRegistry) -> Result<Self> {
        let d: Definition = reader.registry.definition(reader.vfs, "sh_core:goblin_tribute")?;
        let campaign = gm.campaigns.iter().find(|c| c.key == d.campaign).ok_or_else(|| invalid(&d.campaign))?;
        let arc = campaign.arcs.iter().find(|a| a.key == d.arc).ok_or_else(|| invalid(&d.arc))?;
        let scene = |key: &str| arc.encounters.iter().find(|e| e.in_edge == key)
            .map(|e| &e.raw).ok_or_else(|| invalid(key));
        let intro = &scene("start")?["wait_for_net_worth_info"];
        let camp = &scene("create_camp")?["create_camp_info"];
        let camp_retry = if camp["on_searcher_failure"]["retry"] == true {
            Some(camp["searcher_delay"].as_str().and_then(super::constants::wait_hours)
                .ok_or_else(|| invalid("create_camp.searcher_delay"))?)
        } else { None };
        let info = &scene("shakedown")?["collection_quest_info"];
        let initial_value = match info.get("initial_tribute_value") {
            Some(v) => v.as_f64().ok_or_else(|| invalid("initial_tribute_value"))?,
            None => d.initial_value,
        };
        if initial_value <= 0.0 || d.extortion_gold == 0 || d.growth <= 0.0 || d.attempts == 0 || d.max_per_draw == 0 {
            return Err(invalid("sh_core:goblin_tribute"));
        }
        let exempt = d.exempt_materials.iter().map(|s| materials.query_mask(s).ok_or_else(|| invalid(s)))
            .collect::<Result<Vec<_>>>()?;
        let values: Vec<_> = reader.resources.items.iter().map(|item| {
            let m = &item.meta;
            if !m.has_gold_value || d.exempt_categories.contains(&m.raw_category) || exempt.iter().any(|(mask, extra)|
                m.material_mask.contains_all(*mask) && extra.iter().all(|key| m.extra_tags.contains(key))) {
                0
            } else { m.net_worth_gold }
        }).collect();
        let mut fillers = Vec::new();
        for biome in BiomeKind::ALL {
            let key = format!("stonehearth:biome:{}", biome.key());
            let id = info["filler_material"][&key].as_str().and_then(|uri| reader.resources.find(uri))
                .filter(|id| values[id.0 as usize] > 0).ok_or_else(|| invalid(&format!("filler_material.{key}")))?;
            fillers.push(id);
        }
        let letters: BTreeMap<String, Node> = serde_json::from_value(info["nodes"].clone())
            .map_err(|e| AssetError::Definition(lang::trf("assets.vanilla.letter_corblin_king_invalid", &[format_args!("{e}")])))?;
        for page in ["shakedown", "collection_progress", "collection_due", "shakedown_refused", "collection_failed", "collection_success"] {
            if letters.get(page).is_none_or(|n| n.bulletin.message.is_empty()) { return Err(invalid(page)); }
        }
        let hours = |v: &Value, key: &str| v.as_str().and_then(parse_duration_hours)
            .filter(|t| *t > 0.0).ok_or_else(|| invalid(key));
        let wait = |key: &str| hours(&scene(key)?["wait_info"]["duration"], key);
        let count = |v: &Value, key: &str| v.as_u64().and_then(|n| u8::try_from(n).ok())
            .filter(|n| *n > 0).ok_or_else(|| invalid(key));
        let generator = &scene("spawn_city_raids")?["generator_info"];
        let raids = arc.encounters.iter().filter(|e| e.in_edge == "city_raid")
            .map(|e| raid(&e.raw)).collect::<Result<Vec<_>>>()?;
        if !raids.iter().any(|r| r.denied_hours.is_none() && !r.mission.require_free_stockpile_space) {
            return Err(invalid("city_raid"));
        }
        let raid_delay = super::raids::duration(&generator["delay"], 1.0)?;
        let cleanup_hours = super::raids::duration(&scene("wait_to_destroy_city_raid")?["wait_info"]["duration"], 1.0)?;
        let mut stockpiles = d.orders.stores(reader, &camp["pieces"])?;
        stockpiles.push(CampStockpile::firewood(reader, &camp["pieces"])?);
        let aftermath = Aftermath::load(reader, gm, campaign, &d, scene("boss_death_dialog")?)?;
        Ok(Self {
            orders: d.orders, stockpiles, cleanup_hours, aftermath, motions: Motions::load(reader)?,
            threshold: range(&intro["threshold"], "threshold")?,
            check_hours: hours(&intro["interval"], "interval")?,
            camp_range: range(&camp["spawn_range"], "create_camp.spawn_range")?,
            camp_radius: u32::from(count(&camp["radius"], "create_camp.radius")?), camp_retry,
            initial_value, extortion_gold: d.extortion_gold, growth: d.growth,
            attempts: d.attempts, max_per_draw: d.max_per_draw, values, fillers,
            collect_hours: hours(&info["duration"], "shakedown.duration")?,
            next_hours: wait("wait_for_next_shakedown")?,
            successes: count(&scene("shakedown_success_counter")?["counter_info"]["times"], "counter_info.times")?,
            call_hours: wait("wait_for_ogo_call")?, move_hours: wait("wait_to_move_on")?,
            return_hours: wait("wait_for_next_camp")?, raid_delay,
            raid_count: count(&generator["max_spawns"], "generator_info.max_spawns")?, raids, letters,
            recall: dialog(scene("ogo_calls_dialog")?, "ogo_calls_dialog")?,
            departure: dialog(scene("moving_on_dialog")?, "moving_on_dialog")?,
            gift: reader.read("reward_loot", &scene("reward_loot")?["donation_info"]["loot_table"])?,
        })
    }
}
