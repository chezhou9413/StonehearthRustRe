use crate::i18n as lang;
use std::collections::BTreeMap;

use glam::IVec3;
use serde::Serialize;
use serde_json::Value;

use crate::defs::ResourceId;
use crate::error::{AssetError, Result};
use crate::i18n::resolve_text;
use super::constants::{parse_duration_hours, wait_hours};
use super::goblin_tribute::{Dialog, Exit, dialog};
use super::items::extract_qb_path;
use super::treasure::TableReader;

//三位旅人的角色定义分别指定外观、速度、社交需求与队形。
#[derive(Debug, Clone, Serialize)]
pub struct Traveler {
    #[serde(skip)]
    pub name: String,
    pub model: String,
    pub scale: f32,
    pub speed: f32,
    pub offset: IVec3,
    pub destination: IVec3,
    pub social_max: u16,
    pub initial: [u32; 2],
    pub gestures: [f32; 2],
}

//有固定态度的话题始终保留，其他话题可以随交流改变。
#[derive(Debug, Clone, Serialize)]
pub struct Subject {
    pub uri: String,
    pub item: Option<ResourceId>,
    #[serde(skip)]
    pub name: String,
    #[serde(skip)]
    pub art: String,
    pub sentiment: Option<i8>,
    pub unvarying: bool,
}

//来访、赠礼、逗留和告别的条件随核心包及模组补丁一起编译。
#[derive(Debug, Clone, Serialize)]
pub struct Rules {
    pub tier: u8,
    pub generator: super::visits::Generator,
    pub distance: [i32; 2],
    pub radius: i32,
    pub stop: f32,
    pub friends: [Traveler; 3],
    pub gift: ResourceId,
    pub gift_offset: IVec3,
    pub farewell: f32,
    pub duration: f32,
    pub greetings: f32,
    pub dialogs: [Dialog; 4],
    pub speakers: BTreeMap<String, usize>,
    pub subjects: Vec<Subject>,
    pub pulse: [f32; 2],
    pub loss: f32,
}

//报错时指出缺失的剧情字段。
fn invalid(key: &str) -> AssetError {
    AssetError::Definition(lang::trf("assets.vanilla.hestya_s_visitor_definition_invalid", &[format_args!("{key}")]))
}

//从已合并的原始字段读取计时，避免在模拟中解释时间字符串。
fn hours(v: &Value) -> Result<f32> {
    v.as_str().and_then(parse_duration_hours).filter(|&h| h > 0.0).ok_or_else(|| invalid("duration"))
}

//场景位置使用体素坐标，没有升降时只给平面偏移。
fn position(v: &Value) -> Result<IVec3> {
    let axis = |k: &str| v[k].as_i64().and_then(|n| i32::try_from(n).ok()).ok_or_else(|| invalid(k));
    Ok(IVec3::new(axis("x")?, if v.get("y").is_some() { axis("y")? } else { 0 }, axis("z")?))
}

//读取每个旅人的动画长度，避免不同骨架在说话时被同一定时器截断。
fn traveler(reader: &TableReader<'_>, role: &str, population: &Value, camp: &Value, target: &Value) -> Result<Traveler> {
    let uri = population["roles"][role]["male"]["uri"][0].as_str().ok_or_else(|| invalid(role))?;
    let doc = reader.registry.load_merged_json(reader.vfs, uri)?;
    let c = &doc["components"];
    let render = &c["render_info"];
    let name = doc["entity_data"]["stonehearth:catalog"]["display_name"].as_str().ok_or_else(|| invalid(uri))?;
    let model = extract_qb_path(reader.vfs, reader.registry, &doc, uri).ok_or_else(|| invalid(uri))?;
    let rig = render["animation_table"].as_str().and_then(|p| p.rsplit('/').next()?.strip_suffix(".json"))
        .ok_or_else(|| invalid("animation_table"))?;
    let clip = |name: &str| super::jobs::animation_seconds(reader.vfs, reader.registry,
        &format!("stonehearth/data/rigs/entities/humans/animations/{rig}/{name}.json"));
    let attributes = &c["stonehearth:attributes"];
    let initial = &c["stonehearth:expendable_resources"]["resources"]["social_satisfaction"]["initial_value"];
    let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| invalid(uri));
    let social_max = u16::try_from(number(&attributes["max_social_satisfaction"]["value"])?).map_err(|_| invalid(uri))?;
    let initial = [number(&initial["min"])?, number(&initial["max"])?];
    if initial[0] > initial[1] || initial[1] > u32::from(social_max) { return Err(invalid(uri)); }
    Ok(Traveler {
        name: resolve_text(name), model, social_max, initial,
        speed: attributes["speed"]["value"].as_f64().ok_or_else(|| invalid("speed"))? as f32,
        scale: render["scale"].as_f64().ok_or_else(|| invalid("scale"))? as f32,
        offset: position(&camp["citizens"][role]["from_population"]["location"])?,
        destination: position(&target["targets"][format!("spawn_hestia_entities.citizens.{role}")]["location"])?,
        gestures: [clip("idle_breathe")?, clip("emote_reservation")?],
    })
}

//特性给出的物品直接沿用物品编号，访客、怪物与地貌话题保留自己的图像。
fn topics(reader: &TableReader<'_>, uri: &str) -> Result<Vec<Subject>> {
    let doc = reader.registry.load_merged_json(reader.vfs, uri)?;
    let overrides = doc["subject_overrides"].as_array().filter(|v| !v.is_empty()).ok_or_else(|| invalid(uri))?;
    let mut topics = Vec::new();
    for row in overrides.iter().filter(|r| r["permanent"] == true) {
        let key = row["subject"].as_str().ok_or_else(|| invalid("subject"))?;
        let item = reader.resources.find(key);
        let (name, art) = if let Some(id) = item {
            let def = reader.resources.get(id);
            (def.display_name.clone(), def.icon_path.as_ref().unwrap_or(&def.qb_path).clone())
        } else {
            let entity = reader.registry.load_merged_json(reader.vfs, key)?;
            let catalog = &entity["entity_data"]["stonehearth:catalog"];
            let name = catalog["display_name"].as_str().ok_or_else(|| invalid(key))?;
            let art = super::items::extract_icon(reader.vfs, reader.registry, &entity, key)
                .or_else(|| extract_qb_path(reader.vfs, reader.registry, &entity, key)).ok_or_else(|| invalid(key))?;
            (resolve_text(name), art)
        };
        topics.push(Subject {
            uri: key.into(), item, name, art,
            sentiment: row["sentiment"].as_i64().map(|v| v.signum() as i8),
            unvarying: row["unvarying"] == true,
        });
    }
    if topics.is_empty() || topics.len() > u16::MAX as usize { return Err(invalid("subject_overrides")); }
    Ok(topics)
}

impl Rules {
    //选项按语言键排列，加载时检查翻页和对话出口。
    pub(super) fn load(reader: &TableReader<'_>) -> Result<Self> {
        let read = |path: &str| reader.registry.load_merged_json(reader.vfs, path);
        let scene = |name: &str| read(&format!("stonehearth/data/gm/campaigns/hestia/arcs/trigger/hestia/encounters/{name}.json"));
        let roles = ["dylan", "emma", "lily"];
        let mut speakers = BTreeMap::new();
        let mut tree = |name: &str| -> Result<Dialog> {
            let tree = dialog(&scene(name)?, name)?;
            for node in tree.nodes.values() {
                let portrait = &node.bulletin.portrait;
                let actor = roles.iter().position(|role| portrait.ends_with(&format!("/hestia_{role}.png")))
                    .ok_or_else(|| invalid(portrait))?;
                speakers.insert(portrait.clone(), actor);
                for reply in node.bulletin.choices.values() {
                    if !matches!((&reply.next_node, reply.out_edge),
                        (Some(_), None) | (None, Some(Exit::DestroySubtree | Exit::ScriptUninjectAiTrio |
                            Exit::DoNothing | Exit::HealTown | Exit::DialogEnds | Exit::DestroyGenerator))) {
                        return Err(invalid(name));
                    }
                }
            }
            Ok(tree)
        };
        let tier = scene("wait_for_tier")?["wait_for_requirements_met_info"]["requirements"]["city_tier"]["value"]
            .as_u64().and_then(|v| u8::try_from(v).ok()).ok_or_else(|| invalid("city_tier"))?;
        let generator = super::visits::Generator::read(&scene("generator_for_chance")?, "hestia", &["spawn_hestia_entities"])?;
        let population = read("stonehearth/services/server/population/data/hestia_population.json")?;
        let camp = &scene("spawn_hestia_entities")?["create_camp_info"];
        let target = &scene("script_find_location_give_component")?["script_info"]["data"]["target_data"];
        let tribe = scene("script_add_trait")?;
        let subjects = topics(reader, tribe["script_info"]["data"]["trait"].as_str().ok_or_else(|| invalid("trait"))?)?;
        let member = |key| traveler(reader, key, &population, camp, target);
        let extent = |v: &Value| v.as_u64().and_then(|n| i32::try_from(n).ok()).ok_or_else(|| invalid("spawn_range"));
        let distance = [extent(&camp["spawn_range"]["min"])?, extent(&camp["spawn_range"]["max"])?];
        if distance[1] < distance[0] { return Err(invalid("spawn_range")); }
        let gift = &scene("spawn_hestia_weapon")?["create_camp_info"]["pieces"]["maul_lantern"]["info"]["entities"]["campfire"];
        let id = gift["uri"].as_str().and_then(|s| reader.resources.find(s)).ok_or_else(|| invalid("maul_lantern"))?;
        let buff = scene("script_inject_ai_trio")?;
        let greetings = read(buff["script_info"]["data"]["buff"].as_str().ok_or_else(|| invalid("buff"))?)?;
        let lonely = &read("stonehearth:buffs:lonely_increase")?["script_info"];
        let pulse = lonely["pulse"].as_str().and_then(wait_hours).ok_or_else(|| invalid("pulse"))?;
        let loss = lonely["value_change"].as_f64().ok_or_else(|| invalid("value_change"))? as f32 / 100.0;
        Ok(Self {
            tier, generator, distance, radius: extent(&camp["radius"])?,
            stop: target["stop_distance"].as_f64().ok_or_else(|| invalid("stop_distance"))? as f32,
            friends: [member(roles[0])?, member(roles[1])?, member(roles[2])?],
            gift: id, gift_offset: position(&gift["location"])?,
            farewell: hours(&scene("wait_for_duration_stickaround")?["wait_info"]["duration"])?,
            duration: hours(&scene("wait_for_duration")?["wait_info"]["duration"])?,
            greetings: hours(&greetings["duration"])?,
            dialogs: [tree("dialog_greetings")?, tree("dialog_continues")?, tree("dialog_stickaround")?, tree("dialog_ends")?],
            speakers, subjects, pulse, loss,
        })
    }
}
