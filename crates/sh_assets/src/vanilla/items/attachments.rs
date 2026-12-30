use serde_json::Value;
use crate::{error::{AssetError, Result}, manifest::ModRegistry, vfs::ModVfs};
use super::{EquipmentModels, GearBonuses, equipment};
use crate::vanilla::jobs::{BattleItem, JobEquipment};

//工具包的部件随母件穿脱，不生成可单独归还的库存。
#[derive(Debug, Clone)]
pub struct WorkTool {
    pub models: EquipmentModels,
    pub speed: f32,
    pub quality: Vec<(u8, f32)>,
}

//部署时的防护来自盾牌的战斗状态。
#[derive(Debug, Clone)]
pub struct Pavise {
    pub models: EquipmentModels,
    pub damage: f32,
    pub received: f32,
    pub range: f32,
    pub courage: f32,
    pub resistance: f32,
}

//关联件只在解析装备时展开一次。常驻外观和按动作切换的道具分开保存。
#[derive(Debug, Clone, Default)]
pub struct Attachments {
    pub offhand: bool,
    pub quiver: bool,
    pub hood: bool,
    pub helmet: Option<Box<JobEquipment>>,
    pub right_arm: Option<Box<EquipmentModels>>,
    pub mask: Option<Box<EquipmentModels>>,
    pub hammer: Option<Box<WorkTool>>,
    pub pick: Option<Box<WorkTool>>,
    pub axe: Option<Box<WorkTool>>,
    pub shovel: Option<Box<WorkTool>>,
    pub pestle: Option<Box<EquipmentModels>>,
    pub pavise: Option<Box<Pavise>>,
}

impl Attachments {
    //占位件只封锁槽位，其余部件按各自的实体目录解析相对模型路径。
    pub(super) fn read(vfs: &ModVfs, registry: &ModRegistry, alias: &str, piece: &Value, bonuses: &mut GearBonuses) -> Result<Self> {
        let mut parts = Self::default();
        let models = |uri: &str, doc: &Value| -> Result<Box<EquipmentModels>> {
            let path = registry.resolve_uri(uri, "")?;
            Ok(Box::new(EquipmentModels::read(vfs, registry, doc, &registry.entity_json_path(&path))))
        };
        let helmet = |uri: &str, doc: &Value| -> Result<Box<JobEquipment>> {
            Ok(Box::new(JobEquipment {
                slot: "helmet".to_owned(),
                models: *models(uri, doc)?,
                level: super::equipment_level(doc),
                stats: BattleItem::read(doc)?,
                ..Default::default()
            }))
        };
        if let Some(uri) = piece["pestle"].as_str() {
            parts.pestle = Some(models(uri, &registry.load_merged_json(vfs, uri)?)?);
        }
        for (uri, enabled) in piece["additional_equipment"].as_object().into_iter().flatten() {
            if enabled != true { continue; }
            let doc = registry.load_merged_json(vfs, uri)?;
            let item = &doc["components"]["stonehearth:equipment_piece"];
            let slot = item["slot"].as_str().unwrap_or("");
            if super::equipment_level(&doc) < 0.0 {
                parts.offhand |= matches!(slot, "leftArm" | "offhand");
                parts.hood |= matches!(slot, "helmet" | "head" | "hat");
                continue;
            }
            match slot {
                "helmet" => parts.helmet = Some(helmet(uri, &doc)?),
                "rightArm" => parts.right_arm = Some(models(uri, &doc)?),
                "mask" => parts.mask = Some(models(uri, &doc)?),
                "worker_axe" | "worker_shovel" | "worker_mining_pick" | "mainhand" if piece["slot"] == "tools" => {
                    let mut tool = Box::new(WorkTool { models: *models(uri, &doc)?, speed: 1.0, quality: Vec::new() });
                    for buff in item["injected_buffs"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                        let data = registry.load_merged_json(vfs, buff)?;
                        if let Some(table) = data.pointer("/managed_properties/stonehearth_ace:mining_quality/value") {
                            tool.quality = serde_json::from_value(table.clone())
                                .map_err(|source| AssetError::Json { uri: buff.to_owned(), source })?;
                        }
                        if let Some(rate) = data.pointer("/modifiers/multiplicative_work_rate_modifier/multiply") {
                            tool.speed = number(rate, buff)?;
                        } else if buff.starts_with("stonehearth_ace:") {
                            let action = match slot { "worker_axe" => "chop", "worker_shovel" => "shovel", _ => "mine" };
                            tool.speed = effect_speed(vfs, &data, action)?;
                        }
                    }
                    match slot {
                        "worker_axe" => parts.axe = Some(tool),
                        "worker_shovel" => parts.shovel = Some(tool),
                        "worker_mining_pick" => parts.pick = Some(tool),
                        _ => parts.hammer = Some(tool),
                    }
                    continue;
                }
                _ => continue,
            }
            bonuses.combine(equipment::bonuses(vfs, registry, item)?.0);
        }
        if alias.starts_with("stonehearth_ace:") {
            match piece["slot"].as_str() {
                Some("beekeeping_hat") => {
                    let hat = format!("{alias}:equipped");
                    let net = format!("{hat}:net");
                    parts.helmet = Some(helmet(&hat, &registry.load_merged_json(vfs, &hat)?)?);
                    parts.mask = Some(models(&net, &registry.load_merged_json(vfs, &net)?)?);
                }
                Some("backpack") => {
                    for buff in piece["injected_buffs"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                        let data = registry.load_merged_json(vfs, buff)?;
                        if data["set_posture"].is_string() { bonuses.handling = effect_speed(vfs, &data, "carry_pickup")?; }
                    }
                }
                Some("pavise_shield") if piece["ilevel"].as_f64().is_some_and(|v| v > 0.0) => {
                    let uri = "stonehearth_ace:buffs:shield_pavise:deployed";
                    let buff = registry.load_merged_json(vfs, uri)?;
                    let trap = buff["script_info"]["trap_uri"].as_str().ok_or_else(|| AssetError::Definition(uri.into()))?;
                    let value = |key: &str, op: &str| number(&buff["modifiers"][key][op], uri);
                    parts.pavise = Some(Box::new(Pavise {
                        models: *models(trap, &registry.load_merged_json(vfs, trap)?)?,
                        range: value("additive_weapon_range_modifier", "add")?,
                        damage: 1.0 + value("multiplicative_dmg_modifier", "add")?,
                        received: 1.0 + value("multiplicative_dmg_received_modifier", "add")?,
                        courage: value("courage", "multiply")?,
                        resistance: value("debuff_resistance", "add")?,
                    }));
                }
                _ => {}
            }
        }
        Ok(parts)
    }
}

//读取姿态指定的动作倍率，保留基础动作本身的时长。
fn effect_speed(vfs: &ModVfs, buff: &Value, action: &str) -> Result<f32> {
    let read = |name: &str| -> Result<Value> {
        let uri = format!("stonehearth_ace/data/rigs/entities/humans/{name}.json");
        serde_json::from_slice(&vfs.read_bytes(&uri)?).map_err(|source| AssetError::Json { uri, source })
    };
    let postures = read("postures")?;
    let posture = buff["set_posture"].as_str().ok_or_else(|| AssetError::Definition(action.into()))?;
    let effect = postures[posture][action].as_str().ok_or_else(|| AssetError::Definition(posture.into()))?;
    number(&read(&format!("effects/{effect}"))?["tracks"]["animation"]["speed"], effect)
}

//拒绝非数值的倍率，避免装备解析成功却丢失实际效果。
fn number(value: &Value, source: &str) -> Result<f32> {
    value.as_f64().map(|v| v as f32).ok_or_else(|| AssetError::Definition(format!("{source} 缺少有效的装备数值")))
}
