use super::{BTreeMap, LocaleBundle, ModVfs, Path, Read, Value, flatten_json_entries, read_locale_files, store, trf};
use crate::mod_manager::DiscoveredMod;

//预览未启用的模组时跳过正文词条，不挂载资源或执行原生代码。
#[derive(serde::Deserialize)]
struct Preview {
    #[serde(default)]
    _meta: Value,
    #[serde(default)]
    info: Value,
}

//重新扫描后让刚放入目录的模组也能显示本地化说明，保留玩家覆盖。
pub fn refresh_mod_info(discovered: &[DiscoveredMod], vfs: &ModVfs) {
    let preview = read(discovered, vfs);
    let mut guard = store().write().unwrap();
    for (code, dict) in preview {
        if let Some(bundle) = guard.locales.get_mut(&code) {
            for (key, value) in dict.entries {
                bundle.entries.entry(key).or_insert(value);
            }
        }
    }
}

//禁用包的词典不注册新的游戏语言，只有已加载的语言可以显示预览。
pub(super) fn merge(preview: BTreeMap<String, LocaleBundle>, out: &mut BTreeMap<String, LocaleBundle>) {
    for (code, dict) in preview {
        if let Some(bundle) = out.get_mut(&code) {
            bundle.entries.extend(dict.entries);
        }
    }
}

//只允许清单使用自身命名空间中的 info 字段。
pub(super) fn read(discovered: &[DiscoveredMod], vfs: &ModVfs) -> BTreeMap<String, LocaleBundle> {
    let mut out = BTreeMap::<String, LocaleBundle>::new();
    for item in discovered {
        if item.parse_error.is_some() || vfs.mounted_packs().iter().any(|p| p.namespace == item.namespace)
            || ![&item.display_name, &item.author, &item.description].iter().any(|s| s.starts_with("i18n(")) {
            continue;
        }
        let prefix = format!("{}.info", item.namespace);
        let mut add = |stem: &str, text: &str, path: &Path| {
            match serde_json::from_str::<Preview>(text.trim_start_matches('\u{feff}')) {
                Ok(preview) => {
                    let code = preview._meta["code"].as_str().unwrap_or(stem);
                    let dict = out.entry(code.to_owned()).or_default();
                    flatten_json_entries(&prefix, &preview.info, &mut dict.entries);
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
