use serde::Serialize;
use serde_json::Value;
use sh_assets::{i18n::resolve_text, manifest::ModRegistry, vfs::ModVfs};
use std::{collections::{BTreeMap, BTreeSet}, path::Path};

//记录每项合并后的实际值和读入文件链。页面不需要访问原始文件系统。
#[derive(Serialize)]
pub struct Entry {
    id: String,
    kind: &'static str,
    title: String,
    path: String,
    sources: Vec<String>,
    doc: Value,
}

#[derive(Serialize)]
pub struct Catalog {
    pub entries: Vec<Entry>,
    pub errors: Vec<(String, String)>,
    aliases: BTreeSet<String>,
    packages: Vec<String>,
    kingdoms: BTreeMap<String, String>,
    quality: sh_assets::modifiers::Quality,
}

//用组件和定义类型分类，不把动画帧、网格或音轨写进工作台。
fn kind(id: &str, path: &str, doc: &Value) -> Option<&'static str> {
    let data = &doc["entity_data"];
    let parts = &doc["components"];
    Some(if doc["type"] == "recipe" { "配方" }
        else if doc["type"] == "job" { "职业" }
        else if doc["type"] == "buff" { "状态" }
        else if doc["type"] == "monster_tuning" { "敌人" }
        else if parts["stonehearth:siege_weapon"].is_object() { "机关" }
        else if data["stonehearth:combat:weapon_data"].is_object() { "武器" }
        else if parts["stonehearth:storage"].is_object() { "箱柜" }
        else if parts["stonehearth:equipment_piece"].is_object() { "装备" }
        else if data["stonehearth:food"].is_object() || data["stonehearth:food_container"].is_object() { "食物" }
        else if parts["stonehearth:workshop"].is_object() { "工位" }
        else if parts["stonehearth:entity_forms"].is_object() { "家具" }
        else if data["stonehearth:catalog"].is_object() { "实体" }
        else if id.starts_with("sh_core:") || path.starts_with("sh_core/data/defs/") { "规则" }
        else { return None })
}

//配方名和实体名来自同一套本地词典，原值仍保留在定义中。
fn title(doc: &Value, id: &str) -> String {
    for field in ["/entity_data/stonehearth:catalog/display_name", "/recipe_name", "/display_name", "/unit_info/display_name", "/name"] {
        if let Some(name) = doc.pointer(field).and_then(Value::as_str).filter(|v| !v.is_empty()) {
            return resolve_text(name);
        }
    }
    id.rsplit(['/', ':']).next().unwrap().trim_end_matches(".json").to_owned()
}

//同一实际文件只收录一个编辑入口。所有别名仍可参与引用校验。
pub fn collect(registry: &ModRegistry, vfs: &ModVfs) -> Catalog {
    let packages: Vec<_> = registry.summaries().iter().map(|m| m.namespace.clone()).collect();
    let mut out = Catalog {
        entries: Vec::new(), errors: Vec::new(), aliases: BTreeSet::new(), packages,
        kingdoms: BTreeMap::new(), quality: Default::default(),
    };
    for id in ["stonehearth:kingdoms:ascendancy", "rayyas_children:kingdoms:rayyas_children", "northern_alliance:kingdoms:northern_alliance"] {
        match registry.load_merged_json(vfs, id) {
            Ok(doc) => { out.kingdoms.insert(id.into(), title(&doc, id)); }
            Err(e) => out.errors.push((id.into(), e.to_string())),
        }
    }
    for path in registry.summaries().iter().filter_map(|p| p.kingdom_defs.as_deref()) {
        match registry.load_merged_json(vfs, path) {
            Ok(Value::Array(rows)) => for row in rows {
                if let (Some(id), Some(name)) = (row["id"].as_str(), row["name"].as_str()) {
                    out.kingdoms.insert(id.into(), resolve_text(name));
                } else {
                    out.errors.push((path.into(), "王国缺少名称或标识".into()));
                }
            },
            Ok(_) => out.errors.push((path.into(), "王国清单应为数组".into())),
            Err(e) => out.errors.push((path.into(), e.to_string())),
        }
    }
    let mut files = BTreeMap::new();
    let mut names: Vec<_> = registry.aliases_iter().map(|(alias, _)| alias).collect();
    names.sort_unstable();
    for id in names {
        let resolved = match registry.resolve_uri(id, "") {
            Ok(p) => p,
            Err(e) => { out.errors.push((id.into(), e.to_string())); continue; }
        };
        if Path::new(&resolved).extension().is_some_and(|ext| ext != "json") { continue; }
        let file = registry.entity_json_path_in(vfs, &resolved);
        if ["/animations/", "/effects/", "/rigs/", "/saved_objects/", "/icons/"].iter().any(|p| file.contains(p)) {
            continue;
        }
        if !vfs.contains_file(&file) {
            if file.contains("/entities/") || file.contains("/jobs/") || id.starts_with("sh_core:") {
                out.errors.push((id.into(), format!("找不到 {}", file)));
            }
            continue;
        }
        out.aliases.insert(id.to_owned());
        files.entry(file.into_owned()).or_insert_with(|| id.to_owned());
    }
    for ns in &out.packages {
        //许多配方和调校表只有文件路径，并未在清单中单独注册。
        for dir in ["jobs", "recipes", "data/monster_tuning", "data/buffs"] {
            for file in vfs.list_files(ns, dir, "json") {
                if file.ends_with("_recipe.json") || file.ends_with("_description.json") || dir != "jobs" {
                    files.entry(file.clone()).or_insert(file);
                }
            }
        }
    }
    for (path, id) in files {
        let mut sources = Vec::new();
        let doc = match registry.load_json_sources(vfs, &id, &mut sources) {
            Ok(doc) => doc,
            Err(e) => { out.errors.push((id, format!("{path}，{e}"))); continue; }
        };
        let Some(kind) = kind(&id, &path, &doc) else { continue };
        let sources = sources.into_iter().map(|(file, _)| file).collect();
        out.entries.push(Entry { title: title(&doc, &id), id, path, kind, sources, doc });
    }
    out
}
