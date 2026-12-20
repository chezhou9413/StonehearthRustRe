use crate::i18n as lang;
use std::collections::BTreeMap;

use serde_json::Value;

use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//保留原始语言键，服务端决定选哪句，客户端按显示语言取文本。
#[derive(Clone, Debug)]
pub struct JournalActivity {
    pub title: String,
    pub lines: BTreeMap<String, Vec<String>>,
    pub chance: u8,
    pub generic_weights: BTreeMap<String, u32>,
}

//从日志索引提取触发事件、个性组和各王国的导师名。
#[derive(Default, Clone, Debug)]
pub struct JournalCatalog {
    pub personalities: Vec<String>,
    pub teachers: BTreeMap<String, String>,
    pub activities: BTreeMap<String, JournalActivity>,
}

impl JournalCatalog {
    //从活动定义读取触发概率和通用句权重，替换词在显示时填入。
    pub fn load(vfs: &ModVfs, registry: &ModRegistry) -> Self {
        let mut out = Self::default();
        let read = |path: &str| registry.load_merged_json(vfs, path)
            .map_err(|e| log::error!("{}", lang::trf("assets.vanilla.read_original_log_failed", &[format_args!("{path}"), format_args!("{e}")])));
        let Ok(types) = read("stonehearth/data/personality/personality_types.json") else { return out; };
        out.personalities = strings(&types["personalities"]).collect();
        let Ok(index) = read("stonehearth/data/personality/all_logs.json") else { return out; };
        for uri in strings(&index["general"]) {
            let Ok(doc) = read(&uri) else { continue; };
            if let Some(names) = doc.pointer("/substitution_table/keys/teacher/entries").and_then(Value::as_object) {
                for (kingdom, name) in names {
                    if let Some(s) = name.as_str() {
                        out.teachers.insert(kingdom.clone(), s.to_owned());
                    }
                }
            }
            let Some(activities) = doc["activities"].as_object() else { continue; };
            for data in activities.values() {
                let Some(groups) = data["logs_by_personality"].as_object() else { continue; };
                let mut lines = BTreeMap::new();
                let mut generic_weights = BTreeMap::new();
                for (group, log) in groups {
                    if let Some(weight) = log["generic_log_weight"].as_u64() {
                        generic_weights.insert(group.clone(), weight as u32);
                    }
                    let mut variants: Vec<_> = strings(&log["logs"]).collect();
                    if let Some(extra) = log["logs_with_substitution"].as_object() {
                        for sub in extra.values() {
                            variants.extend(strings(&sub["entries"]));
                        }
                    }
                    if !variants.is_empty() { lines.insert(group.clone(), variants); }
                }
                let title = data["text"].as_str().unwrap_or_default().to_owned();
                if let Some(triggers) = data["trigger_policy"].as_array() {
                    for trigger in triggers {
                        if let Some(id) = trigger["trigger_id"].as_str() {
                            let chance = trigger["probability"].as_u64().unwrap_or(100) as u8;
                            out.activities.insert(id.to_owned(), JournalActivity {
                                title: title.clone(), lines: lines.clone(), chance, generic_weights: generic_weights.clone(),
                            });
                        }
                    }
                }
            }
        }
        out
    }
}

//依次读取语言键或索引中的活动地址。
fn strings(value: &Value) -> impl Iterator<Item = String> + '_ {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned)
}
