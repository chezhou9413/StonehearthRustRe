use crate::i18n as lang;
use serde::{Deserialize, Serialize};
use super::{dialog, hours, invalid, range, scene, AssetError, Dialog, GmArcDef, Result, TableReader, Value};
use crate::defs::ResourceId;
use crate::vanilla::{JobCatalog, crops_ecology::AttrDistribution};

//两次邀请使用同一族群的姓名库，职业、等级和初始装备分别读取。
#[derive(Clone, Debug, Serialize)]
pub struct Recruit {
    pub job: String,
    pub level: u8,
    pub allowed_jobs: Vec<String>,
    pub gear: Vec<ResourceId>,
    pub attributes: AttrDistribution,
    pub title: String,
}

//净化时优先替换已经摆放的物体，没有部署时改发可搬运的成品。
#[derive(Clone, Debug, Serialize)]
pub struct Replacement {
    pub old: ResourceId,
    pub new: ResourceId,
    pub effect: String,
    pub switch_seconds: f32,
}

//泰坦胜利、弟子来投和友谊之锣的定期邀请使用独立的对话。
#[derive(Clone, Debug, Serialize)]
pub struct Recruitment {
    pub victory: Dialog,
    pub cleanse: Replacement,
    pub monument: Replacement,
    pub disciple_hours: f32,
    pub disciple_dialog: Dialog,
    pub disciple: Recruit,
    pub interval_hours: f32,
    pub prompt: Dialog,
    pub immigrant: Recruit,
    pub male: Vec<String>,
    pub female: Vec<String>,
    pub surnames: Vec<String>,
}

//保留加入事件中的标识，装载时检查人口表、职业和装备。
#[derive(Deserialize)]
struct Arrival {
    population: String,
    role: String,
    job: String,
    level: u8,
    allowed_jobs: Vec<String>,
    #[serde(default)]
    equipment: Vec<String>,
    notification_title: String,
    attribute_distribution_override: Value,
}

impl Arrival {
    //解析战役指定的外来居民。
    fn read(arc: &GmArcDef, key: &str) -> Result<Self> {
        serde_json::from_value(scene(arc, key)?["add_citizen_info"].clone())
            .map_err(|e| AssetError::Definition(lang::trf("assets.vanilla.definition_foreign_resident_invalid", &[format_args!("{key}"), format_args!("{e}")])))
    }

    //属性上下限和额外点数必须能一起分配完。
    fn compile(self, reader: &TableReader<'_>, jobs: &JobCatalog) -> Result<Recruit> {
        let def = jobs.get(0, &self.job).ok_or_else(|| invalid(&self.job))?;
        if self.level == 0 || self.level > def.max_level.max(1) || !self.allowed_jobs.contains(&self.job) {
            return Err(invalid(&self.job));
        }
        for alias in &self.allowed_jobs {
            if jobs.get(0, alias).is_none() { return Err(invalid(alias)); }
        }
        let gear = self.equipment.iter().map(|uri| {
            reader.resources.find(uri).filter(|&id| reader.resources.get(id).meta.equipment.is_some())
                .ok_or_else(|| invalid(uri))
        }).collect::<Result<_>>()?;
        let limits = &self.attribute_distribution_override["point_limits"];
        let [allocated_min, allocated_max] = range::<u8>(&self.attribute_distribution_override["allocated_points"], "allocated_points")?;
        let [mind_min, mind_max] = range::<u8>(&limits["mind"], "point_limits.mind")?;
        let [body_min, body_max] = range::<u8>(&limits["body"], "point_limits.body")?;
        let [spirit_min, spirit_max] = range::<u8>(&limits["spirit"], "point_limits.spirit")?;
        let capacity = u16::from(mind_max - mind_min) + u16::from(body_max - body_min) + u16::from(spirit_max - spirit_min);
        if u16::from(allocated_max) > capacity { return Err(invalid("attribute_distribution_override")); }
        Ok(Recruit {
            job: self.job, level: self.level, allowed_jobs: self.allowed_jobs, gear, title: self.notification_title,
            attributes: AttrDistribution { allocated_min, allocated_max, mind_min, mind_max, body_min, body_max, spirit_min, spirit_max },
        })
    }
}

impl Replacement {
    //脚本的两端都要能被仓储和摆放系统识别。
    fn load(arc: &GmArcDef, reader: &TableReader<'_>, key: &str) -> Result<Self> {
        let data = &scene(arc, key)?["script_info"]["data"];
        let item = |field: &str| {
            let uri = data[field].as_str().ok_or_else(|| invalid(key))?;
            reader.resources.find(uri).filter(|&id| reader.resources.get(id).meta.furniture.is_some())
                .ok_or_else(|| invalid(uri))
        };
        let effect = data["effect"].as_str().ok_or_else(|| invalid(key))?;
        let doc = reader.registry.load_merged_json(reader.vfs, effect)?;
        let switch = doc["tracks"].as_object().and_then(|tracks| tracks.values()
            .find(|track| track["type"] == "trigger_effect" && track["info"]["event"] == "switch"))
            .and_then(|track| track["start_time"].as_u64()).ok_or_else(|| invalid(effect))?;
        Ok(Self {
            old: item("old_uri")?, new: item("new_uri")?, effect: effect.into(), switch_seconds: switch as f32 / 1000.0,
        })
    }
}

//姓名使用人口表的原次序和重复权重。
fn names(v: &Value, key: &str) -> Result<Vec<String>> {
    let list: Vec<String> = serde_json::from_value(v.clone()).map_err(|_| invalid(key))?;
    if list.is_empty() || list.iter().any(String::is_empty) { return Err(invalid(key)); }
    Ok(list)
}

impl Recruitment {
    //常驻邀请要求净化后的锣和人口空位，弟子来信只监听泰坦被击败的事件。
    pub(super) fn load(arc: &GmArcDef, titan: &GmArcDef, reader: &TableReader<'_>, jobs: &JobCatalog) -> Result<Self> {
        let disciple = Arrival::read(arc, "grant_orc_citizen")?;
        let immigrant = Arrival::read(arc, "grant_recurring_orc_citizen")?;
        if disciple.role != "orc" || disciple.role != immigrant.role || disciple.population != immigrant.population {
            return Err(invalid("old_khan.add_citizen_info.population"));
        }
        let population = reader.registry.load_merged_json(reader.vfs, &disciple.population)?;
        let role = &population["roles"][&disciple.role];
        let cleanse = Replacement::load(titan, reader, "cleanse_orc_gong")?;
        let generator = &scene(arc, "recurring_orc_citizen_generator")?["generator_info"];
        let entry = generator["spawn_edge"].as_str().ok_or_else(|| invalid("recurring_orc_citizen_generator.spawn_edge"))?;
        let offer = scene(arc, entry)?;
        let tests = &offer["can_start"]["all_tests"];
        let gong = &tests["orc_gong_deployed"];
        if gong["item"] != "exists_in_world" || gong["uri"].as_str().and_then(|s| reader.resources.find(s)) != Some(cleanse.new)
            || tests["citizen_cap_check"]["item"] != "reached_citizen_cap" {
            return Err(invalid("prompt_for_recurring_orc_citizen.can_start"));
        }
        let event = scene(arc, "wait_for_titan_killed")?;
        if event["wait_for_event_info"]["event"] != "stonehearth:titan_killed" {
            return Err(invalid("wait_for_titan_killed"));
        }
        let wait = scene(arc, event["out_edge"].as_str().ok_or_else(|| invalid("wait_for_titan_killed.out_edge"))?)?;
        let dialog_key = wait["out_edge"].as_str().ok_or_else(|| invalid("wait_before_titan_defeated_dialog.out_edge"))?;
        Ok(Self {
            victory: dialog(scene(titan, "end_dialog")?, "titan_gary.end_dialog")?,
            cleanse, monument: Replacement::load(titan, reader, "change_arbalest_to_monument_form")?,
            disciple_hours: hours(&wait["wait_info"]["duration"], "wait_before_titan_defeated_dialog")?,
            disciple_dialog: dialog(scene(arc, dialog_key)?, dialog_key)?,
            disciple: disciple.compile(reader, jobs)?,
            interval_hours: hours(&generator["delay"], "recurring_orc_citizen_generator.delay")?,
            prompt: dialog(offer, entry)?, immigrant: immigrant.compile(reader, jobs)?,
            male: names(&role["male"]["given_names"], "orc.male.given_names")?,
            female: names(&role["female"]["given_names"], "orc.female.given_names")?,
            surnames: names(&role["surnames"], "orc.surnames")?,
        })
    }
}
