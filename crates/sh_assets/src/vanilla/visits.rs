use crate::i18n as lang;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AssetError, Result};
use super::constants::{parse_duration_hours, wait_hours};
use super::treasure::TableReader;

//每个来访生成器按事件名称绑定出口，权重为零可单独关闭某个角色。
#[derive(Debug, Clone, Serialize)]
pub struct Generator {
    pub delay: [f32; 2],
    total: u32,
    cumulative: Vec<u32>,
}

impl Generator {
    //把等待区间和选项权重编译进联机定义，空事件占余下的票数。
    pub(super) fn read(scene: &Value, campaign: &str, actors: &[&str]) -> Result<Self> {
        let invalid = |field: &str| AssetError::Definition(lang::trf("assets.vanilla.visiting_generator_invalid", &[format_args!("{campaign}"), format_args!("{field}")]));
        let info = &scene["generator_info"];
        let delay = info["delay"].as_str().and_then(wait_hours).ok_or_else(|| invalid("delay"))?;
        let edge = &info["spawn_edge"];
        if edge["type"] != "trigger_one" { return Err(invalid("spawn_edge.type")); }
        let mut cumulative = vec![0u32; actors.len()];
        let mut total = 0u32;
        for item in edge["out_edges"].as_array().ok_or_else(|| invalid("out_edges"))? {
            let name = item["out_edge"].as_str().ok_or_else(|| invalid("out_edge"))?;
            let weight = item["weight"].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| invalid(name))?;
            total = total.checked_add(weight).ok_or_else(|| invalid(lang::tr("assets.vanilla.total_weightings")))?;
            if name == "do_nothing" { continue; }
            let index = actors.iter().position(|&key| key == name).ok_or_else(|| invalid(name))?;
            cumulative[index] += weight;
        }
        if total == 0 { return Err(invalid(lang::tr("assets.vanilla.total_weightings"))); }
        for i in 1..cumulative.len() { cumulative[i] += cumulative[i - 1]; }
        Ok(Self { delay, total, cumulative })
    }

    //同一个随机数只决定一条分支，空事件不产生访客。
    pub fn choose(&self, random: u32) -> Option<usize> {
        let ticket = random % self.total;
        self.cumulative.iter().position(|&end| ticket < end)
    }
}

//两只访客猫的脚本参数由本体定义提供。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Cats {
    pub spawn_range: [u16; 2],
    pub jacko_days: u16,
    pub koda_days: u16,
    pub koda_conversations: usize,
}

//城堡位置、援救期限和追兵规模来自龙王战役各自的节点。
#[derive(Debug, Clone, Serialize)]
pub struct Visits {
    pub cats: Cats,
    pub cat_generator: Generator,
    pub dragon_generator: Generator,
    pub dragon_tier: u8,
    pub castle_distance: [u32; 2],
    pub castle_radius: i32,
    pub siege_hours: f32,
    pub enemy_counts: [[u32; 2]; 3],
    pub fade_seconds: [u32; 2],
}

impl Visits {
    //按核心模组和玩家补丁合并后的节点读取，不在模拟步骤里解释剧情文件。
    pub(super) fn load(reader: &TableReader<'_>) -> Result<Self> {
        let node = |campaign: &str, name: &str| reader.registry.load_merged_json(reader.vfs,
            &format!("stonehearth/data/gm/campaigns/{campaign}/arcs/trigger/{campaign}/encounters/{name}.json"));
        let dragon = |name: &str| node("dragonborn_king", name);
        let invalid = |field: &str| AssetError::Definition(lang::trf("assets.vanilla.dragon_king_s_battle_invalid", &[format_args!("{field}")]));
        let range = |row: &Value, field: &str| -> Result<[u32; 2]> {
            let get = |key: &str| row[key].as_u64().and_then(|v| u16::try_from(v).ok())
                .map(u32::from).ok_or_else(|| invalid(field));
            let bounds = [get("min")?, get("max")?];
            if bounds[1] < bounds[0] { return Err(invalid(field)); }
            Ok(bounds)
        };
        let cats: Cats = reader.registry.definition(reader.vfs, "sh_core:visiting_cats")?;
        if cats.spawn_range[0] > cats.spawn_range[1] || cats.jacko_days == 0 || cats.koda_days == 0 || cats.koda_conversations == 0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.sh_core_visiting_cats_invalid").into()));
        }
        let cat_generator = Generator::read(&node("kitties", "kitty_generator")?, "kitties", &["spawn_jacko", "spawn_koda"])?;
        let dragon_generator = Generator::read(&dragon("generator_for_chance")?, "dragonborn_king", &["spawn_friendly_entities"])?;
        let dragon_tier = dragon("wait_for_tier_2")?["wait_for_requirements_met_info"]["requirements"]["city_tier"]["value"]
            .as_u64().and_then(|v| u8::try_from(v).ok()).ok_or_else(|| invalid("city_tier"))?;
        let siege_hours = dragon("wait_for_duration")?["wait_info"]["duration"].as_str()
            .and_then(parse_duration_hours).filter(|n| n.is_finite() && *n > 0.0).ok_or_else(|| invalid("wait_for_duration"))?;
        let site = &dragon("spawn_friendly_entities")?["create_camp_info"];
        let castle_distance = range(&site["spawn_range"], "spawn_range")?;
        let castle_radius = site["radius"].as_u64().and_then(|v| u16::try_from(v).ok())
            .map(i32::from).ok_or_else(|| invalid("spawn_friendly_entities.radius"))?;
        let enemies = &dragon("spawn_enemy_entities")?["create_mission_info"]["mission"]["members"];
        let group = |name: &str| range(&enemies[name]["from_population"], name);
        let enemy_counts = [group("wolf_skeleton")?, group("skeletons")?, group("skeleton_giant")?];
        let fade_seconds = range(&dragon("destroy_egg")?["destroy_entity_info"]["random_delay"], "destroy_egg.random_delay")?;
        Ok(Self { cats, cat_generator, dragon_generator, dragon_tier, castle_distance, castle_radius, siege_hours, enemy_counts, fade_seconds })
    }
}
