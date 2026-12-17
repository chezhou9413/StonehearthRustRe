use std::collections::HashSet;

use serde_json::Value;

use crate::error::{AssetError, Result};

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
