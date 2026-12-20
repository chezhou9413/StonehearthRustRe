use crate::i18n as lang;
mod celebration;
pub use celebration::{Celebration, Celebrations, GuestAction};
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::constants::parse_duration_hours;
use super::proclamation::Proclamation;
use super::treasure::{LootTable, TableReader};
use super::{EcologyCatalog, GmCampaignDef, JobCatalog, MonstersAndGmCatalog};
use crate::defs::ResourceCatalog;
use crate::error::{AssetError, Result};

//路线编号绑定实际奖励，调整菜单顺序不改变已选路线。
const STAGES: [(&str, [&str; 3]); 3] = [
    ("town_founding", ["vitality", "strength", "cunning"]),
    ("hearth_choice", ["cheer", "makers", "glory"]),
    ("shrine_choice", ["deity", "guildmaster", "valor"]),
];

//每个王国独立解析一次，模拟与界面都按王国编号读取。
#[derive(Debug, Clone, Serialize)]
pub struct TownTrials {
    #[serde(skip)]
    pub campaign_index: usize,
    pub kingdom: String,
    pub invitation: HearthInvitation,
    pub monument_recipes: Vec<String>,
    pub gifts: TownGifts,
    #[serde(skip)]
    pub choices: [Vec<ChoiceCard>; 3],
    pub trials: [Vec<TownTrial>; 2],
    pub celebrations: [Vec<Celebration>; 3],
}

//界面保留语言键，切换语言时仍可使用当前选择。
#[derive(Debug, Clone, Deserialize)]
pub struct ChoiceCard {
    #[serde(skip)]
    pub path: u8,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub(super) sort_order: i64,
}

//炉火邀请由游戏内日期、城镇净值和复查周期共同决定。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct HearthInvitation {
    pub days: u32,
    pub worth: u32,
    pub hours: f32,
    pub spread: f32,
}

//将诏书和设施替换绑定到交付任务实际指向的升级节点。
#[derive(Debug, Clone, Serialize)]
pub struct TownTrial {
    pub scene: String,
    pub quest: TrialQuest,
    #[serde(skip)]
    pub minimum_quality: Option<u8>,
    pub old_facility_uri: String,
    pub new_facility_uri: String,
    pub recipes: Vec<String>,
    #[serde(skip)]
    pub proclamation: Proclamation,
}

//标题与说明仅供展示，联机只核对玩法条件。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TrialQuest {
    #[serde(skip_serializing)]
    pub title: String,
    #[serde(skip_serializing)]
    pub dialog_title: String,
    #[serde(default, skip_serializing)]
    pub text: String,
    pub requirements: Vec<TrialNeed>,
}

//保留战役中的三种金币统计口径。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GoldGoal { Have, Spent, Earned }

//居民数可以按具体人数或全城人口核验。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Population { Count(u32), All(String) }

//仅接入当前试炼使用的条件，未知类型在加载时指明节点。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TrialNeed {
    Happiness { min_value: u8, min_citizens: Population },
    GiveMaterial { material: String, count: u32, keep_items: bool },
    StockGroup { material: String, label: String, count: u32, #[serde(skip_deserializing)] items: Vec<crate::defs::ResourceId> },
    GiveItem { uri: String, count: u32, keep_items: bool },
    Gold { subtype: GoldGoal, count: u32 },
    HaveItemQuality { quality: u8, count: u32 },
    JobLevel { uri: String, level: u8 },
    NetWorth { value: u32 },
    PlacedItem { uri: String },
}

//仅查找已挂入当前战役的节点，忽略同目录下停用的旧文件。
impl GmCampaignDef {
    //任务和事件信件共用战役内的节点标识。
    pub fn encounter(&self, key: &str) -> Option<&Value> {
        self.arcs.iter().flat_map(|a| &a.encounters).find(|e| e.key == key).map(|e| &e.raw)
    }

    //商队按入口连线查找，战役目录中的显示名可以与连线名不同。
    pub fn encounter_by_edge(&self, edge: &str) -> Option<&Value> {
        self.arcs.iter().flat_map(|a| &a.encounters).find(|e| e.in_edge == edge).map(|e| &e.raw)
    }
}

//按战役的王国条件关联现有王国目录。
pub(super) fn load(gm: &MonstersAndGmCatalog, ecology: &EcologyCatalog, reader: &TableReader<'_>,
    jobs: &JobCatalog, constants: &super::constants::VanillaConstants) -> Result<(Vec<TownTrials>, Celebrations)> {
    let bonuses: BTreeMap<String, Vec<String>> = reader.registry.definition(reader.vfs, "sh_core:recipe_unlocks")?;
    for (bonus, ids) in &bonuses { super::recipes::check_grants(bonus, ids)?; }
    let mut guests = celebration::Guests::new(&constants.default_gender, &constants.construction.completion.emote_names);
    let trials = ecology.kingdoms.iter().map(|kingdom| {
        let uri = &kingdom.kingdom_uri;
        let (campaign_index, campaign) = gm.campaigns.iter().enumerate().find(|(_, c)| {
            c.can_start.as_ref().and_then(|v| v.pointer("/test_1/kingdom_check/value"))
                .and_then(Value::as_str) == Some(uri.as_str()) && c.encounter("town_founding").is_some()
        }).ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_urban_development_battles", &[format_args!("{uri}")])))?;
        let grant = campaign.encounter("unlock_shrine_recipes")
            .ok_or_else(|| missing(campaign, "unlock_shrine_recipes"))?;
        let mut data = TownTrials {
            campaign_index, kingdom: uri.clone(), invitation: invitation(campaign)?,
            monument_recipes: super::recipes::recipe_grants(&grant["unlock_recipe_info"], uri)?,
            gifts: TownGifts::load(campaign, reader)?,
            choices: Default::default(), trials: Default::default(), celebrations: Default::default(),
        };
        for (stage, (scene, paths)) in STAGES.into_iter().enumerate() {
            let node = campaign.encounter(scene).ok_or_else(|| missing(campaign, scene))?;
            let choices = &node["town_upgrade_choice_info"]["choices"];
            for (id, key) in paths.into_iter().enumerate() {
                let choice = &choices[key];
                let mut card: ChoiceCard = serde_json::from_value(choice.clone())
                    .map_err(|e| AssetError::Definition(format!("{} {scene}.{key}，{e}", campaign.key)))?;
                card.path = id as u8;
                data.choices[stage].push(card);
                let tier = stage as u64 + 1;
                let upgrade = if stage == 0 {
                    upgrade_target(campaign, choice, tier)?
                } else {
                    let edge = choice["out_edge"].as_str().ok_or_else(|| missing(campaign, key))?;
                    let node = campaign.encounter(edge).ok_or_else(|| missing(campaign, edge))?;
                    let info = upgrade_target(campaign, node, tier)?;
                    data.trials[stage - 1].push(read_trial(campaign, edge, tier, info,
                        reader.resources, jobs, kingdom.kingdom_idx, &bonuses)?);
                    info
                };
                data.celebrations[stage].push(guests.read(reader, upgrade)?);
            }
            data.choices[stage].sort_by_key(|card| card.sort_order);
        }
        Ok(data)
    }).collect::<Result<Vec<_>>>()?;
    let ending = gm.campaigns.iter().find_map(|c| c.encounter("ending_celebration"))
        .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.battle_titan_lacks_celebration_end").into()))?;
    let victory = guests.read(reader, &ending["town_upgrade_info"])?;
    Ok((trials, guests.finish(reader, victory)?))
}

//建城时先抽取并展示物资，炉火预告的物资则随最后一页直接发放。
#[derive(Debug, Clone, Serialize)]
pub struct TownGifts {
    pub founding: Donation,
    pub departure: String,
    pub hearth: LootTable,
}

//建城礼和商旅赠礼都在发信时选定正文和物品，回复时才发放。
#[derive(Debug, Clone, Serialize)]
pub struct Donation {
    pub table: LootTable,
    pub gold: u32,
    pub active_hours: Option<f32>,
    pub accept: Vec<bool>,
    pub messages: Vec<String>,
}

impl Donation {
    //赠礼表与宝藏使用同一套嵌套掉落、数量区间和货币解析规则。
    pub(super) fn load(campaign: &GmCampaignDef, name: &str, node: &Value, reader: &TableReader<'_>) -> Result<Self> {
        let invalid = |field: &str| AssetError::Definition(lang::trf("assets.vanilla.s_invalid_3", &[format_args!("{}", campaign.key), format_args!("{name}"), format_args!("{field}")]));
        let info = &node["donation_dialog_info"];
        let gold = match info.get("donation_gold") {
            Some(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| invalid("donation_gold"))?,
            None => 0,
        };
        let table = match info.get("loot_table") {
            Some(table) => reader.read(name, table)?,
            None if gold > 0 => LootTable(Vec::new()),
            None => return Err(invalid("loot_table")),
        };
        let active_hours = info.get("expiration_timeout").map(|time| time.as_str()
            .and_then(parse_duration_hours).filter(|h| *h > 0.0).ok_or_else(|| invalid("expiration_timeout"))).transpose()?;
        let bulletin = &info["nodes"]["simple_message"]["bulletin"];
        let message = &bulletin["message"];
        let variants = message.as_array().map(Vec::as_slice).unwrap_or_else(|| std::slice::from_ref(message));
        if variants.is_empty() { return Err(invalid("message")); }
        let messages = variants.iter().map(|v| v.as_str().map(str::to_owned).ok_or_else(|| invalid("message")))
            .collect::<Result<Vec<_>>>()?;
        let choices = bulletin["choices"].as_object().filter(|v| !v.is_empty()).ok_or_else(|| invalid("choices"))?;
        let accept = choices.values().map(|choice| match choice["result"].as_str() {
            Some("accept") => Ok(true),
            Some("reject") => Ok(false),
            _ => Err(invalid("choices.result")),
        }).collect::<Result<Vec<_>>>()?;
        Ok(Self { table, gold, active_hours, accept, messages })
    }
}

impl TownGifts {
    //建城使者还有告别对话，商旅赠礼不推进城镇剧情。
    fn load(campaign: &GmCampaignDef, reader: &TableReader<'_>) -> Result<Self> {
        let name = "town_founding_food_donation";
        let node = campaign.encounter(name).ok_or_else(|| missing(campaign, name))?;
        let founding = Donation::load(campaign, name, node, reader)?;
        let departure = node["out_edge"].as_str().filter(|key| campaign.encounter(key).is_some())
            .ok_or_else(|| missing(campaign, "town_founding_food_donation.out_edge"))?.to_owned();
        let key = "hearth_foreshadow_gift";
        let reward = campaign.encounter(key).ok_or_else(|| missing(campaign, key))?;
        let hearth = reader.read(key, &reward["donation_info"]["loot_table"])?;
        Ok(Self { founding, departure, hearth })
    }
}

//缺少引用时报告王国战役和节点名。
fn missing(campaign: &GmCampaignDef, key: &str) -> AssetError {
    AssetError::Definition(lang::trf("assets.vanilla.lack_urban_nodes_exits", &[format_args!("{}", campaign.key), format_args!("{key}")]))
}

//读取当前战役启用的等待条件，不从其他净值检查节点推断门槛。
fn invitation(campaign: &GmCampaignDef) -> Result<HearthInvitation> {
    let key = "delay_before_hearth_choice";
    let node = campaign.encounter(key).ok_or_else(|| missing(campaign, key))?;
    let info = &node["wait_for_requirements_met_info"];
    let invalid = || AssetError::Definition(lang::trf("assets.vanilla.invalid_waiting_conditions_review_cycle", &[format_args!("{}", campaign.key), format_args!("{key}")]));
    let threshold = |name: &str| {
        let req = &info["requirements"][format!("{name}_requirement")];
        if req["type"] != "deny_if_less_than" || req["item"] != name { return Err(invalid()); }
        req["value"].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(invalid)
    };
    let [hours, spread] = info["recheck_delay"].as_str().and_then(super::constants::wait_hours).ok_or_else(invalid)?;
    Ok(HearthInvitation { days: threshold("days_elapsed")?, worth: threshold("net_worth")?, hours, spread })
}

//建旗从选项、炉火和神龛从交付任务沿分支查找相应阶段的升级。
fn upgrade_target<'a>(campaign: &'a GmCampaignDef, node: &Value, tier: u64) -> Result<&'a Value> {
    let edge = &node["out_edge"];
    let edges = edge["out_edges"].as_array().map(Vec::as_slice).unwrap_or_else(|| std::slice::from_ref(edge));
    edges.iter().filter_map(|e| campaign.encounter(e.as_str()?))
        .map(|e| &e["town_upgrade_info"]).find(|v| v["tier_achieved"] == tier)
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_upgrading_level_i_facilities", &[format_args!("{}", campaign.key), format_args!("{tier}"), format_args!("{edge}")])))
}

//炉火直接连向升级，纪念碑还会并行触发后续来信。
fn read_trial(campaign: &GmCampaignDef, scene: &str, tier: u64, upgrade: &Value, resources: &ResourceCatalog,
    jobs: &JobCatalog, kingdom: u8, bonuses: &BTreeMap<String, Vec<String>>) -> Result<TownTrial> {
    let node = campaign.encounter(scene).ok_or_else(|| missing(campaign, scene))?;
    let error = |msg: &str| AssetError::Definition(format!("{} {scene}，{msg}", campaign.key));
    let quest: TrialQuest = serde_json::from_value(node["delivery_quest_info"].clone())
        .map_err(|e| error(&e.to_string()))?;
    let facility = |field: &str| upgrade[field].as_str().filter(|s| !s.is_empty()).map(str::to_owned)
        .ok_or_else(|| error(&lang::trf("assets.vanilla.missing_2", &[format_args!("{field}")])));
    let old_facility_uri = facility("old_facility_uri")?;
    let new_facility_uri = facility("new_facility_uri")?;
    //三级奖励跟随实际授予的王国祝福，切换试炼顺序不会串到别的路线。
    let recipes = if tier == 3 {
        let bonus = upgrade["town_bonus"].as_str().ok_or_else(|| error(lang::tr("assets.vanilla.lack_town_blessing_bonus")))?;
        bonuses.get(bonus).ok_or_else(|| error(&lang::trf("assets.vanilla.sh_core_recipe_unlocks_missing", &[format_args!("{bonus}")])))?.clone()
    } else {
        Vec::new()
    };
    let proclamation = serde_json::from_value(upgrade["dialog"].clone()).map_err(|e| error(&e.to_string()))?;
    let mut placed = false;
    let mut minimum_quality = None;
    for need in &quest.requirements {
        let valid = match need {
            TrialNeed::Happiness { min_citizens: Population::All(scope), .. } => scope == "all",
            TrialNeed::GiveMaterial { material, keep_items, .. } => *keep_items && material == "prepared_food",
            TrialNeed::GiveItem { uri, keep_items, .. } => *keep_items && resources.find(uri)
                .is_some_and(|id| resources.get(id).meta.shop_sellable),
            TrialNeed::HaveItemQuality { quality, .. } => {
                (1..=4).contains(quality) && minimum_quality.replace(*quality).is_none()
            }
            TrialNeed::JobLevel { uri, .. } => jobs.get(kingdom, uri).is_some(),
            TrialNeed::PlacedItem { uri } => {
                placed = uri == &old_facility_uri;
                placed
            }
            _ => true,
        };
        if !valid { return Err(error(&lang::trf("assets.vanilla.unsupported_test_condition_invalid_reference", &[format_args!("{need:?}")]))); }
    }
    if quest.requirements.is_empty() || (tier == 3 && !placed) {
        return Err(error(lang::tr("assets.vanilla.monuments_lacking_test_requirements_blessing")));
    }
    Ok(TownTrial { scene: scene.to_owned(), quest, minimum_quality, old_facility_uri, new_facility_uri, recipes, proclamation })
}
