use crate::i18n as lang;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::defs::{ResourceCatalog, ResourceId};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vanilla::constants::parse_duration_minutes;
use crate::vfs::ModVfs;
use super::ProjectileKind;

//用稳定的能力标识记录玩家选择，列表顺序只影响下一次点击。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArrowMode {
    Plain,
    Slow,
    Fire,
}

//指令图标来自本地资源，能力和顺序参与联机一致性校验。
#[derive(Debug, Clone, Serialize)]
pub struct ArrowCommand {
    pub mode: ArrowMode,
    #[serde(skip)]
    pub icon: String,
}

//换装时从默认选项开始，后续按装备声明顺序循环。
#[derive(Debug, Clone, Serialize)]
pub struct ArrowMenu {
    pub default: ArrowMode,
    commands: Vec<ArrowCommand>,
}

impl ArrowMenu {
    //返回当前图标和点击后将激活的能力。
    pub fn current(&self, mode: ArrowMode) -> Option<(&ArrowCommand, ArrowMode)> {
        let index = self.commands.iter().position(|cmd| cmd.mode == mode)?;
        Some((&self.commands[index], self.commands[(index + 1) % self.commands.len()].mode))
    }

    //按装备切换组件的序号绑定指令，拒绝重复能力或错配的指令参数。
    fn load(vfs: &ModVfs, registry: &ModRegistry, data: &Value, uri: &str) -> Result<Self> {
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.arrow_bag_option_serial_number", &[format_args!("{uri}")]));
        let entries = data["swap_options"].as_object().ok_or_else(invalid)?;
        let mut commands = Vec::with_capacity(entries.len());
        let mut default = None;
        for (name, entry) in entries {
            let ordinal = entry["ordinal"].as_u64().ok_or_else(invalid)?;
            let mode = match entry.get("uri").and_then(Value::as_str) {
                Some("stonehearth:archer:abilities:slow_arrow") => ArrowMode::Slow,
                Some("stonehearth:archer:abilities:fire_arrow") => ArrowMode::Fire,
                None if entry.get("uri").is_none() => ArrowMode::Plain,
                _ => return Err(invalid()),
            };
            if data["default"].as_str() == Some(name.as_str()) { default = Some(mode); }
            let cmd = registry.load_merged_json(vfs, entry["command"].as_str().ok_or_else(invalid)?)?;
            if cmd["args"][0] != "accessory" || cmd["args"][1].as_str() != Some(name.as_str()) {
                return Err(invalid());
            }
            let icon = icon_path(vfs, registry, &cmd, uri)?;
            commands.push((ordinal, ArrowCommand { mode, icon }));
        }
        commands.sort_by_key(|(ordinal, _)| *ordinal);
        for (i, (ordinal, command)) in commands.iter().enumerate() {
            if *ordinal != i as u64 + 1 || commands[..i].iter().any(|(_, c)| c.mode == command.mode) {
                return Err(invalid());
            }
        }
        Ok(Self { default: default.ok_or_else(invalid)?, commands: commands.into_iter().map(|(_, c)| c).collect() })
    }
}

//视觉模型与命中后是否施加状态分别取自能力定义。
#[derive(Debug, Clone, Serialize)]
pub struct ArrowStatus {
    pub chance: f32,
    pub minutes: f32,
    pub visual: Option<ProjectileKind>,
    #[serde(skip)]
    pub icon: String,
}

//职业状态由能力引用，物品目录按已编译编号查找切换菜单。
#[derive(Debug, Clone, Serialize)]
pub struct ArrowRules {
    pub menus: BTreeMap<ResourceId, ArrowMenu>,
    pub slow: ArrowStatus,
    pub speed_multiplier: f32,
    pub fire: ArrowStatus,
    #[serde(skip)]
    pub fire_effect: Option<String>,
    pub pulse_minutes: f32,
    pub pulse_damage: f32,
    pub pulse_immediately: bool,
    pub pulse_on_destroy: bool,
}

//指令和状态的图标都相对于各自定义文件解析。
fn icon_path(vfs: &ModVfs, registry: &ModRegistry, doc: &Value, uri: &str) -> Result<String> {
    let icon = doc["icon"].as_str().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_icon_2", &[format_args!("{uri}")])))?;
    let path = registry.resolve_uri(icon, "")?;
    if !vfs.contains_file(&path) { return Err(AssetError::NotFound(path)); }
    Ok(path)
}

//状态计时保留游戏分钟，加载时排除零周期和无效时长。
fn minutes(value: &Value, uri: &str) -> Result<f32> {
    value.as_str().and_then(parse_duration_minutes).filter(|m| m.is_finite() && *m > 0.0)
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.time_invalid", &[format_args!("{uri}"), format_args!("{value}")])))
}

impl ArrowRules {
    //能力没有指定飞行模型时沿用主手的普通外观。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog) -> Result<Self> {
        let read = |uri: &str| registry.load_merged_json(vfs, uri);
        let mut menus = BTreeMap::new();
        for item in &resources.items {
            if !item.meta.equipment.as_ref().is_some_and(|eq| eq.slot == "accessory") { continue; }
            let doc = read(&item.uri)?;
            let swap = &doc["components"]["stonehearth:equipment_swap"];
            if swap["swap_options"].as_object().is_some_and(|options| options.values().any(|entry| {
                entry["command"].as_str().is_some_and(|s| s.starts_with("stonehearth:commands:archer_arrows:"))
            })) {
                menus.insert(item.id, ArrowMenu::load(vfs, registry, swap, &item.uri)?);
            }
        }
        let status = |uri: &str| -> Result<(ArrowStatus, Value)> {
            let ability = read(uri)?;
            let data = &ability["entity_data"];
            let effect = &data["stonehearth:buffs"]["inflictable_debuffs"]["infection"];
            let invalid = || AssetError::Definition(lang::trf("assets.vanilla.state_reference_probability_invalid", &[format_args!("{uri}")]));
            let chance = effect["chance"].as_f64().filter(|n| (0.0..=1.0).contains(n)).ok_or_else(invalid)? as f32;
            let buff = read(effect["uri"].as_str().ok_or_else(invalid)?)?;
            let visual = ProjectileKind::read(&data["stonehearth:projectile_data"], uri)?;
            let icon = icon_path(vfs, registry, &buff, uri)?;
            Ok((ArrowStatus { chance, minutes: minutes(&buff["duration"], uri)?, visual, icon }, buff))
        };
        let (slow, slow_doc) = status("stonehearth:archer:abilities:slow_arrow")?;
        let speed_multiplier = slow_doc["modifiers"]["speed"]["multiply"].as_f64().map(|n| n as f32)
            .filter(|n| n.is_finite() && *n >= 0.0)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.we_re_losing_effective_speed").into()))?;
        let (fire, fire_doc) = status("stonehearth:archer:abilities:fire_arrow")?;
        let script = &fire_doc["script_info"];
        let pulse_damage = script["health_change"].as_f64().map(|n| -n as f32)
            .filter(|n| n.is_finite() && *n > 0.0)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.burning_states_lack_effective_life").into()))?;
        Ok(Self { menus, slow, speed_multiplier, fire, pulse_damage,
            fire_effect: fire_doc["effect"].as_str().map(str::to_owned),
            pulse_minutes: minutes(&script["pulse"], lang::tr("assets.vanilla.burning_state"))?,
            pulse_immediately: script["pulse_immediately"] == true,
            pulse_on_destroy: script["pulse_on_destroy"] == true,
        })
    }
}
