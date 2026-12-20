use crate::i18n as lang;
use serde::Serialize;
use serde_json::Value;

use crate::error::{AssetError, Result};
use super::MonstersAndGmCatalog;
use super::constants::parse_duration_hours;
use super::goblin_tribute::{Piece, range};
use super::treasure::{LootTable, TableReader};

const ROOT: &str = "stonehearth/data/gm/campaigns/ambient_threats/arcs/trigger/ambient_threats/encounters";

//营地布局中保留构件序号，供受击事件、清场和战利品定位。
#[derive(Clone, Debug, Serialize)]
pub struct CryptPart {
    pub piece: Piece,
    pub loot: Option<LootTable>,
    pub candle: bool,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub enum Role { Skeleton, Zombie, Necromancer }

//夜袭和受击援军来自不同任务。同种生物在不同任务中可以使用不同模板。
#[derive(Clone, Debug, Serialize)]
pub struct Group {
    pub role: Role,
    pub template: String,
    pub count: [u32; 2],
    pub offset: [i32; 2],
    pub radius: i32,
    pub leash: f32,
}

//墓穴只在大墓室有效时派出夜袭队，黎明清场只作用于该队。
#[derive(Clone, Debug, Serialize)]
pub struct CryptRules {
    pub radius: u32,
    pub distance: [u32; 2],
    pub parts: Vec<CryptPart>,
    pub core: usize,
    pub first: [f32; 2],
    pub interval: [f32; 2],
    pub dawn: f32,
    pub departure: [u32; 2],
    pub candles: [u32; 2],
    pub nightly: Vec<Group>,
    pub guards: Vec<Group>,
}

//报错时保留原事件字段名，方便查找覆盖它的内容包。
fn invalid(key: &str) -> AssetError {
    AssetError::InvalidEvent(lang::trf("assets.vanilla.tomb_dead_invalid_definition", &[format_args!("{key}")]))
}

//夜袭时刻与随机延迟分别读取，忍者的延迟同时包含小时和分钟。
pub(super) fn clock(doc: &Value) -> Result<[f32; 2]> {
    let time = doc["wait_for_time_of_day_info"]["time"].as_str().ok_or_else(|| invalid("time"))?;
    let (base, delay) = time.split_once('+').unwrap_or((time, "0h"));
    let (h, m) = base.split_once(':').ok_or_else(|| invalid(time))?;
    let n = |s: &str, max| s.parse::<u32>().ok().filter(|&x| x < max).map(|v| v as f32).ok_or_else(|| invalid(time));
    let spread = if let Some((hours, minutes)) = delay.strip_suffix('m').and_then(|s| s.split_once('h')) {
        n(hours, 24)? + n(minutes, 60)? / 60.0
    } else {
        parse_duration_hours(delay).ok_or_else(|| invalid(time))?
    };
    Ok([n(h, 24)? + n(m, 60)? / 60.0, spread])
}

//袭击任务的偏移和每组成员的位置都相对于同一营地中心。
fn groups(gm: &MonstersAndGmCatalog, doc: &Value) -> Result<Vec<Group>> {
    let mission = &doc["city_raid_info"]["missions"]["spawn_enemies"];
    let offset = &mission["offset"];
    let members = mission["members"].as_object().filter(|v| !v.is_empty()).ok_or_else(|| invalid("members"))?;
    let int = |v: &Value| v.as_i64().and_then(|i| i32::try_from(i).ok()).ok_or_else(|| invalid("location"));
    members.values().map(|member| {
        let from = &member["from_population"];
        let role = match from["role"].as_str() {
            Some("skeleton") => Role::Skeleton,
            Some("zombie") => Role::Zombie,
            Some("necromancer") => Role::Necromancer,
            _ => return Err(invalid("from_population.role")),
        };
        let template = member["tuning"].as_str().and_then(|s| s.strip_prefix("stonehearth:monster_tuning:"))
            .ok_or_else(|| invalid("tuning"))?.replace(':', "/");
        if !gm.monsters.contains_key(&template) { return Err(invalid(&template)); }
        let axis = |name: &str| -> Result<i32> { Ok(int(&offset[name])? + int(&from["location"][name])?) };
        let radius = from.get("range").map(int).transpose()?.unwrap_or(0);
        let leash = member["combat_leash_range"].as_f64().filter(|v| *v > 0.0).ok_or_else(|| invalid("combat_leash_range"))?;
        if radius < 0 { return Err(invalid("from_population.range")); }
        Ok(Group { role, template, count: range(from, "from_population")?, offset: [axis("x")?, axis("z")?],
            radius, leash: leash as f32 })
    }).collect()
}

impl CryptRules {
    //从营地创建、首次受击、夜袭生成器和清晨销毁事件编译一次。
    pub(super) fn load(reader: &TableReader<'_>, gm: &MonstersAndGmCatalog) -> Result<Self> {
        let read = |name: &str| reader.registry.load_merged_json(reader.vfs, &format!("{ROOT}/{name}.json"));
        let camp = read("create_necromancer_crypt")?;
        let info = &camp["create_camp_info"];
        let source = read("wait_for_crypt_attacked")?;
        let core_name = source["wait_for_event_info"]["source"].as_str().ok_or_else(|| invalid("source"))?;
        let generator = read("generate_nightly_undead")?;
        let clockwork = &generator["generator_info"];
        if clockwork["source_entity"] != core_name || read("wait_for_crypt_destroyed")?["wait_for_event_info"]["source"] != core_name {
            return Err(invalid("source_entity"));
        }
        let cleared = read("necromancer_crypt_destroyed")?;
        let destroy = &cleared["destroy_entity_info"];
        let candles = destroy["target_entities"].as_array().ok_or_else(|| invalid("target_entities"))?;
        let mut parts = Vec::new();
        let mut core = None;
        let prefix = info["ctx_entity_registration_path"].as_str().ok_or_else(|| invalid("ctx_entity_registration_path"))?;
        for (group, layout) in info["pieces"].as_object().ok_or_else(|| invalid("pieces"))? {
            let file = layout["info"].as_str().ok_or_else(|| invalid(group))?;
            let doc = reader.registry.load_merged_json(reader.vfs, file)?;
            for (name, entity) in doc["entities"].as_object().ok_or_else(|| invalid(file))? {
                let key = format!("{prefix}.entities.{group}.{name}");
                if key == core_name { core = Some(parts.len()); }
                let candle = candles.iter().any(|c| c == &key);
                let piece = Piece::read_part(reader, layout, entity, !candle)?;
                let loot = entity.get("loot_drops").map(|t| reader.read(&key, t)).transpose()?;
                parts.push(CryptPart { piece, loot, candle });
            }
        }
        let interval = super::raids::duration(&clockwork["delay"], 1.0)?;
        if interval[0] <= 0.0 { return Err(invalid("generator_info.delay")); }
        Ok(Self {
            radius: info["radius"].as_u64().and_then(|x| u32::try_from(x).ok()).ok_or_else(|| invalid("radius"))?,
            distance: range(&info["spawn_range"], "spawn_range")?,
            parts, core: core.ok_or_else(|| invalid(core_name))?,
            first: clock(&read("wait_to_spawn_nightly_undead")?)?, interval,
            dawn: clock(&read("wait_for_dawn")?)?[0],
            departure: range(&read("destroy_undead")?["destroy_entity_info"]["random_delay"], "destroy_undead")?,
            candles: range(&destroy["random_delay"], "necromancer_crypt_destroyed")?,
            nightly: groups(gm, &read("spawn_nightly_undead")?)?,
            guards: groups(gm, &read("spawn_necromancer_undead")?)?,
        })
    }
}
