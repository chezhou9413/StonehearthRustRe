use crate::i18n as lang;
use std::collections::HashMap;

use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::i18n::resolve_text;
use crate::manifest::ModRegistry;
use crate::vanilla::constants::parse_duration_hours;
use crate::vfs::ModVfs;

//特质的互斥条件、职业倾向和属性修正。
#[derive(Debug, Clone)]
pub struct VanillaTraitDef {
    pub uri: String,
    pub group: String,
    pub display_name: String,
    pub description: String,
    pub icon_path: Option<String>,
    pub excludes: Vec<String>,
    pub baseline_happiness_add: f32,
    pub pressure_add: f32,
    pub speed_multiplier: f32,
    pub speed_modifier: f32,
    pub passion_job: Option<String>,
    pub fixed_subjects: Vec<(String, i8)>,
    pub immigration_only: bool,
    pub assignment_only: bool,
    pub companion: Option<String>,
    pub jokester: bool,
    pub social_loss: f32,
    pub watch_lights: bool,
    pub gender: Option<String>,
}

//想法编号按定义键排序，联机校验和模拟共用这份编号。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
pub struct ThoughtId(pub u16);

//居民想法的触发和心情数据。
#[derive(Debug, Clone)]
pub struct VanillaThoughtDef {
    pub id: ThoughtId,
    pub key: String,
    pub category: String,
    pub display_name: String,
    pub tooltip: String,
    pub happiness_delta: f32,
    pub duration_hours: Option<f32>,
    pub mutually_exclusive: bool,
    pub stackable: bool,
    pub max_stacks: u8,
    pub time_average: bool,
    pub averaging_period_hours: Option<f32>,
    pub max_threshold: Option<f32>,
    pub next_thought: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct TraitsAndThoughtsCatalog {
    pub traits: Vec<VanillaTraitDef>,
    trait_by_uri: HashMap<String, usize>,
    pub thoughts: Vec<VanillaThoughtDef>,
    thought_by_key: HashMap<String, ThoughtId>,
}

impl TraitsAndThoughtsCatalog {
    //职业倾向使用合并后的职业别名，任一王国可用即可。
    pub fn load(vfs: &ModVfs, registry: &ModRegistry, jobs: &super::jobs::JobCatalog, resources: &crate::defs::ResourceCatalog) -> Result<Self> {
        let mut out = Self::default();
        out.load_traits(vfs, registry, jobs, resources)?;
        out.load_thoughts(vfs, registry);
        Ok(out)
    }

    //特质按标识排序，保证抽取顺序和联机校验一致。
    fn load_traits(&mut self, vfs: &ModVfs, registry: &ModRegistry, jobs: &super::jobs::JobCatalog, resources: &crate::defs::ResourceCatalog) -> Result<()> {
        let doc = registry.load_merged_json(vfs, "stonehearth/data/traits/traits_index.json")?;
        let mut entries: Vec<(String, String, &Value)> = Vec::new();
        if let Some(groups) = doc.get("groups").and_then(|v| v.as_object()) {
            for (group_name, gval) in groups {
                if let Some(map) = gval.as_object() {
                    for (uri, tval) in map {
                        entries.push((group_name.clone(), uri.clone(), tval));
                    }
                }
            }
        }
        // 同时读取顶层独立 traits 表（17 个无组别独立特质）
        if let Some(standalone) = doc.get("traits").and_then(|v| v.as_object()) {
            for (uri, tval) in standalone {
                entries.push((String::new(), uri.clone(), tval));
            }
        }
        entries.sort_by(|a, b| a.1.cmp(&b.1));

        for (group, uri, entry_val) in entries {
            let Ok(resolved) = registry.resolve_uri(&uri, "") else {
                continue;
            };
            let base_path = registry.entity_json_path(&resolved).into_owned();
            let Ok(tdoc) = registry.load_merged_json(vfs, &uri) else {
                continue;
            };
            let mut display_name = tdoc
                .get("display_name")
                .and_then(|v| v.as_str())
                .map(resolve_text)
                .unwrap_or_else(|| uri.clone());
            let mut description = tdoc
                .get("description")
                .and_then(|v| v.as_str())
                .map(resolve_text)
                .unwrap_or_default();
            //名册阶段伴宠还未命名，使用物种和待填的居民姓名描述相遇经历。
            if description.contains("[name(i18n_data.savior)]")
                && let Some(id) = entry_val["companion"].as_str().and_then(|uri| resources.find(uri)) {
                description = lang::trf("ui.character_sheet.i_saved_one_once_they",
                    &[format_args!("[name(i18n_data.entity)]"), format_args!("{}", resources.get(id).display_name)]);
            }
            let icon_path = tdoc
                .get("icon")
                .and_then(|v| v.as_str())
                .and_then(|s| registry.resolve_uri(s, &base_path).ok())
                .filter(|p| vfs.contains_file(p));

            let mut excludes = Vec::new();
            if let Some(ex) = entry_val.get("excludes").and_then(|v| v.as_object()) {
                for (k, v) in ex {
                    if v.as_bool() == Some(true) {
                        excludes.push(k.clone());
                    }
                }
            }
            let modifier = |path: &str, multiplier: bool| -> Result<f32> {
                let Some(raw) = tdoc.pointer(path) else { return Ok(if multiplier { 1.0 } else { 0.0 }) };
                raw.as_f64().map(|n| n as f32).filter(|n| n.is_finite() && (!multiplier || *n > 0.0))
                    .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_limited_number_required_speed", &[format_args!("{uri}"), format_args!("{path}")])))
            };
            let baseline_happiness_add = modifier("/attribute_modifiers/baseline_happiness_modifier/add", false)?;
            let pressure_add = modifier("/attribute_modifiers/happiness_pressure_modifier/add", false)?;
            let speed_multiplier = modifier("/attribute_modifiers/speed/multiply", true)?;
            let speed_modifier = modifier("/data/speed_modifier", true)?;
            let passion_job = if let Some(raw) = tdoc.pointer("/data/job_uri") {
                let job = raw.as_str().and_then(|id| jobs.by_kingdom.iter().find_map(|book| book.get(id)))
                    .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.occupations_does_exist", &[format_args!("{uri}"), format_args!("{raw}")])))?;
                display_name = display_name.replace("[str(i18n_data.passion_job)]", &job.display_name);
                description = description.replace("[str(i18n_data.passion_job)]", &job.display_name);
                Some(job.job_alias.clone())
            } else { None };

            //普通居民的固定话题既有单项也有列表，暂时性态度仍交给居民的日常经历处理。
            let mut fixed_subjects = Vec::new();
            if let Some(overrides) = tdoc.get("subject_overrides") {
                let entries = overrides.as_array().map(Vec::as_slice).unwrap_or_else(|| std::slice::from_ref(overrides));
                for entry in entries {
                    if entry["permanent"] == true && entry["unvarying"] == true
                        && let Some(subject) = entry["subject"].as_str()
                        && let Some(sentiment) = entry["sentiment"].as_i64()
                    {
                        fixed_subjects.push((subject.to_owned(), sentiment as i8));
                    }
                }
            }
            let immigration_only = entry_val
                .get("immigration_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let gender = entry_val
                .get("gender")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            let idx = self.traits.len();
            self.trait_by_uri.insert(uri.clone(), idx);
            self.traits.push(VanillaTraitDef {
                uri,
                group,
                display_name,
                description,
                icon_path,
                excludes,
                baseline_happiness_add,
                pressure_add,
                speed_multiplier,
                speed_modifier,
                passion_job,
                fixed_subjects,
                immigration_only,
                assignment_only: entry_val["assignment_only"] == true,
                companion: entry_val["companion"].as_str().map(str::to_owned),
                jokester: entry_val["jokester"] == true,
                social_loss: entry_val["social_loss"].as_f64().unwrap_or(0.0) as f32,
                watch_lights: entry_val["watch_lights"] == true,
                gender,
            });
        }
        Ok(())
    }

    //联机摘要只比较玩法值，允许玩家使用不同语言和图标。
    pub(crate) fn simulation_data(&self) -> impl serde::Serialize + '_ {
        let traits = self.traits.iter().map(|t| (
            &t.uri, &t.group, &t.excludes, &t.gender, t.immigration_only, &t.passion_job,
            t.baseline_happiness_add, t.pressure_add, t.speed_multiplier, t.speed_modifier, &t.fixed_subjects,
            (t.assignment_only, &t.companion, t.jokester, t.social_loss, t.watch_lights),
        )).collect::<Vec<_>>();
        let thoughts = self.thoughts.iter().map(|t| (
            &t.key, t.happiness_delta, t.duration_hours, t.mutually_exclusive, t.stackable,
            t.max_stacks, t.time_average, t.averaging_period_hours, t.max_threshold, &t.next_thought,
        )).collect::<Vec<_>>();
        (traits, thoughts)
    }

    //想法与衰变链按稳定标识建立索引。
    fn load_thoughts(&mut self, vfs: &ModVfs, registry: &ModRegistry) {
        let Ok(doc) = registry.load_merged_json(vfs, "stonehearth/data/happiness/thoughts.json") else {
            return;
        };
        let Some(cats) = doc.get("thoughts").and_then(|v| v.as_object()) else {
            return;
        };
        let mut cat_names: Vec<&String> = cats.keys().collect();
        cat_names.sort();
        for cat_name in cat_names {
            //事件和后续想法都使用带命名空间的完整键。
            self.parse_thought_category(&format!("stonehearth:thoughts:{cat_name}"), &cats[cat_name]);
        }
    }

    //递归读取嵌套分类下的想法。
    fn parse_thought_category(&mut self, cat_prefix: &str, cat_val: &Value) {
        let Some(obj) = cat_val.as_object() else {
            return;
        };
        let mutually_exclusive = obj
            .get("mutually_exclusive")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let time_average = obj
            .get("time_average")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let averaging_period_hours = obj
            .get("averaging_period")
            .and_then(|v| v.as_str())
            .and_then(parse_duration_hours);

        for sub_key in ["values", "thresholds"] {
            let Some(map) = obj.get(sub_key).and_then(|v| v.as_object()) else {
                continue;
            };
            let mut item_keys: Vec<&String> = map.keys().collect();
            item_keys.sort();
            for ik in item_keys {
                let iv = &map[ik];
                let full_key = format!("{cat_prefix}:{ik}");
                let delta = iv.get("happiness_delta").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let duration_hours = iv
                    .get("duration")
                    .and_then(|v| v.as_str())
                    .and_then(parse_duration_hours);
                let display_name = iv
                    .get("display_name")
                    .and_then(|v| v.as_str())
                    .map(resolve_text)
                    .unwrap_or_else(|| full_key.clone());
                let tooltip = iv
                    .get("tooltip")
                    .and_then(|v| v.as_str())
                    .map(resolve_text)
                    .unwrap_or_default();
                let stackable = iv.get("stackable").and_then(|v| v.as_bool()).unwrap_or(false);
                let max_stacks = iv.get("max_stacks").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
                let max_threshold = iv.get("max_threshold").and_then(|v| v.as_f64()).map(|v| v as f32);
                let next_thought = iv.get("next_thought").and_then(|v| v.as_str()).map(|s| s.to_string());

                let id = ThoughtId(self.thoughts.len() as u16);
                self.thought_by_key.insert(full_key.clone(), id);
                self.thoughts.push(VanillaThoughtDef {
                    id,
                    key: full_key,
                    category: cat_prefix.to_string(),
                    display_name,
                    tooltip,
                    happiness_delta: delta,
                    duration_hours,
                    mutually_exclusive,
                    stackable,
                    max_stacks,
                    time_average,
                    averaging_period_hours,
                    max_threshold,
                    next_thought,
                });
            }
        }

        let mut nested_keys: Vec<&String> = obj.keys().collect();
        nested_keys.sort();
        for nk in nested_keys {
            if matches!(
                nk.as_str(),
                "values"
                    | "thresholds"
                    | "mutually_exclusive"
                    | "time_average"
                    | "averaging_period"
                    | "__comment"
            ) {
                continue;
            }
            if obj[nk].is_object() {
                let next_prefix = format!("{cat_prefix}:{nk}");
                self.parse_thought_category(&next_prefix, &obj[nk]);
            }
        }
    }

    pub fn get_trait(&self, uri: &str) -> Option<&VanillaTraitDef> {
        self.trait_by_uri.get(uri).map(|&i| &self.traits[i])
    }

    pub fn find_thought(&self, key: &str) -> Option<ThoughtId> {
        self.thought_by_key.get(key).copied()
    }

    pub fn get_thought(&self, id: ThoughtId) -> &VanillaThoughtDef {
        &self.thoughts[id.0 as usize]
    }
}
