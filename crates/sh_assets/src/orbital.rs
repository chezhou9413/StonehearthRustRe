use crate::{error::{AssetError, Result}, manifest::ModRegistry, vfs::ModVfs};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

//存档、输入和联机使用相同的战备标识，不依赖菜单顺序。
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Precision, Gatling, Airburst, Light, Heavy, Walking, Napalm,
    Laser, Rail, Gas, Ems, Smoke, Confetti,
}

//时间按模拟秒，距离按世界格。每轮散布以信标或徐进中心为原点。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Strike {
    pub name: String,
    pub code: String,
    pub cooldown: f32,
    pub delay: f32,
    pub rounds: u16,
    pub interval: f32,
    pub spread: f32,
    pub radius: f32,
    pub damage: f32,
    pub crater: f32,
    pub duration: f32,
}

//输入、呼叫、来袭与命中各有独立声部，载入时检查齐全。
pub const SOUNDS: &[&str] = &[
    "a", "ack", "air", "barrage_ack", "blast", "burn", "call", "call2",
    "d", "debris", "ems_ack", "error", "gas_ack", "gatling", "gun", "he",
    "incoming", "land", "laser_ack", "laser", "light", "lock", "napalm", "open",
    "rail", "ready", "rumble", "s", "smoke_ack", "throw", "w",
];

//仅启用提供轨道定义的模组时构建舰队、界面与音频。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rules {
    pub ship: String,
    pub ball: String,
    pub height: f32,
    pub length: f32,
    pub speed: f32,
    pub sounds: BTreeMap<String, String>,
    pub strikes: BTreeMap<Kind, Strike>,
}

//方向码必须能逐键唯一判定，禁止短指令抢占长指令的前缀。
pub fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Option<Rules>> {
    let mut sources = registry.summaries().iter().filter_map(|m| m.orbital_defs.as_deref());
    let Some(path) = sources.next() else { return Ok(None) };
    if let Some(other) = sources.next() {
        return Err(AssetError::Definition(format!("重复的轨道定义：{path}、{other}")));
    }
    let rules: Rules = registry.definition(vfs, path)?;
    if rules.strikes.is_empty() || !(50.0..=900.0).contains(&rules.height)
        || !(1.0..=160.0).contains(&rules.length) || !(1.0..=100.0).contains(&rules.speed) {
        return Err(AssetError::Definition(format!("{path} 舰位、投掷速度或战备列表无效")));
    }
    for (k, d) in &rules.strikes {
        if d.code.is_empty() || d.code.len() > 16 || !d.code.bytes().all(|c| b"wasd".contains(&c))
            || rules.strikes.iter().any(|(other, s)| k != other && s.code.starts_with(&d.code))
            || d.name.is_empty() || !(1..=128).contains(&d.rounds) || !(0.05..=60.0).contains(&d.interval)
            || !(1.0..=10000.0).contains(&d.cooldown) || !(0.1..=60.0).contains(&d.delay)
            || !(0.0..=100.0).contains(&d.spread) || !(0.1..=50.0).contains(&d.radius)
            || !(0.0..=10.0).contains(&d.crater) || !(0.0..=120.0).contains(&d.duration)
            || !(0.0..=50000.0).contains(&d.damage) {
            return Err(AssetError::Definition(format!("{path} 的 {k:?} 指令或打击参数无效")));
        }
    }
    for &cue in SOUNDS {
        if !rules.sounds.contains_key(cue) {
            return Err(AssetError::Definition(format!("{path} 缺少战备音效 {cue}")));
        }
    }
    for media in rules.sounds.values().chain([&rules.ship, &rules.ball]) {
        if !vfs.contains_file(registry.override_path(media)) {
            return Err(AssetError::NotFound(media.clone()));
        }
    }
    Ok(Some(rules))
}
