use crate::i18n as lang;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::defs::ResourceId;
use crate::error::{AssetError, Result};
use crate::vanilla::goblin_tribute::{Node, invalid, range};
use crate::vanilla::treasure::{LootTable, TableReader};
use crate::vanilla::{MaterialRegistry, MonstersAndGmCatalog, constants::parse_duration_hours, crypt, orc_war};
use super::{Departure, Party, parties::{Profile, party}, wild::hours};

//脚本中的抽取比例由核心包提供，其他门槛、计时和奖励取自遭遇节点。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    encounters: String,
    tribute_fraction: [f64; 2],
    gold_variation: [f64; 2],
}

//每次资源检查只需统计已编译的物品编号。
#[derive(Clone, Debug, Serialize)]
pub struct Rules {
    pub morning: [f32; 2],
    pub first: [f32; 2],
    pub interval: f32,
    pub game_mode_tuning: bool,
    pub threshold: [u32; 2],
    pub resources: Vec<ResourceId>,
    pub fraction: [f64; 2],
    pub variation: [f64; 2],
    pub revenge: f32,
    pub letters: BTreeMap<String, Node>,
    pub gift_choice: String,
    pub gift_timeout: f32,
    pub gift: LootTable,
    pub wait: [f32; 2],
    pub wrath: Party,
    pub departure: Departure,
}

//要求材料标签全部匹配，木制家具和武器不能充当木料。
fn matching(reader: &TableReader<'_>, materials: &MaterialRegistry, info: &Value) -> Result<Vec<ResourceId>> {
    let tags = info["materials"].as_array().ok_or_else(|| invalid("log_check.materials"))?
        .iter().map(Value::as_str).collect::<Option<Vec<_>>>().ok_or_else(|| invalid("log_check.materials"))?;
    let expr = tags.join(" ");
    let (mask, extra) = materials.query_mask(&expr).ok_or_else(|| invalid("log_check.materials"))?;
    let ids: Vec<_> = reader.resources.items.iter().filter(|item| {
        item.meta.material_mask.contains_all(mask) && extra.iter().all(|id| item.meta.extra_tags.contains(id))
    }).map(|item| item.id).collect();
    if ids.is_empty() { return Err(invalid(lang::tr("assets.vanilla.log_check_deliverable_raw_materials"))); }
    Ok(ids)
}

impl Rules {
    //打开警告、交付、拒绝、赠礼和出兵节点，发信时无需再读取脚本和文件。
    pub(super) fn load(reader: &TableReader<'_>, gm: &MonstersAndGmCatalog, orcs: &orc_war::Rules,
        profiles: &mut BTreeMap<String, Profile>, materials: &MaterialRegistry) -> Result<Self> {
        let src: Source = reader.registry.definition(reader.vfs, "sh_core:forest_tribute")?;
        for [low, high] in [src.tribute_fraction, src.gold_variation] {
            if !(0.0 <= low && low <= high && high <= 1.0) { return Err(invalid("sh_core:forest_tribute")); }
        }
        if src.tribute_fraction[0] == 0.0 { return Err(invalid("forest_tribute.tribute_fraction")); }
        let read = |key: &str| reader.registry.load_merged_json(reader.vfs, &format!("{}/{key}.json", src.encounters));
        let time = |value: &Value, key: &str| value.as_str().and_then(parse_duration_hours)
            .filter(|t| *t > 0.0).ok_or_else(|| invalid(key));
        let morning = crypt::clock(&read("wait_for_8_am_encounter")?)?;
        let first = hours(&read("wait_to_start_resource_check")?["wait_info"]["duration"])?;
        let generator = &read("resource_check_encounter")?["generator_info"];
        let interval = time(&generator["delay"], "resource_check_encounter")?;
        let game_mode_tuning = generator["game_mode_tuning"] == true;
        let check = &read("log_check")?["item_threshold_info"];
        if check["check"] != "greater_than" { return Err(invalid("log_check.check")); }
        let threshold = range(&check["threshold"], "log_check.threshold")?;
        let resources = matching(reader, materials, check)?;

        let demand = &read("ent_warning")?["collection_quest_info"];
        let nodes = &demand["nodes"];
        let revenge = nodes["revenge"]["tribute_percentage"].as_f64()
            .filter(|n| (0.0..=1.0).contains(n)).ok_or_else(|| invalid("ent_warning.revenge"))? as f32;
        let reward = &read("ent_donation_dialog")?["donation_dialog_info"];
        let gift = reader.read("ent_donation_dialog", &reward["loot_table"])?;
        let gift_timeout = time(&reward["expiration_timeout"], "ent_donation_dialog.expiration_timeout")?;
        let mut thanks = reward["nodes"]["simple_message"].clone();
        let choices = thanks["bulletin"].as_object_mut().and_then(|b| b.remove("choices"))
            .ok_or_else(|| invalid("ent_donation_dialog.choices"))?;
        let gift_choice = choices.as_object().and_then(|map| map.iter().find(|(_, c)| c["result"] == "accept"))
            .map(|(key, _)| key.clone()).ok_or_else(|| invalid("ent_donation_dialog.choices"))?;
        let mut letters = BTreeMap::new();
        for name in ["introduction", "collection_due", "collection_failed", "collection_success", "revenge", "simple_message"] {
            let raw = if name == "simple_message" { &thanks } else { &nodes[name] };
            let page: Node = serde_json::from_value(raw.clone())
                .map_err(|e| AssetError::Definition(lang::trf("assets.vanilla.letter_tree_genie_invalid", &[format_args!("{name}"), format_args!("{e}")])))?;
            if page.bulletin.message.is_empty() { return Err(invalid(name)); }
            letters.insert(name.to_owned(), page);
        }
        let wait = hours(&read("wait_to_start_ent_wrath")?["wait_info"]["duration"])?;
        let mission = read("ent_wrath")?;
        let wrath = party(reader, gm, orcs, profiles, "ent_wrath", 1, &mission)?;
        let departure = Departure::load(&read, mission["out_edge"].as_str().ok_or_else(|| invalid("ent_wrath"))?)?;
        Ok(Self { morning, first, interval, game_mode_tuning, threshold, resources, fraction: src.tribute_fraction,
            variation: src.gold_variation, revenge, letters, gift_choice, gift_timeout, gift, wait, wrath, departure })
    }
}
