use crate::i18n as lang;
use std::{collections::BTreeMap, fs, path::{Component, Path}};
use serde::{Deserialize, Serialize};
use crate::mod_manager::{DiscoveredMod, ModConfig, ModIssue, ModIssueSeverity};
use super::{invalid, load::{package_file, stamp}, Result};

//仅由源码补丁工具在构建客户端与独立服务端时写入。
pub const BUILD: Option<&str> = option_env!("SH_SOURCE_STAMP");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase { Prefix, Postfix, Replace, Fields, Variants, Methods, Statement }

//磁盘上的 body 是当前模组中的文件名，加载后替换为文件内容。
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    pub id: String,
    pub file: String,
    pub function: String,
    pub phase: Phase,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub anchor: Option<String>,
    #[serde(default)] pub priority: i32,
    #[serde(default)] pub before: Vec<String>,
    #[serde(default)] pub after: Vec<String>,
}

//按最终启用顺序读取模组，主程序和编译工具都用此顺序生成校验值。
pub fn collect(discovered: &[DiscoveredMod], cfg: &ModConfig) -> Result<(Vec<Patch>, String)> {
    let mut patches = Vec::new();
    let mut targets = BTreeMap::new();
    for ns in &cfg.active_order {
        let Some(m) = discovered.iter().find(|m| m.namespace == *ns && m.source_patches) else { continue };
        if !cfg.trusted_native.contains(ns) {
            return Err(invalid(lang::trf("assets.native.source_patch_needs_trust_original", &[format_args!("{ns}")])));
        }
        let read = |file: &str, ext: &str| {
            let path = package_file(&m.source_path, file, ext)?;
            fs::read_to_string(&path).map_err(|e| invalid(lang::trf("assets.native.load_failed", &[format_args!("{}", path.display()), format_args!("{e}")])))
        };
        let json = read("data/rust_patches.json", "json")?;
        let entries: Vec<Patch> = serde_json::from_str(json.trim_start_matches('\u{feff}'))
            .map_err(|e| invalid(lang::trf("assets.native.other_organiser", &[format_args!("{ns}"), format_args!("{e}")])))?;
        if entries.is_empty() { return Err(invalid(lang::trf("assets.native.source_patch_declared", &[format_args!("{ns}")]))); }
        for mut p in entries {
            p.file = p.file.replace('\\', "/");
            p.function.retain(|c| !c.is_whitespace());
            let file = Path::new(&p.file);
            if !p.id.starts_with(&format!("{ns}:")) || p.id.len() == ns.len()+1 || p.function.is_empty()
                || !p.file.starts_with("crates/") || !p.file.ends_with(".rs") || p.file.contains(':')
                || !file.components().all(|c| matches!(c, Component::Normal(_)))
                || p.file.split('/').any(|s| s.is_empty() || s == ".") {
                return Err(invalid(lang::trf("assets.native.invalid_source_patch_file_function", &[format_args!("{ns}"), format_args!("{}", p.id)])));
            }
            if (p.phase == Phase::Statement) != p.anchor.is_some() || p.anchor.as_ref().is_some_and(|a| a.trim().is_empty()) {
                return Err(invalid(lang::trf("patch.invalid_anchor", &[format_args!("{}", p.id)])));
            }
            if p.phase == Phase::Replace && !(p.before.is_empty() && p.after.is_empty()) {
                return Err(invalid(lang::trf("assets.native.replace_exclusive_ownership_sorting_constraints", &[format_args!("{}", p.id)])));
            }
            if targets.insert(p.id.clone(), (p.file.clone(), p.function.clone(), p.phase)).is_some() {
                return Err(invalid(lang::trf("assets.native.source_patch_id_repeat", &[format_args!("{}", p.id)])));
            }
            p.body = read(&p.body, "rs")?.trim_start_matches('\u{feff}').to_owned();
            patches.push(p);
        }
    }
    for p in &patches {
        for other in p.before.iter().chain(&p.after) {
            if !other.contains(':') || targets.get(other).is_some_and(|t| t != &targets[&p.id]) {
                return Err(invalid(lang::trf("assets.native.reference_lack_naming_space_common", &[format_args!("{}", p.id), format_args!("{other}")])));
            }
        }
    }
    let raw = serde_json::to_vec(&patches).map_err(|e| invalid(e.to_string()))?;
    Ok((patches, format!("{:016x}", stamp(0xcbf29ce484222325, &raw))))
}

//普通版可先配置启用顺序。定制版必须与编入程序的补丁内容和顺序吻合。
pub(crate) fn check_build(discovered: &[DiscoveredMod], cfg: &ModConfig, issues: &mut Vec<ModIssue>) -> Result<()> {
    if let Some(expected) = BUILD {
        if collect(discovered, cfg)?.1 != expected {
            return Err(invalid(lang::tr("assets.native.source_patch_order_changed_please")));
        }
    } else {
        for m in discovered.iter().filter(|m| m.source_patches && cfg.active_order.contains(&m.namespace)) {
            issues.push(ModIssue { severity: ModIssueSeverity::Warning, mod_ns: m.namespace.clone(),
                message: lang::trf("assets.native.source_patches_have_compiled_please", &[format_args!("{}", m.namespace)]) });
        }
    }
    Ok(())
}
