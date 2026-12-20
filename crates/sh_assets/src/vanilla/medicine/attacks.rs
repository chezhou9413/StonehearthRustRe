use crate::i18n as lang;
use super::{AssetError, BTreeMap, ModRegistry, ModVfs, Result, Rules, Sources, Value, UNDEAD};
use crate::{defs::ResourceCatalog, vanilla::MonstersAndGmCatalog};
use serde::{Deserialize, Serialize};

//怪物原有的身体、附加装备和可选主手分别提供受击效果。
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct AttackSources {
    sources: Vec<String>,
    #[serde(default)]
    weapons: Vec<Option<String>>,
}

//编译后的命中效果只保留病症编号、概率与能否抵抗。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Hit {
    pub condition: usize,
    pub chance: f32,
    pub resistable: bool,
}

//按敌人编号选择主手，避免同一敌人每次命中时重新抽取武器。
#[derive(Debug, Default, Clone, Serialize)]
pub struct Strikes {
    innate: Vec<Hit>,
    weapons: Vec<Vec<Hit>>,
}

impl Strikes {
    //身体和武器的命中效果分别结算。
    pub fn hits(&self, id: u32) -> impl Iterator<Item = &Hit> {
        let weapon = if self.weapons.is_empty() { &[][..] } else { self.weapons[id as usize % self.weapons.len()].as_slice() };
        self.innate.iter().chain(weapon)
    }
}

impl Rules {
    //只接入医疗目录中的病症，亡灵感染沿用已有的事件及特效。
    fn attack_effects(&self, doc: &Value, uri: &str) -> Result<Vec<Hit>> {
        let mut result = Vec::new();
        if let Some(entries) = doc.pointer("/entity_data/stonehearth:buffs/inflictable_debuffs").and_then(Value::as_object) {
            for entry in entries.values() {
                let Some(condition) = entry["uri"].as_str().and_then(|id| self.condition(id)) else { continue };
                if self.conditions[condition].category == UNDEAD { continue; }
                let chance = entry.get("chance").map(|v| v.as_f64().filter(|p| (0.0..=1.0).contains(p))
                    .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.probability_causing_disease_beyond_range", &[format_args!("{uri}")])))).transpose()?.unwrap_or(1.0);
                result.push(Hit { condition, chance: chance as f32, resistable: entry["resistable"] == true });
            }
        }
        result.sort_by_key(|hit| hit.condition);
        Ok(result)
    }

    //按原始实体和模板各读一次装备。常规战斗只查询模板上编译完成的命中表。
    pub(in crate::vanilla) fn load_attacks(&self, vfs: &ModVfs, registry: &ModRegistry, source: &Sources,
        resources: &ResourceCatalog, catalog: &mut MonstersAndGmCatalog) -> Result<()> {
        let mut inputs: BTreeMap<String, AttackSources> = serde_json::from_value(registry.load_merged_json(vfs, &source.attacks)?)
            .map_err(|e| AssetError::Definition(lang::trf("assets.vanilla.assault_injury_profile_working", &[format_args!("{e}")])))?;
        for (uri, spawn) in &resources.creatures.spawns {
            let gear = registry.load_merged_json(vfs, &spawn.tuning)?;
            let src = inputs.entry(uri.clone()).or_default();
            src.sources.push(uri.clone());
            if let Some(slots) = gear["equipment"].as_object() {
                for (slot, item) in slots {
                    if slot == "weapon" {
                        let choices = item.as_array().map_or_else(|| std::slice::from_ref(item), Vec::as_slice);
                        src.weapons.extend(choices.iter().map(|v| v.as_str().map(str::to_owned)));
                    } else if let Some(item) = item.as_str() {
                        src.sources.push(item.to_owned());
                    }
                }
            }
        }
        let mut cache = BTreeMap::new();
        let mut effects = |uri: &str| -> Result<Vec<Hit>> {
            if !cache.contains_key(uri) {
                let rows = self.attack_effects(&registry.load_merged_json(vfs, uri)?, uri)?;
                cache.insert(uri.to_owned(), rows);
            }
            Ok(cache[uri].clone())
        };
        for (key, src) in inputs {
            let template = catalog.monsters.get_mut(&key).ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.source_injury_quotes_monster_does", &[format_args!("{key}")])))?;
            let strikes = &mut template.moves.conditions;
            for uri in src.sources { strikes.innate.extend(effects(&uri)?); }
            for uri in src.weapons {
                strikes.weapons.push(uri.as_deref().map(&mut effects).transpose()?.unwrap_or_default());
            }
            if strikes.weapons.iter().all(Vec::is_empty) { strikes.weapons.clear(); }
        }
        Ok(())
    }
}
