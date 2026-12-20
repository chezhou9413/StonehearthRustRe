use crate::i18n::{self as lang, ExpectText as _};
use serde::{Deserialize, Serialize};
use super::{JobCatalog, Rules, TableReader, TraitsAndThoughtsCatalog};
use crate::error::{AssetError, Result};
use crate::vanilla::{GmCampaignDef, ThoughtId, constants::wait_hours, jobs::parse_modifier};

//空席位接受任意职业，限定席位按清单顺序分配。
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Seat {
    pub job: Option<String>,
    #[serde(default)]
    pub job_level: u8,
}

//外派计时保留固定时长和随机上限，返乡时按任务分别发奖。
#[derive(Clone, Debug, Serialize)]
pub struct Dispatch {
    pub seats: Vec<Seat>,
    pub hours: [f32; 2],
    pub xp: u32,
    pub thought: ThoughtId,
}

//四类外派共用访学状态，心情有自己的持续时间。
#[derive(Clone, Debug, Default, Serialize)]
pub struct Visit {
    pub hours: f32,
    pub inspiration: f32,
    pub diligence: f32,
    pub compassion: f32,
    pub icon: String,
}

//借调使用单个职业条件，联合委托提供有序的席位，每项单独校验。
#[derive(Deserialize)]
struct Quest {
    required_job: Option<String>,
    required_job_level: Option<u8>,
    requirements: Option<Vec<Seat>>,
    return_delay: String,
    buff_on_return: String,
    thought_on_return: String,
    #[serde(default)]
    xp_gained: u32,
}

impl Rules {
    //只读取氏族战役启用的派遣节点，按借调职业或剧情节点建立索引。
    pub(super) fn load_dispatches(
        &mut self, reader: &TableReader<'_>, story: &GmCampaignDef,
        jobs: &JobCatalog, thoughts: &TraitsAndThoughtsCatalog,
    ) -> Result<()> {
        let mut visit = None;
        for node in story.arcs.iter().flat_map(|arc| &arc.encounters).filter(|n| n.encounter_type == "dispatch_quest") {
            let key = &node.key;
            let invalid = |field: &str| AssetError::Definition(lang::trf("assets.vanilla.amber_stone_dispatch_s_invalid", &[format_args!("{key}"), format_args!("{field}")]));
            let data: Quest = serde_json::from_value(node.raw["dispatch_quest_info"].clone())
                .map_err(|e| invalid(&format!("dispatch_quest_info（{e}）")))?;
            let (index, seats) = if let Some(name) = key.strip_prefix("borrow_quest_") {
                let job = data.required_job.ok_or_else(|| invalid("required_job"))?;
                if story.encounter_by_edge(&format!("borrow_intro_{name}")).is_none()
                    || job.rsplit(':').next() != Some(name) {
                    return Err(invalid(lang::tr("assets.vanilla.seconded_career_dialogue_portal")));
                }
                (job.clone(), vec![Seat { job: Some(job), job_level: data.required_job_level.unwrap_or(0) }])
            } else {
                (key.clone(), data.requirements.unwrap_or_else(|| vec![Seat::default()]))
            };
            if seats.is_empty() || seats.iter().any(|seat| match &seat.job {
                Some(alias) => !(0..3).any(|k| jobs.get(k, alias).is_some_and(|job| job.max_level >= seat.job_level)),
                None => seat.job_level > 0,
            }) { return Err(invalid(lang::tr("assets.vanilla.profession_lowest_level"))); }
            let hours = wait_hours(&data.return_delay).ok_or_else(|| invalid("return_delay"))?;
            let thought = thoughts.find_thought(&data.thought_on_return)
                .filter(|&id| thoughts.get_thought(id).duration_hours.is_some_and(|h| h.is_finite() && h > 0.0))
                .ok_or_else(|| invalid(&data.thought_on_return))?;
            if visit.is_some_and(|uri| uri != data.buff_on_return) {
                return Err(invalid(lang::tr("assets.vanilla.butff_return_same_visiting_status")));
            }
            visit = Some(data.buff_on_return);
            let dispatch = Dispatch { seats, hours, xp: data.xp_gained, thought };
            if self.dispatches.insert(index, dispatch).is_some() { return Err(invalid(lang::tr("assets.vanilla.duplicate_dispatch_nodes"))); }
        }
        for key in ["30_geomancy_quest", "40_recipe_sharing_quest", "50_titan_weapon_quest"] {
            if !self.dispatches.contains_key(key) {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.lack_amberstone_dispatch_nodes", &[format_args!("{key}")])));
            }
        }
        let uri = visit.expect_text("assets.vanilla.confirmed_fielding_node");
        let buff = reader.registry.load_merged_json(reader.vfs, &uri)?;
        let invalid = |field: &str| AssetError::Definition(lang::trf("assets.vanilla.visiting_status_s_invalid", &[format_args!("{uri}"), format_args!("{field}")]));
        let add = |stat: &str| parse_modifier(&buff["modifiers"], &uri, stat, "add")?.ok_or_else(|| invalid(stat));
        let [hours, 0.0] = buff["duration"].as_str().and_then(wait_hours).ok_or_else(|| invalid("duration"))?
            else { return Err(invalid("duration")); };
        self.visit = Visit {
            hours, inspiration: add("inspiration")?, diligence: add("diligence")?, compassion: add("compassion")?,
            icon: reader.registry.resolve_uri(buff["icon"].as_str().ok_or_else(|| invalid("icon"))?, "")?,
        };
        Ok(())
    }
}
