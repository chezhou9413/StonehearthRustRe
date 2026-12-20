use crate::i18n as lang;
use std::collections::BTreeMap;
use serde_json::Value;
use super::{JobAura, parse_modifier};

use crate::error::{AssetError, Result};
use crate::i18n::resolve_text;
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//装备角色控制候选评分和相应的职业光环，不能绕过穿戴资格。
#[derive(Clone, Debug, serde::Serialize)]
pub struct EquipmentRole {
    pub key: String,
    #[serde(skip)]
    pub label: String,
    pub types: Vec<String>,
    pub multiplier: f32,
    pub auras: Vec<(u8, JobAura)>,
}

//同类弱化按等级互斥。来源离场后效果仍逐层消退。
#[derive(Clone, Debug, serde::Serialize)]
pub struct Weakening {
    pub rank: u8,
    pub max_stacks: u8,
    pub decay: u8,
    pub speed: f32,
    pub duration: f32,
    pub icon: String,
}

impl EquipmentRole {
    //默认偏好排在首位，其他偏好按稳定标识排序，图标文字不参与联机校验。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, doc: &Value, uri: &str,
        weaknesses: &mut BTreeMap<u64, Weakening>) -> Result<Vec<Self>> {
        let Some(prefs) = doc.get("equipment_preferences") else { return Ok(Vec::new()) };
        let error = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.device_preferences_fields_invalid", &[format_args!("{uri}"), format_args!("{key}")]));
        let default = prefs["default_role"].as_str().ok_or_else(|| error("default_role"))?;
        let roles = prefs["roles"].as_object().ok_or_else(|| error("roles"))?;
        if !roles.contains_key(default) || roles.len() > 256 { return Err(error("roles")); }
        let mut result = Vec::with_capacity(roles.len());
        for (key, row) in roles {
            let label = if let Some(command) = row["command"].as_str() {
                let command = registry.load_merged_json(vfs, command)?;
                resolve_text(command["display_name"].as_str().ok_or_else(|| error("command.display_name"))?)
            } else {
                resolve_text(row["display_name"].as_str().ok_or_else(|| error("display_name"))?)
            };
            let types = row["types"].as_array().filter(|v| !v.is_empty()).ok_or_else(|| error("types"))?.iter()
                .map(|v| v.as_str().filter(|t| !t.is_empty()).map(str::to_owned).ok_or_else(|| error("types")))
                .collect::<Result<Vec<_>>>()?;
            let multiplier = row["multiplier"].as_f64().map(|v| v as f32)
                .filter(|m| m.is_finite() && *m > 0.0).ok_or_else(|| error("multiplier"))?;
            result.push(Self { key: key.clone(), label, types, multiplier, auras: Vec::new() });
        }
        if let Some(levels) = doc["level_data"].as_object() {
            for (level, row) in levels {
                let Some(perks) = row["perks"].as_array() else { continue };
                for perk in perks.iter().filter(|p| p["type"] == "add_equipment_role_buffs") {
                    let tier: u8 = level.parse().map_err(|_| error("level"))?;
                    let buffs = perk["equipment_role_buffs"].as_object().ok_or_else(|| error("equipment_role_buffs"))?;
                    for (key, names) in buffs {
                        let role = result.iter_mut().find(|r| r.key == *key).ok_or_else(|| error(key))?;
                        for entry in names.as_array().ok_or_else(|| error(key))? {
                            let name = entry.as_str().ok_or_else(|| error(key))?;
                            let Some(aura) = role_aura(vfs, registry, name, weaknesses)? else { continue };
                            if role.auras.iter().any(|(l, _)| *l == tier) { return Err(error(key)); }
                            role.auras.push((tier, aura));
                        }
                    }
                }
            }
            for role in &mut result { role.auras.sort_by_key(|&(tier, _)| tier); }
        }
        result.sort_by(|a, b| (a.key != default, &a.key).cmp(&(b.key != default, &b.key)));
        Ok(result)
    }
}

//只将光环专长编入脉冲表，其他装备角色增益不占用光环槽位。
fn role_aura(vfs: &ModVfs, registry: &ModRegistry, name: &str,
    weaknesses: &mut BTreeMap<u64, Weakening>) -> Result<Option<JobAura>> {
    let doc = registry.load_merged_json(vfs, name)?;
    if doc["script"] != "stonehearth:buff_scripts:aura" { return Ok(None); }
    let error = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.equipping_role_halos_s_invalid", &[format_args!("{name}"), format_args!("{key}")]));
    let info = &doc["script_info"];
    let effect = info["aura_buff"].as_str().ok_or_else(|| error("aura_buff"))?;
    let buff = registry.load_merged_json(vfs, effect)?;
    let mods = &buff["modifiers"];
    let enemy = info["target_enemies"] == true;
    let (key, op) = if enemy { ("multiplicative_dmg_modifier", "multiply") } else { ("muscle", "add") };
    let amount = parse_modifier(mods, effect, key, op)?.ok_or_else(|| error(key))?;
    let upgraded = buff["rank"].as_u64().is_some_and(|rank| rank > 1);
    let aura = JobAura::read(name, info, effect, &buff, amount, upgraded)?;
    if enemy {
        let value = |key: &str| buff[key].as_u64().and_then(|n| u8::try_from(n).ok())
            .filter(|&n| n > 0).ok_or_else(|| error(key));
        let icon = registry.resolve_uri(buff["icon"].as_str().ok_or_else(|| error("icon"))?, "")?;
        if !vfs.contains_file(&icon) { return Err(AssetError::NotFound(icon)); }
        weaknesses.insert(aura.effect_id, Weakening {
            rank: value("rank")?, max_stacks: value("max_stacks")?,
            decay: value("remove_stacks_on_expire")?, icon, duration: aura.duration,
            speed: parse_modifier(mods, effect, "speed", "add")?.unwrap_or_default(),
        });
    }
    Ok(Some(aura))
}
