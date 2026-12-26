use crate::i18n as lang;
use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::Value;

use crate::error::{AssetError, Result};

impl crate::vanilla::VanillaData {
    //按实际可用的王国目录核对奖励。模组单独授予的配方可以没有本体剧情入口。
    pub(in crate::vanilla) fn validate_recipe_grants(&self) -> Result<()> {
        let mut available = HashMap::<&str, u8>::new();
        for recipe in &self.recipes.recipes {
            *available.entry(&recipe.full_id).or_default() |= recipe.kingdom_mask;
        }
        let check = |source: &str, mask: u8, key: &str| -> Result<()> {
            if available.get(key).is_some_and(|&kingdoms| kingdoms & mask != 0) { return Ok(()); }
            Err(AssetError::Definition(lang::trf("assets.vanilla.granted_recipe_s_factory_catalogue", &[format_args!("{source}"), format_args!("{key}")])))
        };
        for (index, town) in self.town_trials.iter().enumerate() {
            let kingdom = 1 << index;
            for key in &town.monument_recipes {
                check(&town.kingdom, kingdom, key)?;
            }
            for trial in town.trials.iter().flatten() {
                for key in trial.rewards.recipes.iter().chain(&trial.rewards.on_choice) {
                    check(&trial.scene, kingdom, key)?;
                }
            }
        }
        let workshop = &self.constants.workshop.settings;
        for (source, recipes) in [(lang::tr("assets.vanilla.amberstone_clan"), &self.amberstone.shared_recipes),
            (lang::tr("assets.vanilla.geologist"), &workshop.geomancer_unlocks), (lang::tr("assets.vanilla.titan_protection"), &workshop.titan_ward_unlocks)] {
            for key in recipes { check(source, u8::MAX, key)?; }
        }
        for (kingdom, partnership) in &self.amberstone.partnerships {
            for key in &partnership.recipes { check(kingdom, u8::MAX, key)?; }
        }
        for challenge in self.orc_war.challenges.values() {
            if let Some((key, _)) = &challenge.unlock { check(lang::tr("assets.vanilla.orcs"), u8::MAX, key)?; }
        }
        check(lang::tr("assets.vanilla.battle_coblin"), u8::MAX, &self.tribute.aftermath.recipe)
    }
}

//职业和分类标识都必须有且只有两段，空段不能充当通配符。
fn pair(raw: &str) -> Option<(&str, &str)> {
    let (prefix, key) = raw.split_once(':')?;
    (!prefix.is_empty() && !key.is_empty() && !key.contains(':') && !raw.contains(char::is_whitespace))
        .then_some((prefix, key))
}

//ACE 把魔像零件交给地质师自行制作，其他工匠按模组的协作配方表解锁。
pub(in crate::vanilla) fn geomancer_grants(vfs: &super::ModVfs, registry: &super::ModRegistry) -> Result<Vec<String>> {
    #[derive(serde::Deserialize)]
    struct Helpers {
        #[serde(rename = "stonehearth:kingdoms:ascendancy")]
        jobs: BTreeMap<String, BTreeMap<String, bool>>,
    }
    let source = "stonehearth_ace:jobs:geomancer:helper_recipes";
    let helpers: Helpers = registry.definition(vfs, source)?;
    let mut ids = Vec::new();
    for (job, recipes) in helpers.jobs {
        for (entry, enabled) in recipes {
            if !enabled { continue; }
            let (_, key) = pair(&entry).ok_or_else(|| AssetError::Definition(lang::trf(
                "assets.vanilla.recipe_keys_lack_classification_labelling", &[format_args!("{source}"), format_args!("{entry}")],
            )))?;
            ids.push(super::recipe_id(&job, key));
        }
    }
    check_grants(source, &ids)?;
    Ok(ids)
}

//扩展职业的编号带有命名空间，同一次奖励不重复发放。
pub(in crate::vanilla) fn check_grants(source: &str, ids: &[String]) -> Result<()> {
    if ids.is_empty() {
        return Err(AssetError::Definition(lang::trf("assets.vanilla.list_recipes_empty", &[format_args!("{source}")])));
    }
    let mut seen = HashSet::with_capacity(ids.len());
    for id in ids {
        let short = id.split_once(":jobs:").filter(|(ns, _)| !ns.is_empty() && !ns.contains(':') && !ns.contains(char::is_whitespace))
            .map_or(id.as_str(), |(_, rest)| rest);
        if pair(short).is_none() {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.s_lack_valid_occupation_recipe", &[format_args!("{source}"), format_args!("{id}")])));
        }
        if !seen.insert(id) {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.repeatedly_awarded_recipe", &[format_args!("{source}"), format_args!("{id}")])));
        }
    }
    Ok(())
}

//城镇祝福按职业列出“分类:配方”，扩展职业保留自己的命名空间。
pub(in crate::vanilla) fn town_recipes(reader: &super::super::treasure::TableReader<'_>, source: &str) -> Result<Vec<String>> {
    let jobs: BTreeMap<String, Vec<String>> = reader.registry.definition(reader.vfs, source)?;
    let mut ids = Vec::new();
    for (job, entries) in jobs {
        for entry in entries {
            let (_, key) = pair(&entry).ok_or_else(|| AssetError::Definition(lang::trf(
                "assets.vanilla.recipe_keys_lack_classification_labelling", &[format_args!("{source}"), format_args!("{entry}")],
            )))?;
            ids.push(super::recipe_id(&job, key));
        }
    }
    check_grants(source, &ids)?;
    Ok(ids)
}

//剧情提供职业别名和“分类:配方”，载入时转换成与工坊目录相同的编号。
pub(in crate::vanilla) fn recipe_grants(info: &Value, source: &str) -> Result<Vec<String>> {
    let job = info["job"].as_str().filter(|s| s.split_once(":jobs:").is_some_and(|(ns, job)|
        !ns.is_empty() && !ns.contains(':') && !job.is_empty() && !job.contains(':')))
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.unlocked_job_invalid", &[format_args!("{source}")])))?;
    let raw = &info["recipe_key"];
    let rows = raw.as_array().map(Vec::as_slice).unwrap_or_else(|| std::slice::from_ref(raw));
    let mut ids = Vec::with_capacity(rows.len());
    for row in rows {
        let (_, key) = row.as_str().and_then(pair)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.recipe_keys_lack_classification_labelling", &[format_args!("{source}"), format_args!("{row}")])))?;
        ids.push(super::recipe_id(job, key));
    }
    check_grants(source, &ids)?;
    Ok(ids)
}

//一次授予单张配方的剧情会按该编号判断是否已经领取。
pub(in crate::vanilla) fn recipe_grant(info: &Value, source: &str) -> Result<String> {
    let mut grants = recipe_grants(info, source)?;
    if grants.len() != 1 {
        return Err(AssetError::Definition(lang::trf("assets.vanilla.we_need_recipe_actually_chang", &[format_args!("{source}"), format_args!("{}", grants.len())])));
    }
    Ok(grants.remove(0))
}
