use crate::i18n as lang;
use super::{AssetError, MealRules, ModRegistry, ModVfs, Result};
use crate::vanilla::{ThoughtId, TraitsAndThoughtsCatalog};
use serde::{Deserialize, Serialize};

//每档口味可同时触发生熟和味道两种评价，制作品质另行结算。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    flavors: [Vec<String>; 7],
    item_quality: [String; 3],
}

//用餐前已解析所有想法编号，模拟中不再访问资源文件。
#[derive(Clone, Debug, Serialize)]
pub struct MealThoughts {
    pub flavors: [Vec<ThoughtId>; 7],
    pub item_quality: [ThoughtId; 3],
    pub carnivore: ThoughtId,
    pub herbivore: ThoughtId,
    pub goat_some: ThoughtId,
    pub goat_good: ThoughtId,
    pub pleased: ThoughtId,
    pub offended: ThoughtId,
}

impl MealThoughts {
    //核心包定义口味组合，常量和特质给出具体想法。
    pub(in crate::vanilla) fn load(
        vfs: &ModVfs, registry: &ModRegistry, meals: &MealRules, catalog: &TraitsAndThoughtsCatalog,
    ) -> Result<Self> {
        let mapping: Mapping = registry.definition(vfs, "sh_core:meal_thoughts")?;
        let resolve = |key: &str| {
            catalog.find_thought(key).filter(|&id| catalog.get_thought(id).duration_hours.is_some_and(|h| h > 0.0))
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.eating_ideas_existence_lack_effective", &[format_args!("{key}")])))
        };
        let mut flavors: [Vec<ThoughtId>; 7] = Default::default();
        for (tier, keys) in mapping.flavors.iter().enumerate() {
            for key in keys {
                let uri = meals.food_thoughts.get(key)
                    .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.sh_core_meal_thoughts_i_2", &[format_args!("{tier}"), format_args!("{key}")])))?;
                flavors[tier].push(resolve(uri)?);
            }
            if flavors[tier].is_empty() {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.sh_core_meal_thoughts_i", &[format_args!("{tier}")])));
            }
        }
        let trait_data = |name: &str| registry.load_merged_json(vfs, &format!("stonehearth:traits:{name}"));
        let reaction = |doc: &serde_json::Value, key: &str| {
            let uri = doc["data"][key].as_str()
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.food_quality_missing_ideas_data", &[format_args!("{key}")])))?;
            resolve(uri)
        };
        let goat = trait_data("goat")?;
        let gourmand = trait_data("gourmand")?;
        let [fine, excellent, masterwork] = mapping.item_quality;
        Ok(Self {
            flavors,
            item_quality: [resolve(&fine)?, resolve(&excellent)?, resolve(&masterwork)?],
            carnivore: reaction(&trait_data("carnivore")?, "unpalatable_thought")?,
            herbivore: reaction(&trait_data("herbivore")?, "unpalatable_thought")?,
            goat_some: reaction(&goat, "some_thought")?,
            goat_good: reaction(&goat, "not_bad_thought")?,
            pleased: reaction(&gourmand, "pleased_thought")?,
            offended: reaction(&gourmand, "offended_thought")?,
        })
    }
}
