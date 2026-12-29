use crate::i18n as lang;
use std::collections::HashMap;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vanilla::jobs::parse_modifier;
use crate::vfs::ModVfs;

//难度增益分别修正生命、武器基础伤害和固有护甲，装备减伤与肌力单独计算。
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MonsterModifiers {
    pub health: f32,
    pub weapon: f32,
    pub armor: f32,
}

impl Default for MonsterModifiers {
    //没有注入增益时保留实体原值。
    fn default() -> Self {
        Self { health: 1.0, weapon: 1.0, armor: 1.0 }
    }
}

//按模板选择整条难度覆盖，没有专属条目时采用该难度的默认条目。
#[derive(Default)]
pub(super) struct Difficulty {
    common: MonsterModifiers,
    overrides: HashMap<String, MonsterModifiers>,
}

impl Difficulty {
    //加载时一次性展开难度给怪物注入的状态。
    pub fn load(vfs: &ModVfs, registry: &ModRegistry, mode: &str) -> Result<Self> {
        let doc = registry.load_merged_json(vfs, &format!("stonehearth/data/game_mode/{mode}/{mode}.json"))?;
        let mut out = Self::default();
        let Some(overrides) = doc.get("monster_tuning_overrides") else { return Ok(out) };
        let entries = overrides.as_object().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.monster_s_difficulty_list_invalid", &[format_args!("{mode}")])))?;
        for (name, entry) in entries {
            let mut factors = MonsterModifiers::default();
            if let Some(buffs) = entry.get("add_buffs") {
                let buffs = buffs.as_object().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_invalid_add_buffs", &[format_args!("{mode}"), format_args!("{name}")])))?;
                for value in buffs.values() {
                    let uri = value.as_str().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_missing_status_mark", &[format_args!("{mode}"), format_args!("{name}")])))?;
                    let buff = registry.load_merged_json(vfs, uri)?;
                    let mods = &buff["modifiers"];
                    factors.health *= parse_modifier(mods, uri, "max_health", "multiply")?.unwrap_or(1.0);
                    factors.weapon += parse_modifier(mods, uri, "multiplicative_dmg_modifier", "add")?.unwrap_or(0.0);
                    factors.armor *= parse_modifier(mods, uri, "additive_armor_modifier", "multiply")?.unwrap_or(1.0);
                }
            }
            if name == "default" {
                out.common = factors;
            } else {
                out.overrides.insert(super::template_key(registry, vfs, name)?, factors);
            }
        }
        Ok(out)
    }

    //各模板只保存已经合并的三个倍率。
    pub fn for_template(&self, key: &str) -> MonsterModifiers {
        self.overrides.get(key).copied().unwrap_or(self.common)
    }
}
