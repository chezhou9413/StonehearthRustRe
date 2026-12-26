use std::collections::BTreeMap;
use serde::Serialize;

use crate::defs::CropCatalog;
use crate::error::{AssetError, Result};
use crate::i18n as lang;
use crate::vanilla::{recipes, treasure::TableReader};

//选择路线时开放试炼材料，完成升级后才授予祝福图纸和作物。
#[derive(Debug, Clone, Default, Serialize)]
pub struct TrialRewards {
    pub on_choice: Vec<String>,
    pub recipes: Vec<String>,
    pub crops: Vec<String>,
}

//按祝福标识合并原版与 ACE 的图纸，保留其他内容包对原版清单的增补。
pub(super) fn load(reader: &TableReader<'_>, crops: &CropCatalog) -> Result<BTreeMap<String, TrialRewards>> {
    let (registry, vfs) = (reader.registry, reader.vfs);
    let base: BTreeMap<String, Vec<String>> = registry.definition(vfs, "sh_core:recipe_unlocks")?;
    let mut rewards = BTreeMap::new();
    for (bonus, recipes) in base {
        recipes::check_grants(&bonus, &recipes)?;
        rewards.insert(bonus, TrialRewards { recipes, ..Default::default() });
    }
    if !registry.summaries().iter().any(|m| m.namespace == "stonehearth_ace") { return Ok(rewards); }

    let folder = "stonehearth_ace/data/gm/campaigns/town_progression/arcs/trigger/town_progression";
    let shrine = format!("{folder}/encounters/ace_unlock_shrine_recipes.json");
    let node = registry.load_merged_json(vfs, &shrine)?;
    let materials = recipes::recipe_grants(&node["unlock_recipe_info"], &shrine)?;
    for (kingdom, prefix) in [("stonehearth", ""), ("rayyas_children", "rc_"), ("northern_alliance", "na_")] {
        for path in super::STAGES[2].1 {
            let bonus = format!("{kingdom}:town_bonus:{path}");
            let source = format!("stonehearth_ace:data:recipe_list:{prefix}{path}_town_bonus");
            let grant = rewards.entry(bonus).or_default();
            for id in recipes::town_recipes(reader, &source)? {
                if !grant.recipes.contains(&id) { grant.recipes.push(id); }
            }
            if kingdom == "stonehearth" { grant.on_choice.clone_from(&materials); }
            if kingdom == "rayyas_children" && path == "guildmaster" {
                let source = format!("{folder}/rc_encounters/ace_guildmaster_crops.json");
                let node = registry.load_merged_json(vfs, &source)?;
                grant.crops = serde_json::from_value(node["script_info"]["data"]["crop_keys"].clone())
                    .map_err(|e| AssetError::Definition(format!("{source}，{e}")))?;
                if let Some(key) = grant.crops.iter().find(|k| !crops.contains_crop(k)) {
                    return Err(AssetError::Definition(lang::trf("assets.vanilla.initial_seeds_cite_unknown_crops", &[format_args!("{key}")])));
                }
            }
        }
    }
    Ok(rewards)
}
