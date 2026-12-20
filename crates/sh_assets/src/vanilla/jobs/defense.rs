use crate::i18n as lang;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AssetError, Result};

//同一防御动作可由职业、主手或副手提供，动作名相同的装备沿用冷却。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DefenseMotion { Dodge, Parry, Block }

impl DefenseMotion {
    pub const ALL: [Self; 3] = [Self::Dodge, Self::Parry, Self::Block];

    //防御动作在不同骨架上使用同名效果。
    pub fn effect(self) -> &'static str {
        match self {
            Self::Dodge => "combat_1h_dodge",
            Self::Parry => "combat_1h_parry",
            Self::Block => "combat_1h_shield_block",
        }
    }
}

//职业和装备共用同一组动作参数。等待中的防御保留出手前已确定的参数。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DefenseAction {
    pub id: u64,
    pub motion: DefenseMotion,
    pub priority: u8,
    pub contact: f32,
    pub cooldown: f32,
    pub chance: f32,
    pub dodge_bonus: bool,
}

impl DefenseAction {
    //没有防御动作的物品只能提供被动护甲。
    pub(crate) fn read(doc: &Value) -> Result<Vec<Self>> {
        let Some(data) = doc["entity_data"].get("stonehearth:combat:melee_defenses") else { return Ok(Vec::new()) };
        let actions = data.as_array().ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.we_ll_need_teams_our").into()))?;
        actions.iter().map(|action| {
            let name = action["name"].as_str().filter(|s| !s.is_empty())
                .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.close_defense_action_missing_name").into()))?;
            let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.defense_action_s_invalid", &[format_args!("{name}"), format_args!("{key}")]));
            let motion = if action["effect"] == "combat_dodge" { DefenseMotion::Dodge } else {
                DefenseMotion::ALL.into_iter().find(|m| action["effect"] == m.effect()).ok_or_else(|| invalid("effect"))?
            };
            let frame = action["active_frame"].as_u64().ok_or_else(|| invalid("active_frame"))?;
            let priority = action["priority"].as_u64().and_then(|n| n.try_into().ok()).ok_or_else(|| invalid("priority"))?;
            let cooldown = action["cooldown"].as_u64().ok_or_else(|| invalid("cooldown"))?;
            let chance = action.get("chance_of_success").map(|v| v.as_f64().filter(|v| (0.0..=1.0).contains(v))
                .ok_or_else(|| invalid("chance_of_success"))).transpose()?.unwrap_or(1.0);
            let dodge_bonus = match action.get("defense_attribute") {
                None => false,
                Some(v) if v == "dodge_chance" => true,
                _ => return Err(invalid("defense_attribute")),
            };
            Ok(Self {
                id: super::melee::action_id(name), motion, priority,
                contact: frame as f32 / crate::rig::FRAMES_PER_SECOND,
                cooldown: cooldown as f32 / 1000.0, chance: chance as f32, dodge_bonus,
            })
        }).collect()
    }
}
