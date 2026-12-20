use crate::i18n::{self as lang, ExpectText as _};
use std::collections::HashMap;
use serde::Serialize;
use super::{AssetError, Result, Sources, Species, TableReader, Value, parse_duration_hours};
use crate::vanilla::raids::duration;

//从动物人口表的角色解析到已有的物种目录。
#[derive(Debug, Clone, Copy, Serialize)]
pub enum Migrant {
    Trappable(Species),
    Boar,
    DuckDuck,
    Ostrich,
}

//生成器先抽当天是否出没，再按分支权重选择迁徙或袭田。
#[derive(Debug, Clone, Serialize)]
pub struct HuntCampaign {
    pub kingdom: String,
    pub first: [[f32; 2]; 2],
    pub daily: [[f32; 2]; 2],
    pub chance: f32,
    pub migrations: Vec<Migration>,
}

//任务标识与遭遇图一致，分支重排不改变在场兽群的身份。
#[derive(Debug, Clone, Serialize)]
pub struct Migration {
    pub key: String,
    pub cumulative_weight: u32,
    pub biome: Option<u8>,
    pub active_limit: usize,
    pub wait: [f32; 2],
    pub species: Migrant,
    pub raid: bool,
    pub distance: [i32; 2],
    pub members: [u32; 2],
    pub spread: i32,
    pub owner_only: bool,
    pub alert: bool,
    pub title: String,
    pub notice_hours: f32,
    pub lifetime_hours: f32,
}

//狩猎分支的数字都来自任务定义，缺项时标明对应节点。
fn invalid(key: &str) -> AssetError {
    AssetError::InvalidEvent(lang::trf("assets.vanilla.hunting_invalid", &[format_args!("{key}")]))
}

//按原顺序汇总权重，零权重分支不参与抽签。
fn weighted(node: &Value) -> Result<Vec<(&str, u32)>> {
    let mut total = 0u32;
    let mut edges = Vec::new();
    for entry in node["out_edges"].as_array().ok_or_else(|| invalid("out_edges"))? {
        let edge = entry["out_edge"].as_str().ok_or_else(|| invalid("out_edge"))?;
        let weight = entry["weight"].as_u64().and_then(|v| u32::try_from(v).ok()).ok_or_else(|| invalid(edge))?;
        total = total.checked_add(weight).ok_or_else(|| invalid(edge))?;
        edges.push((edge, weight));
    }
    if total == 0 { return Err(invalid(lang::tr("assets.vanilla.total_branch_weights"))); }
    Ok(edges)
}

impl HuntCampaign {
    //沿入口、等待、生成和清理节点编译。索引使用 in_edge，允许文件名与任务名不同。
    pub(super) fn load(reader: &TableReader<'_>, src: &Sources, wild: &[(Species, &str, &Value)]) -> Result<Self> {
        let load = |uri: &str| reader.registry.load_merged_json(reader.vfs, uri);
        let root = load("northern_alliance/data/gm/campaigns/hunting/animal_campaign.json")?;
        let kingdom = root["can_start"]["test_1"]["kingdom_check"]["value"].as_str()
            .ok_or_else(|| invalid("kingdom_check"))?.to_owned();
        let arc = load(root["arcs"]["trigger"]["migratory_animals"].as_str()
            .ok_or_else(|| invalid("migratory_animals"))?)?;
        let mut nodes = HashMap::new();
        for path in arc["encounters"].as_object().ok_or_else(|| invalid("encounters"))?.values() {
            let doc = load(path.as_str().ok_or_else(|| invalid(lang::tr("assets.vanilla.path_encounter")))?)?;
            let key = doc["in_edge"].as_str().ok_or_else(|| invalid("in_edge"))?.to_owned();
            if nodes.insert(key, doc).is_some() { return Err(invalid(lang::tr("assets.vanilla.repeated"))); }
        }
        let node = |key: &str| nodes.get(key).ok_or_else(|| invalid(key));
        let start = &node("start")?["wait_info"];
        let generator = &node("generate_daily_hunt")?["generator_info"];
        let mut first = [[0.0; 2]; 2];
        let mut daily = [[0.0; 2]; 2];
        for (i, mode) in ["normal", "hard"].into_iter().enumerate() {
            let doc = load(&format!("stonehearth/data/game_mode/{mode}/{mode}.json"))?;
            let tuning = &doc["encounter_tuning_overrides"]["default"];
            let delay = &tuning["wait_encounter_adjustment"]["wait_for_day_two"]["delay"];
            let tuned = start["game_mode_tuning"] == true && !delay.is_null();
            first[i] = duration(if tuned { delay } else { &start["duration"] }, 1.0)?;
            let multiplier = if generator["game_mode_tuning"] == true {
                tuning["generator_delay_modifier"].as_f64().unwrap_or(1.0) as f32
            } else { 1.0 };
            daily[i] = duration(&generator["delay"], multiplier)?;
            if first[i][0] <= 0.0 || daily[i][0] <= 0.0 { return Err(invalid(lang::tr("assets.vanilla.generator_length"))); }
        }
        let outcomes = weighted(&generator["spawn_edge"])?;
        let active = outcomes.iter().filter(|(key, _)| *key == "randomize_daily_hunt").map(|e| e.1).sum::<u32>();
        let chance = active as f32 / outcomes.iter().map(|e| e.1).sum::<u32>() as f32;
        let population = load("stonehearth/services/server/population/data/animal_population.json")?;
        let mut migrations = Vec::new();
        let mut cumulative_weight = 0;
        for (edge, weight) in weighted(&node("randomize_daily_hunt")?["out_edge"])? {
            if weight == 0 { continue; }
            cumulative_weight += weight;
            let check = node(edge)?;
            let key = check["out_edge"].as_str().ok_or_else(|| invalid(edge))?;
            let mission = node(key)?;
            let cleanup = node(mission["out_edge"].as_str().ok_or_else(|| invalid(key))?)?;
            let info = &mission["create_mission_info"];
            let task = &info["mission"];
            let members = task["members"].as_object().filter(|m| m.len() == 1).ok_or_else(|| invalid(key))?;
            let group = &members.values().next().expect_text("assets.vanilla.single_herd_verified")["from_population"];
            let role = group["role"].as_str().ok_or_else(|| invalid(key))?;
            let uri = population["roles"][role]["male"]["uri"][0].as_str().ok_or_else(|| invalid(role))?;
            let species = if let Some(&(kind, ..)) = wild.iter().find(|(_, name, _)| *name == uri) {
                Migrant::Trappable(kind)
            } else if uri == src.boar { Migrant::Boar }
            else if uri == src.duckduck { Migrant::DuckDuck }
            else if uri == src.ostrich { Migrant::Ostrich }
            else { return Err(invalid(uri)); };
            let tests = &check["can_start"]["test_1"];
            let biome = tests.get("biome_check").map(|b| {
                let name = b["value"].as_str().ok_or_else(|| invalid(edge))?;
                reader.resources.biomes.iter().find(|b| b.id == name).map(|b| b.kind.slot)
                    .ok_or_else(|| invalid(name))
            }).transpose()?;
            let number = |v: &Value| v.as_u64().and_then(|n| i32::try_from(n).ok()).ok_or_else(|| invalid(key));
            let hours = |v: &Value| v.as_str().and_then(parse_duration_hours).filter(|v| v.is_finite() && *v > 0.0)
                .ok_or_else(|| invalid(key));
            let range = &info["spawn_range"];
            let distance = [number(&range["min"])?, number(&range["max"])?];
            let members = [number(&group["min"])? as u32, number(&group["max"])? as u32];
            if distance[0] >= distance[1] || members[0] == 0 || members[0] > members[1] { return Err(invalid(key)); }
            let bulletin = &task["sighted_bulletin"];
            migrations.push(Migration {
                key: key.to_owned(), cumulative_weight, biome, species, distance, members,
                active_limit: number(&tests["number_active_check"]["value"])? as usize,
                wait: duration(&check["wait_info"]["duration"], 1.0)?,
                raid: match task["role"].as_str() {
                    Some("raid_crops") => true,
                    Some("spawn_enemies") => false,
                    _ => return Err(invalid(key)),
                },
                spread: number(&group["range"])?,
                owner_only: task["only_notify_owner"] == true,
                alert: bulletin["type"] != "info",
                title: bulletin["title"].as_str().ok_or_else(|| invalid(key))?.to_owned(),
                notice_hours: hours(&bulletin["active_duration"])?,
                lifetime_hours: hours(&cleanup["wait_info"]["duration"])?,
            });
        }
        Ok(Self { kingdom, first, daily, chance, migrations })
    }

    //延迟出场和读档共用任务标识。
    pub fn mission(&self, key: &str) -> &Migration {
        self.migrations.iter().find(|m| m.key == key)
            .unwrap_or_else(|| panic!("{}", lang::trf("assets.vanilla.unable_find_hunting_tasks_archive", &[format_args!("{key}")])))
    }

    //按乘积高位抽取一条任务，保留先抽签再检查地形与农田的顺序。
    pub fn choose(&self, roll: u32) -> &Migration {
        let total = self.migrations.last().expect_text("assets.vanilla.least_one_effective_migration_route").cumulative_weight;
        let n = ((u64::from(roll) * u64::from(total)) >> 32) as u32;
        &self.migrations[self.migrations.partition_point(|m| m.cumulative_weight <= n)]
    }
}
