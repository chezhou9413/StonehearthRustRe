use super::{BTreeMap, Entry, HashMap, LocaleBundle, ModVfs, Path, Read, Value, flatten_json_entries, read_locale_files, store, text::label_key, trf};
use crate::mod_manager::DiscoveredMod;

type Previews = BTreeMap<String, HashMap<String, Entry>>;

//重新扫描只更新清单预览，已挂载包和玩家词典始终优先。
pub fn refresh_mod_info(discovered: &[DiscoveredMod], vfs: &ModVfs) {
    let preview = read(discovered, vfs);
    merge(preview, &mut store().write().unwrap().locales);
}

//禁用包不注册新的游戏语言，移除包后清理过期的预览。
pub(super) fn merge(mut preview: Previews, out: &mut BTreeMap<String, LocaleBundle>) {
    for (code, bundle) in out {
        bundle.preview = preview.remove(code).unwrap_or_default();
    }
}

//与正式词典相同，点分键可直接写在对象中，也可使用嵌套对象或数组。
fn field<'a>(mut node: &'a Value, mut path: &str) -> Option<&'a Value> {
    loop {
        if let Some(value) = node.get(path) { return Some(value); }
        let (key, tail) = path.split_once('.').unwrap_or((path, ""));
        node = if let Some(items) = node.as_array() {
            items.get(key.parse::<usize>().ok()?)?
        } else {
            node.get(key)?
        };
        if tail.is_empty() { return Some(node); }
        path = tail;
    }
}

//只跟随本包别名，已访问的键同时截断循环引用。
fn collect_label(doc: &Value, prefix: &str, key: &str, dict: &mut HashMap<String, Entry>) {
    let mut current = std::borrow::Cow::Borrowed(key);
    while let Some(relative) = current.strip_prefix(prefix) {
        if dict.contains_key(current.as_ref()) { break; }
        let Some(value) = field(doc, relative) else { break };
        let Some(text) = value.as_str() else { break };
        flatten_json_entries(&current, value, dict);
        let Some(alias) = label_key(text) else { break };
        current = alias;
    }
}

//只收录清单名称、作者、说明引用的本包词条，不挂载资源或执行原生代码。
pub(super) fn read(discovered: &[DiscoveredMod], vfs: &ModVfs) -> Previews {
    let mut out = Previews::new();
    for item in discovered {
        if item.parse_error.is_some() || vfs.mounted_packs().iter().any(|p| p.namespace == item.namespace) {
            continue;
        }
        let prefix = format!("{}.", item.namespace);
        let keys: Vec<_> = [&item.display_name, &item.author, &item.description].into_iter()
            .filter_map(|raw| label_key(raw))
            .filter(|key| key.starts_with(&prefix))
            .collect();
        if keys.is_empty() { continue; }
        let mut add = |stem: &str, text: &str, path: &Path| {
            match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
                Ok(doc) => {
                    let code = doc["_meta"]["code"].as_str().unwrap_or(stem);
                    let dict = out.entry(code.to_owned()).or_default();
                    for key in &keys {
                        collect_label(&doc, &prefix, key, dict);
                    }
                }
                Err(e) => log::warn!("{}", trf("assets.i18n.dictionary_format_error", &[format_args!("{}", path.display()), format_args!("{e}")])),
            }
        };
        if item.is_smod {
            if let Err(e) = archive(&item.source_path, &mut add) {
                log::warn!("{}", trf("assets.i18n.unable_read_dictionary", &[format_args!("{}", item.source_path.display()), format_args!("{e}")]));
            }
        } else {
            read_locale_files(&item.source_path.join("locales"), add);
        }
    }
    out
}

//与清单扫描相同，归档可以直接包含文件，也可以用包名作为外层目录。
fn archive(path: &Path, mut add: impl FnMut(&str, &str, &Path)) -> zip::result::ZipResult<()> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let nested = format!("{}/locales/", path.file_stem().unwrap().to_string_lossy().to_ascii_lowercase());
    for i in 0..zip.len() {
        let name = zip.name_for_index(i).unwrap()?.replace('\\', "/");
        let Some(rel) = name.strip_prefix("locales/").or_else(|| name.strip_prefix(&nested)) else { continue };
        let Some(stem) = rel.strip_suffix(".json") else { continue };
        if stem.contains('/') || stem == "supported_languages" { continue; }
        let mut text = String::new();
        zip.by_index(i)?.read_to_string(&mut text)?;
        add(stem, &text, Path::new(&name));
    }
    Ok(())
}
