use std::collections::{HashMap, HashSet};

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
            Err(AssetError::Definition(format!("{source} 授予的配方 {key} 不在对应王国的工坊目录中")))
        };
        for (index, town) in self.town_trials.iter().enumerate() {
            let kingdom = 1 << index;
            for key in &town.monument_recipes {
                check(&town.kingdom, kingdom, key)?;
            }
            for trial in town.trials.iter().flatten() {
                for key in &trial.recipes {
                    check(&trial.scene, kingdom, key)?;
                }
            }
        }
        let workshop = &self.constants.workshop.settings;
        for (source, recipes) in [("琥珀石氏族", &self.amberstone.shared_recipes),
            ("地质师", &workshop.geomancer_unlocks), ("泰坦防护", &workshop.titan_ward_unlocks)] {
            for key in recipes { check(source, u8::MAX, key)?; }
        }
        for (kingdom, partnership) in &self.amberstone.partnerships {
            for key in &partnership.recipes { check(kingdom, u8::MAX, key)?; }
        }
        for challenge in self.orc_war.challenges.values() {
            if let Some((key, _)) = &challenge.unlock { check("兽人战役", u8::MAX, key)?; }
        }
        check("哥布林战役", u8::MAX, &self.tribute.aftermath.recipe)
    }
}

//职业和分类标识都必须有且只有两段，空段不能充当通配符。
fn pair(raw: &str) -> Option<(&str, &str)> {
    let (prefix, key) = raw.split_once(':')?;
    (!prefix.is_empty() && !key.is_empty() && !key.contains(':') && !raw.contains(char::is_whitespace))
        .then_some((prefix, key))
}

//核心包直接使用工坊中的“职业:配方”编号，同一次奖励不重复发放。
pub(in crate::vanilla) fn check_grants(source: &str, ids: &[String]) -> Result<()> {
    if ids.is_empty() {
        return Err(AssetError::Definition(format!("{source} 的配方列表为空")));
    }
    let mut seen = HashSet::with_capacity(ids.len());
    for id in ids {
        if pair(id).is_none() {
            return Err(AssetError::Definition(format!("{source} 的 {id} 缺少有效的职业或配方键")));
        }
        if !seen.insert(id) {
            return Err(AssetError::Definition(format!("{source} 重复授予了配方 {id}")));
        }
    }
    Ok(())
}

//剧情提供职业别名和“分类:配方”，载入时转换成与工坊目录相同的编号。
pub(in crate::vanilla) fn recipe_grants(info: &Value, source: &str) -> Result<Vec<String>> {
    let job = info["job"].as_str().and_then(|s| s.split_once(":jobs:"))
        .filter(|(ns, job)| !ns.is_empty() && !ns.contains(':') && !job.is_empty() && !job.contains(':'))
        .map(|(_, job)| job)
        .ok_or_else(|| AssetError::Definition(format!("{source} 的解锁职业 job 无效")))?;
    let raw = &info["recipe_key"];
    let rows = raw.as_array().map(Vec::as_slice).unwrap_or_else(|| std::slice::from_ref(raw));
    let mut ids = Vec::with_capacity(rows.len());
    for row in rows {
        let (_, key) = row.as_str().and_then(pair)
            .ok_or_else(|| AssetError::Definition(format!("{source} 的配方键 {row} 缺少分类或标识")))?;
        ids.push(format!("{job}:{key}"));
    }
    check_grants(source, &ids)?;
    Ok(ids)
}

//一次授予单张配方的剧情会按该编号判断是否已经领取。
pub(in crate::vanilla) fn recipe_grant(info: &Value, source: &str) -> Result<String> {
    let mut grants = recipe_grants(info, source)?;
    if grants.len() != 1 {
        return Err(AssetError::Definition(format!("{source} 需要一张配方，实际有 {} 张", grants.len())));
    }
    Ok(grants.remove(0))
}
