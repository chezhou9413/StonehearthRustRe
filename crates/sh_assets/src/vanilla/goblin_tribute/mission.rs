use crate::i18n as lang;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{invalid, ResourceId, Result, TableReader};
use crate::error::AssetError;
use crate::rig::RigAnimation;

//动作时长参与联机校验，画面和模拟使用同一次加载时解析的帧速。
#[derive(Clone, Debug, Serialize)]
pub struct Motions {
    #[serde(skip)]
    pub walk: RigAnimation,
    #[serde(skip)]
    pub idle: RigAnimation,
    #[serde(skip)]
    pub pickup: RigAnimation,
    #[serde(skip)]
    pub putdown: RigAnimation,
    #[serde(skip)]
    pub work: RigAnimation,
    durations: [f32; 3],
}

impl Motions {
    //从哥布林效果的动画轨道选片段，工作速度与行走速度分别读取。
    pub(super) fn load(reader: &TableReader<'_>) -> Result<Self> {
        let root = "stonehearth/data/rigs/entities/monster/goblins/goblin";
        let load = |name: &str| -> Result<RigAnimation> {
            let path = format!("{root}/effects/{name}.json");
            let doc = reader.registry.load_merged_json(reader.vfs, &path)?;
            let track = &doc["tracks"]["animation"];
            let file = track["animation"].as_str().ok_or_else(|| invalid(&path))?;
            let mut clip = crate::rig::load_animation(reader.vfs, reader.registry, name, &format!("{root}/animations/{file}"))?;
            clip.fps *= track["speed"].as_f64().unwrap_or(1.0) as f32;
            if clip.frame_count == 0 || !clip.fps.is_finite() || clip.fps <= 0.0 { return Err(invalid(&path)); }
            Ok(clip)
        };
        let pickup = load("carry_pickup")?;
        let putdown = load("carry_putdown")?;
        let work = load("work")?;
        let durations = [pickup.duration_sec(), putdown.duration_sec(), work.duration_sec()];
        if durations.contains(&0.0) { return Err(invalid(lang::tr("assets.vanilla.coblin_s_play_work_animation"))); }
        Ok(Self { walk: load("carry_walk")?, idle: load("carry_idle")?, pickup, putdown, work, durations })
    }
}

//任务生成器控制波次，成员各自抽取离开的时刻。
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Mission {
    pub raid_timeout_minutes: u32,
    pub raid_timeout_variance_minutes: u32,
    #[serde(default)]
    pub require_free_stockpile_space: bool,
    #[serde(default)]
    pub only_notify_owner: bool,
    #[serde(skip_serializing)]
    pub sighted_bulletin: Sighting,
}

//发现小队才显示警报，标题和说明保留原包语言键。
#[derive(Clone, Debug, Deserialize)]
pub struct Sighting {
    pub title: String,
    pub message: String,
}

impl Mission {
    //只接入具有实际收兵时限的堆场任务。
    pub(super) fn read(value: &Value) -> Result<Self> {
        let mission: Self = serde_json::from_value(value.clone())
            .map_err(|e| AssetError::Definition(lang::trf("assets.vanilla.s_time_frame_alarm_raid", &[format_args!("{e}")])))?;
        if mission.raid_timeout_minutes == 0 { return Err(invalid("raid_timeout_minutes")); }
        Ok(mission)
    }
}

//行动脚本中的等待和破坏次数由核心包指定。
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Orders {
    stockpiles: Vec<String>,
    pub theft_thought: String,
    pub rally_radius: u8,
    pub rally_hours: f32,
    pub retry_minutes: [u32; 2],
    pub smash_actions: u8,
    pub sight_radius: f32,
    pub intercept_radius: f32,
    pub depart_range: [u8; 2],
}

//物资位置相对营地中心，堆场空位可用于接收赃物。
#[derive(Clone, Copy, Debug, Serialize)]
pub struct CampStockpile {
    pub is_stockpile: bool,
    pub lootable: bool,
    pub offset: [i32; 2],
    pub size: [u8; 2],
    pub initial: Option<ResourceId>,
    pub filled: [u8; 2],
}

impl Orders {
    //读取营地布局引用的堆场部件，尺寸和预置原木均允许随资源包调整。
    pub(super) fn stores(&self, reader: &TableReader<'_>, pieces: &Value) -> Result<Vec<CampStockpile>> {
        if self.rally_radius == 0 || self.rally_hours <= 0.0 || self.smash_actions == 0 || self.sight_radius <= 0.0
            || self.intercept_radius <= 0.0 || self.retry_minutes[0] == 0 || self.retry_minutes[0] > self.retry_minutes[1]
            || self.depart_range[0] == 0 || self.depart_range[0] > self.depart_range[1] || self.stockpiles.is_empty()
            || self.theft_thought.is_empty() {
            return Err(invalid("sh_core:goblin_tribute.orders"));
        }
        self.stockpiles.iter().map(|name| CampStockpile::read(reader, pieces, name)).collect()
    }
}

impl CampStockpile {
    //部件在平面上使用 x、y，实物相对部件的位置使用 x、z。
    pub(in crate::vanilla) fn loose(reader: &TableReader<'_>, part: &Value, entity: &Value) -> Result<Self> {
        let uri = entity["uri"].as_str().ok_or_else(|| invalid("camp_piece.uri"))?;
        let item = reader.resources.find(uri).ok_or_else(|| invalid(uri))?;
        let axis = |v: &Value| v.as_i64().and_then(|n| i32::try_from(n).ok()).ok_or_else(|| invalid(uri));
        let p = &part["position"];
        let q = &entity["location"];
        Ok(Self {
            is_stockpile: false, lootable: entity["lootable"] == true,
            offset: [axis(&p["x"])? + axis(&q["x"])?, axis(&p["y"])? + axis(&q["z"])?],
            size: [1, 1], initial: Some(item), filled: [1, 1],
        })
    }

    //哥布林主营和入侵营地的火塘木料独立于堆场。
    pub(super) fn firewood(reader: &TableReader<'_>, pieces: &Value) -> Result<Self> {
        let fire = &pieces["campfire"];
        let path = fire["info"].as_str().ok_or_else(|| invalid("campfire.info"))?;
        let doc = reader.registry.load_merged_json(reader.vfs, path)?;
        Self::loose(reader, fire, &doc["entities"]["wood"])
    }

    //掠夺营地和前锋营地共用同一套部件坐标和预置物资定义。
    pub(in crate::vanilla) fn read(reader: &TableReader<'_>, pieces: &Value, name: &str) -> Result<Self> {
        let piece = &pieces[name];
        let uri = piece["info"].as_str().ok_or_else(|| invalid(name))?;
        let doc = reader.registry.load_merged_json(reader.vfs, uri)?;
        let spec = &doc["script_info"];
        let axis = |key: &str| piece["position"][key].as_i64().and_then(|v| i32::try_from(v).ok())
            .ok_or_else(|| invalid(name));
        let length = |key: &str| spec["stockpile_size"][key].as_u64().and_then(|v| u8::try_from(v).ok())
            .filter(|n| *n > 0).ok_or_else(|| invalid(name));
        let size = [length("w")?, length("h")?];
        let mut filled = size.map(|n| (n - 1).max(1));
        let initial = spec.get("stockpile_contents").map(|v| {
            let uri = if v.is_object() {
                for (i, key) in ["width", "height"].into_iter().enumerate() {
                    filled[i] = v[key].as_u64().and_then(|n| u8::try_from(n).ok())
                        .filter(|&n| n <= size[i]).ok_or_else(|| invalid(key))?;
                }
                &v["uri"]
            } else { v };
            uri.as_str().and_then(|u| reader.resources.find(u)).ok_or_else(|| invalid("stockpile_contents"))
        }).transpose()?;
        Ok(Self {
            is_stockpile: true, lootable: spec["lootable"] == true,
            offset: [axis("x")?, axis("y")?], size, initial, filled,
        })
    }
}
