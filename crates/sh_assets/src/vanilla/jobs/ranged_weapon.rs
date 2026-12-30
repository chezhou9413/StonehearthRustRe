use crate::i18n as lang;
use super::{FlightSpec, JobClip, ProjectileKind};
use crate::defs::{ResourceCatalog, ResourceId};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;
use std::collections::BTreeMap;

//自定义远程主手以同一段动画驱动出手、声音和收势，物品编号同时标识飞行外观。
#[derive(Debug, Clone, serde::Serialize)]
pub struct RangedWeapon {
    pub item: ResourceId,
    pub flight: FlightSpec,
    pub projectile: String,
    pub clip: JobClip,
    pub release: Vec<f32>,
    pub volley: u8,
    pub effect: String,
    pub impact: String,
    pub pierce: f32,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Attack {
    animation: String,
    projectile: String,
    active_frames: Vec<u32>,
    effect: String,
    impact: String,
    #[serde(default)]
    pierce: f32,
}

impl RangedWeapon {
    //加载时解析和核对帧号与资源，模拟过程中只查已编译的装备表。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog) -> Result<BTreeMap<ResourceId, Self>> {
        let mut weapons = BTreeMap::new();
        for item in &resources.items {
            let Some(eq) = &item.meta.equipment else { continue };
            let Some(mut flight) = eq.projectile else { continue };
            if !matches!(eq.slot.as_str(), "mainhand" | "weapon") { continue; }
            let doc = registry.load_merged_json(vfs, &item.uri)?;
            let Some(data) = doc["entity_data"].get("sh_core:ranged_attack") else { continue };
            let invalid = |why: &str| AssetError::Definition(lang::trf("assets.vanilla.long_range_attack_invalid", &[format_args!("{}", item.uri), format_args!("{why}")]));
            let spec: Attack = serde_json::from_value(data.clone()).map_err(|e| invalid(&e.to_string()))?;
            if !(0.0..=1.0).contains(&spec.pierce) || eq.range <= 0.0 || eq.base_damage <= 0.0 {
                return Err(invalid(lang::tr("assets.vanilla.armour_piercing_ratio_must_between")));
            }
            for path in [&spec.effect, &spec.impact, &spec.projectile] {
                registry.load_merged_json(vfs, path)?;
            }
            let path = registry.resolve_uri(&spec.animation, "")?;
            let (end, fps) = super::animation_timing(vfs, registry, &path)?;
            let volley = match doc.pointer("/entity_data/stonehearth:combat:weapon_data/volley") {
                Some(value) => value.as_u64().filter(|n| (1..=32).contains(n))
                    .ok_or_else(|| invalid("volley 必须是 1 到 32 的整数"))? as u8,
                None => 1,
            };
            let mut release = Vec::new();
            for frame in spec.active_frames {
                let at = frame as f32 / fps;
                if at <= release.last().copied().unwrap_or(0.0) || at > end {
                    return Err(invalid(lang::tr("assets.vanilla.frame_must_incremental_within_time")));
                }
                release.push(at);
            }
            if release.is_empty() { return Err(invalid(lang::tr("assets.vanilla.lack_frame"))); }
            flight.kind = ProjectileKind::Weapon(item.id);
            weapons.insert(item.id, Self {
                item: item.id, flight, projectile: spec.projectile, clip: JobClip { path, end, fps }, volley,
                release, effect: spec.effect, impact: spec.impact, pierce: spec.pierce,
            });
        }
        Ok(weapons)
    }
}
