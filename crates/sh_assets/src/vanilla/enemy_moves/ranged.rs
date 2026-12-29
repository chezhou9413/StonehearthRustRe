use crate::i18n as lang;
use serde::Serialize;
use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::rig::FRAMES_PER_SECOND;
use crate::vanilla::jobs::{FlightSpec, JobClip, ProjectileKind, action_id};
use crate::vfs::ModVfs;

//腐化居民的两个效果共享施法剪辑，音轨和手部特效仍按各自动作选择。
#[derive(Debug, Clone, Copy, Serialize)]
pub enum ShotMotion {
    Bow,
    Forehand,
    Backhand,
    ChromaticBurst,
    FireBurst,
    IceBurst,
    NatureBurst,
}

impl ShotMotion {
    //龙类等模组生物暴发动作的效果名，和施法剪辑在各自主手的骨架目录中。
    pub fn species_effect(name: &str) -> Option<Self> {
        match name {
            "chromatic_burst" => Some(Self::ChromaticBurst),
            "fire_burst" => Some(Self::FireBurst),
            "ice_burst" => Some(Self::IceBurst),
            "nature_burst" => Some(Self::NatureBurst),
            //暗烛节蜘蛛的吐网动作，效果与剪辑都在甲虫骨架目录里，复用前挥出手状态。
            "eat" => Some(Self::Forehand),
            _ => None,
        }
    }
}

//出手帧和整段剪辑分别控制生成飞行物和结束收势。
#[derive(Debug, Clone, Serialize)]
pub struct EnemyShot {
    pub motion: ShotMotion,
    pub clip: JobClip,
    pub release: f32,
    pub pierce: f32,
    pub cooldown: f32,
}

//怪物的常规远程攻击由当前主手提供。
#[derive(Debug, Clone, Serialize)]
pub struct EnemyRanged {
    pub flight: FlightSpec,
    pub projectile: Option<String>,
    pub range: f32,
    pub damage: f32,
    pub actions: Vec<EnemyShot>,
}

impl EnemyRanged {
    //数组合并时父动作排在前面，同名动作采用最后一份定义。
    pub(super) fn read(vfs: &ModVfs, registry: &ModRegistry, rig: Option<&super::rig::AttackRig>, doc: &Value, uri: &str) -> Result<Option<Self>> {
        let data = &doc["entity_data"];
        let Some(list) = data["stonehearth:combat:ranged_attacks"].as_array() else { return Ok(None) };
        let weapon = &data["stonehearth:combat:weapon_data"];
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.invalid_long_range_attack_parameters", &[format_args!("{uri}")]));
        let number = |v: &Value| v.as_f64().map(|n| n as f32).filter(|n| n.is_finite() && *n >= 0.0).ok_or_else(invalid);
        if weapon.get("projectile_speed").is_none() { return Ok(None); }
        let mut actions = Vec::new();
        let mut priority = 0;
        for (i, entry) in list.iter().enumerate() {
            let name = entry["name"].as_str().ok_or_else(invalid)?;
            if list[i + 1..].iter().any(|other| other["name"] == name) { continue; }
            let rank = entry["priority"].as_u64().ok_or_else(invalid)?;
            if rank < priority { continue; }
            if rank > priority { priority = rank; actions.clear(); }
            let effect = entry["effect"].as_str().ok_or_else(invalid)?;
            //出手动作指定骨架效果，换用其他弹种不改变动作和松弦时点。
            let (motion, clip) = match effect {
                "archer_1h_shoot" | "combat_1h_forehand" | "combat_1h_backhand" => {
                    let (folder, motion) = if effect == "archer_1h_shoot" {
                        ("humans", ShotMotion::Bow)
                    } else if effect == "combat_1h_forehand" {
                        ("corruption/corrupt_hearthling", ShotMotion::Forehand)
                    } else {
                        ("corruption/corrupt_hearthling", ShotMotion::Backhand)
                    };
                    let path = format!("stonehearth/data/rigs/entities/{folder}/effects/{effect}.json");
                    let effect = registry.load_merged_json(vfs, &path)?;
                    let clip = JobClip::from_effect(vfs, registry, "humans/animations/male", &effect)?;
                    (motion, clip)
                }
                custom => {
                    //龙类等模组物种在主手实体的骨架目录里定义暴发动作，剪辑沿用该骨架的动画目录。
                    let Some(motion) = ShotMotion::species_effect(custom) else {
                        return Err(AssetError::Definition(lang::trf("assets.vanilla.remote_effects_unregistered", &[format_args!("{uri}"), format_args!("{effect}")])));
                    };
                    let rig = rig.ok_or_else(invalid)?;
                    let path = format!("{}/{}.json", rig.effects, custom);
                    let effect = registry.load_merged_json(vfs, &path)?;
                    let clip = JobClip::from_animation_root(vfs, registry, &rig.animations, &effect)?;
                    (motion, clip)
                }
            };
            let release = entry["active_frame"].as_u64().ok_or_else(invalid)? as f32 / FRAMES_PER_SECOND;
            let armor = entry.get("target_armor_multiplier").map(number).transpose()?.unwrap_or(1.0);
            let cooldown = number(&entry["cooldown"])? / 1000.0;
            if release <= 0.0 || release > clip.end || armor > 1.0 { return Err(invalid()); }
            actions.push(EnemyShot { motion, clip, release, pierce: 1.0 - armor, cooldown });
        }
        let range = number(&weapon["range"])?;
        let damage = number(&weapon["base_ranged_damage"])?;
        if range <= 0.0 || actions.is_empty() { return Err(invalid()); }
        let projectile = data["sh_core:ranged_attack"]["projectile"].as_str()
            .or_else(|| weapon["projectile_uri"].as_str()).filter(|uri| ProjectileKind::builtin(uri).is_none());
        let flight = if let Some(key) = projectile {
            let entity = registry.load_merged_json(vfs, key)?;
            if !entity["components"]["stonehearth:projectile"].is_object() {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.pointed_flying_entity", &[format_args!("{uri}"), format_args!("{key}")])));
            }
            FlightSpec::with_kind(weapon, uri, ProjectileKind::Enemy(action_id(key)))?
        } else {
            FlightSpec::read(doc, uri)?
        };
        Ok(Some(Self { flight, projectile: projectile.map(str::to_owned), range, damage, actions }))
    }

    //同级效果按动作序号轮换，加载存档后仍能找回本次起手时的动作。
    pub fn action(&self, id: u32, swing: u8) -> &EnemyShot {
        &self.actions[(id as usize + swing as usize) % self.actions.len()]
    }
}
