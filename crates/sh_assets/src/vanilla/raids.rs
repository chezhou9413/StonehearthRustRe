use crate::i18n as lang;
use serde_json::Value;

use super::constants::parse_duration_hours;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

mod parties;
pub mod forest;
pub mod wild;
pub(in crate::vanilla) const ROOT: &str = "stonehearth/data/gm/campaigns/ambient_threats/arcs/trigger/ambient_threats/encounters";
pub use parties::{Departure, Parties, Party, PartyRole, Group};

const TIERS: [&str; 9] = ["very_easy", "easy", "medium", "hard", "insane", "epic_1", "epic_2", "epic_3", "epic_4"];

//两种难度的等待阶段和九档环境袭击，规则来自挂载的游戏模式与生成器。
#[derive(Debug, Clone, serde::Serialize)]
pub struct AmbientRaids {
    pub before_first: [[f32; 2]; 2],
    pub interval: [f32; 2],
    pub daily: [f32; 2],
    pub generator_modifier: f32,
    pub bands: [RaidBand; 9],
    pub progression: RaidProgression,
}

//不同难度的各档仍按军力或人口抽取，开局天数限制可用最高档。
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct RaidProgression {
    pub tier_days: [u32; 9],
    pub rest_hours: f32,
}

//普通模式按军力区间，困难模式按人口和日期的第一组或后备人口区间。
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct RaidBand {
    pub weight: u32,
    pub minimum: u32,
    pub maximum: u32,
    pub days: u32,
    pub earlier: Option<(u32, u32)>,
}

//原版只对带随机段的时间分别取整，固定时间和未调速的等待保留原精度。
pub(super) fn duration(value: &Value, modifier: f32) -> Result<[f32; 2]> {
    let invalid = || AssetError::InvalidEvent(lang::trf("assets.vanilla.waiting_time_attack_valid", &[format_args!("{value}")]));
    let raw = value.as_str().ok_or_else(invalid)?;
    let parse = |part| parse_duration_hours(part).ok_or_else(invalid);
    let Some((base, extra)) = raw.split_once('+') else { return Ok([parse(raw)? * modifier, 0.0]); };
    let hours = [parse(base)?, parse(extra)?];
    Ok(if modifier == 1.0 { hours } else { hours.map(|h| (h * modifier).round()) })
}

//解析数值或闭区间，最高军力档只规定下限。
fn limits(value: &Value) -> Result<(u32, u32)> {
    if let Some(min) = value.as_u64() { return Ok((min as u32, u32::MAX)); }
    match (value["min"].as_u64(), value["max"].as_u64()) {
        (Some(min), Some(max)) => Ok((min as u32, max as u32)),
        _ => Err(AssetError::InvalidEvent(lang::trf("assets.vanilla.threshold_attack_valid", &[format_args!("{value}")]))),
    }
}

impl AmbientRaids {
    //按生成器边名绑定编队，保留可同时入选多档的权重。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, hard: bool) -> Result<Self> {
        let mode = if hard { "hard" } else { "normal" };
        let doc = registry.load_merged_json(vfs, &format!("stonehearth/data/game_mode/{mode}/{mode}.json"))?;
        let overrides = &doc["encounter_tuning_overrides"];
        let defaults = &overrides["default"];
        let encounter = |name: &str| registry.load_merged_json(vfs, &format!("{ROOT}/{name}.json"));
        let wait = |name: &str| {
            let node = encounter(name)?;
            let info = &node["wait_info"];
            let adjusted = &defaults["wait_encounter_adjustment"][name]["delay"];
            duration(if info["game_mode_tuning"] == true && !adjusted.is_null() { adjusted } else { &info["duration"] }, 1.0)
        };
        let before_first = [wait("wait_for_day_two")?, wait("wait_to_start_raiding_parties")?];
        let generator = encounter("generate_random_raiding_party")?;
        let info = &generator["generator_info"];
        let modifier = defaults["generator_delay_modifier"].as_f64().unwrap_or(1.0) as f32;
        let delay = |generator: &Value| duration(&generator["delay"],
            if generator["game_mode_tuning"] == true { modifier } else { 1.0 });
        let interval = delay(info)?;
        let edges = info["spawn_edge"]["out_edges"].as_array()
            .ok_or_else(|| AssetError::InvalidEvent(lang::tr("assets.vanilla.environmental_attacks_have_difficulty_branch").into()))?;
        let mut bands = [RaidBand::default(); 9];
        for (i, tier) in TIERS.iter().enumerate() {
            let key = format!("{tier}_raids");
            let weight = edges.iter().find(|edge| edge["out_edge"].as_str() == Some(key.as_str()))
                .and_then(|edge| edge["weight"].as_u64())
                .ok_or_else(|| AssetError::InvalidEvent(lang::trf("assets.vanilla.lack_weight_environmental_attacks", &[format_args!("{key}")])))? as u32;
            let tests = &overrides[&key]["can_start"];
            let first = &tests["test_1"];
            let check = if hard { "citizens_check" } else { "military_strength_check" };
            let (minimum, maximum) = limits(&first[check]["value"])?;
            let days = first["days_elapsed_check"]["value"].as_u64().unwrap_or(0) as u32;
            let earlier = tests["test_2"].pointer("/citizens_check_fallback/value").map(limits).transpose()?;
            bands[i] = RaidBand { weight, minimum, maximum, days, earlier };
        }
        let daily = delay(&encounter("generate_daily_threat")?["generator_info"])?;
        let progression: RaidProgression = serde_json::from_value(generator["sh_core:raid_progression"].clone())
            .map_err(|e| AssetError::InvalidEvent(format!("袭击成长配置无效：{e}")))?;
        if progression.tier_days[0] != 0 || !progression.tier_days.is_sorted() || progression.rest_hours <= 0.0 {
            return Err(AssetError::InvalidEvent("袭击解锁日须从零递增，休整时间须大于零".into()));
        }
        Ok(Self { before_first, interval, daily, generator_modifier: modifier, bands, progression })
    }
}
