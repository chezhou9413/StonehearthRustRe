use crate::i18n as lang;
use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use serde_json::Value;

use super::{AssetError, Result, TableReader};
use crate::vanilla::items::extract_qb_path;

//庆典嘉宾按人口表角色选定模型，保持各自的原始比例。
#[derive(Debug, Clone, Serialize)]
pub struct Guest {
    pub model: String,
    pub scale: f32,
    #[serde(skip)]
    pub rig: String,
    #[serde(skip)]
    pub actions: [usize; 2],
    pub emotes: Vec<usize>,
    pub walk: Option<usize>,
}

//骨骼动作与声音使用同一效果，避免来宾外观和动画错配。
#[derive(Debug, Clone)]
pub struct GuestAction {
    pub effect: String,
    pub clip: String,
    pub animation: crate::rig::RigAnimation,
    pub speed: f32,
    pub confetti: bool,
}

//多个王国和路线可共用同一效果，模型切换点取效果中的 switch 事件。
#[derive(Debug, Clone, Serialize)]
pub struct UpgradeEffect {
    pub uri: String,
    pub seconds: f32,
}

//普通晋升和泰坦胜利共用集会、烟花及散场逻辑。
#[derive(Debug, Clone, Serialize)]
pub struct Celebration {
    pub thought: Option<String>,
    pub center: Option<String>,
    pub guests: Vec<usize>,
    pub subjects: Vec<crate::defs::ResourceId>,
    pub town_subject: bool,
    pub duration_hours: [f32; 2],
    pub fireworks: bool,
    pub effect: Option<usize>,
}

//城镇发展和泰坦决战都按分支原先登记的顺序选取效果。
#[derive(Debug, Clone, Serialize)]
pub struct Celebrations {
    pub effects: Vec<UpgradeEffect>,
    pub guests: Vec<Guest>,
    #[serde(skip)]
    pub actions: Vec<GuestAction>,
    pub victory: Celebration,
    pub festivals: BTreeMap<String, Celebration>,
}

//同一角色常在多个城镇阶段到访，载入时只解析一次人口表和模型。
#[derive(Default)]
pub(super) struct Guests<'a> {
    default_gender: &'a str,
    emotes: &'a [String],
    populations: HashMap<String, Value>,
    people: HashMap<String, usize>,
    guests: Vec<Guest>,
    actions: Vec<GuestAction>,
    effects: Vec<UpgradeEffect>,
}

impl<'a> Guests<'a> {
    //三王国共享合并后的派系人口表和默认性别。
    pub(super) fn new(default_gender: &'a str, emotes: &'a [String]) -> Self {
        Self { default_gender, emotes, ..Self::default() }
    }

    //人口表未登记指定性别时，沿用同一角色的默认性别。
    fn guest(&mut self, entry: &Value, reader: &TableReader<'_>) -> Result<usize> {
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.pageant_definition_invalid", &[format_args!("{entry}")]));
        let faction = entry["faction"].as_str().ok_or_else(invalid)?;
        let role = entry["role"].as_str().ok_or_else(invalid)?;
        let gender = entry["gender"].as_str().ok_or_else(invalid)?;
        if !self.populations.contains_key(faction) {
            let uri = if faction.contains(':') { faction.into() } else { format!("stonehearth:kingdoms:{faction}") };
            self.populations.insert(faction.into(), reader.registry.load_merged_json(reader.vfs, &uri)?);
        }
        let choices = &self.populations[faction]["roles"][role];
        let gender = if choices.get(gender).is_some() { gender } else { self.default_gender };
        let uri = choices[gender]["uri"][0].as_str().ok_or_else(|| AssetError::Definition(
            lang::trf("assets.vanilla.guest_celebration_rolls_uri_missing", &[format_args!("{faction}"), format_args!("{role}"), format_args!("{gender}")])))?;
        if let Some(&index) = self.people.get(uri) { return Ok(index); }
        let doc = reader.registry.load_merged_json(reader.vfs, uri)?;
        let model = extract_qb_path(reader.vfs, reader.registry, &doc, uri).ok_or_else(invalid)?;
        let scale = doc["components"]["render_info"]["scale"].as_f64().unwrap_or(0.1) as f32;
        let table = doc["components"]["render_info"]["animation_table"].as_str().ok_or_else(invalid)?;
        let resolved = reader.registry.resolve_uri(table, "")?;
        let rig = reader.registry.entity_json_path_in(reader.vfs, &resolved).into_owned();
        //骨架可以共用其他物种的动画，同时保留自己的效果和音效。
        let skeleton = reader.registry.load_merged_json(reader.vfs, &rig)?;
        let root = |key: &str| reader.registry.resolve_uri(skeleton[key].as_str().ok_or_else(invalid)?, "");
        let effects = root("effects_root")?;
        let clips = root("animation_root")?;
        let name = rig.rsplit('/').next().and_then(|s| s.strip_suffix(".json")).ok_or_else(invalid)?;
        //同名男女动作可能使用不同的动画文件，效果和剪辑都相同时才共享。
        let mut resolve = |action: &str| -> Result<usize> {
            let effect = format!("{effects}/{action}.json");
            let doc = reader.registry.load_merged_json(reader.vfs, &effect)?;
            let track = &doc["tracks"]["animation"];
            let file = track["animation"].as_str().ok_or_else(invalid)?;
            let clip = reader.registry.resolve_uri(&format!("{clips}/{file}"), "")?;
            if let Some(i) = self.actions.iter().position(|a| a.effect == effect && a.clip == clip) { return Ok(i); }
            let animation = crate::rig::load_animation(reader.vfs, reader.registry, action, &clip)?;
            let speed = track["speed"].as_f64().unwrap_or(1.0) as f32;
            if !speed.is_finite() || speed <= 0.0 || animation.frame_count == 0 {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.guest_action_frame_speed_invalid", &[format_args!("{effect}")])));
            }
            let id = self.actions.len();
            self.actions.push(GuestAction { effect, clip, animation, speed, confetti: action == "emote_confetti" });
            Ok(id)
        };
        let actions = [resolve(entry["idle"].as_str().unwrap_or("emote_reservation"))?, resolve("run")?];
        let (emotes, walk) = match name {
            "male" | "female" => (
                self.emotes.iter().map(|s| resolve(s)).collect::<Result<Vec<_>>>()?,
                Some(resolve("walk")?),
            ),
            "goblin" => (vec![resolve("emote_applaud")?], None),
            "rabbit_biped" => (vec![resolve("emote_applaud_upward")?], None),
            _ => (vec![resolve("emote_cute")?], None),
        };
        let index = self.guests.len();
        self.guests.push(Guest { model, scale, rig, actions, emotes, walk });
        self.people.insert(uri.into(), index);
        Ok(index)
    }

    //用实际效果的切换时点替换地标，音效和粒子也使用同一编号。
    fn effect(&mut self, uri: &str, reader: &TableReader<'_>) -> Result<usize> {
        if let Some(index) = self.effects.iter().position(|e| e.uri == uri) { return Ok(index); }
        let doc = reader.registry.load_merged_json(reader.vfs, uri)?;
        let switch = doc["tracks"].as_object().and_then(|tracks| tracks.values()
            .find(|t| t["type"] == "trigger_effect" && t["info"]["event"] == "switch"))
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.function_celebration_synchronising_folder", &[format_args!("{uri}")])))?;
        let index = self.effects.len();
        self.effects.push(UpgradeEffect { uri: uri.into(), seconds: crate::rig::effect_start_seconds(switch) });
        Ok(index)
    }

    //泰坦庆典没有设施替换，集结后直接进入庆祝。
    pub(super) fn read(&mut self, reader: &TableReader<'_>, info: &Value) -> Result<Celebration> {
        let raw = &info["celebration_duration"];
        let duration_hours = raw.as_str().and_then(crate::vanilla::constants::wait_hours)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.celebration_lasts_reason", &[format_args!("{raw}")])))?;
        let guests = info["npcs"].as_array().into_iter().flatten()
            .map(|entry| self.guest(entry, reader)).collect::<Result<Vec<_>>>()?;
        let effect = info["facility_upgrade_effect"].as_str().map(|uri| self.effect(uri, reader)).transpose()?;
        let topics = info["conversation_subjects"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let town_subject = topics.clone().any(|uri| uri == "stonehearth:subjects:town_status");
        let subjects = topics.filter_map(|uri| reader.resources.find(uri)).collect();
        Ok(Celebration { guests, effect, duration_hours, subjects, town_subject, fireworks: info["has_fireworks"] == true,
            thought: info["thought"].as_str().map(str::to_owned),
            center: info["old_facility_uri"].as_str().map(str::to_owned) })
    }

    //战役共同使用的嘉宾和效果全部解析后无需保留原始人口表。
    pub(super) fn finish(mut self, reader: &TableReader<'_>, victory: Celebration) -> Result<Celebrations> {
        let mut festivals = BTreeMap::new();
        for package in reader.registry.summaries() {
            let Some(path) = &package.celebration_defs else { continue };
            let entries: BTreeMap<String, Value> = reader.registry.definition(reader.vfs, path)?;
            for (name, data) in entries {
                let key = format!("{}:{name}", package.namespace);
                festivals.insert(key, self.read(reader, &data)?);
            }
        }
        Ok(Celebrations { effects: self.effects, guests: self.guests, actions: self.actions, victory, festivals })
    }
}
