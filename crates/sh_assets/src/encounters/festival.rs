use crate::i18n as lang;
use super::Catalog;
use crate::{defs::ResourceCatalog, palette::Season, vfs::ModVfs};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

//年度节日按季节和图样分流。没有季节的故事只在本城触发一次。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Festival {
    pub id: String,
    pub season: Option<Season>,
    #[serde(default)] pub manual: bool,
    pub tier: u8,
    pub crop: Option<String>,
    pub scroll: Option<String>,
    pub arrival: Option<Arrival>,
    pub defence: Option<String>,
    #[serde(default)] pub music: BTreeMap<Music, String>,
    pub first: String,
    pub returning: Option<String>,
    pub repeat: Option<String>,
    pub stages: BTreeMap<String, Stage>,
}

//访客先核对当地库存和职业，再从合适的时段出发。同组访客不同时占用营地。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Arrival {
    pub group: Option<String>,
    pub hours: Option<[u8; 2]>,
    pub stock: Option<String>,
    pub exclude: Option<String>,
    #[serde(default)] pub after_minutes: u16,
    #[serde(default)] pub non_hard: bool,
    #[serde(default)] pub clear_weather: bool,
    #[serde(default)] pub forbidden_weather: Vec<String>,
    #[serde(default)] pub jobs: Vec<(String, u8)>,
}

//战斗和限时寻物可以在同一场节日中临时接替昼夜主题曲。
#[derive(Clone, Copy, Debug, PartialOrd, Ord, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Music { Day, Night, Celebration, EggHunt, Invasion, Boss }

//保留词典键和头像，选项顺序即联机应答的编号。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub focus: Option<usize>,
    pub title: String,
    pub speaker: String,
    pub message: String,
    pub portrait: Option<String>,
    pub choices: Vec<(String, Vec<String>)>,
}

//每项需求可以指定一种成品，也可以从同材质的多种物品中凑足总数。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Demand {
    pub items: Vec<String>,
    pub amount: [u16; 2],
    pub label: Option<String>,
}

//限时回购先给出备货时间，商人回城后才开始交货倒计时。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub title: String,
    pub speaker: String,
    pub message: String,
    pub portrait: Option<String>,
    pub demands: Vec<Demand>,
    pub return_days: Option<[u16; 2]>,
    pub hours: Option<u16>,
    pub return_title: Option<String>,
    pub return_text: Option<String>,
    #[serde(default)] pub rewards: Vec<(String, [u16; 2])>,
    pub success: Vec<String>,
    pub failure: Vec<String>,
}

//野外、镇内、居民身边三类藏点共用计分，只有全收集才能拿到最高档。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Hunt {
    pub statistic: Option<String>,
    pub start: String,
    pub end: String,
    pub minutes: u16,
    pub amount: u8,
    pub models: [Vec<String>; 3],
    pub tiers: Vec<String>,
}

//节点只在答复、到时或交货时推进，所有参数均在加载阶段核对。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Stage {
    Dialog { page: Page },
    Wait { minutes: [u16; 2], next: Vec<String> },
    Branch { test: Condition, yes: String, no: String },
    Draw { options: Vec<String>, #[serde(default)] filters: BTreeMap<String, Vec<Condition>> },
    Request { order: Order },
    Quest { key: String, success: Vec<String>, failure: Vec<String> },
    Gift { items: Vec<String>, rolls: [u16; 2], next: Vec<String>,
        #[serde(default)] weights: Vec<u16>, #[serde(default)] miss: u16 },
    Unlock { recipes: Vec<String>, next: Vec<String> },
    Regional { recipes: BTreeMap<String, Vec<String>> },
    Visit { model: String, next: Vec<String> },
    Dismiss { next: Vec<String> },
    Guard { key: String, peaceful: bool, #[serde(default)] planning: bool, next: Vec<String> },
    Victory { key: String, waves: u8, all_recipes: bool, next: Vec<String> },
    Search { hunt: Hunt },
    Weather,
    Camp { pieces: Vec<(String, [i8; 2], u8)>, distance: [u16; 2], next: Vec<String> },
    Depart,
    Celebrate { ceremony: String, next: Vec<String> },
    Count { flag: String, next: Vec<String> },
    Close,
}

//按玩家实际进度分流，返回的居民、世界难度和生产条件分别判断。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Condition {
    Returning,
    Peaceful,
    Finished,
    Job { alias: String, level: u8 },
    Unlearned { recipes: Vec<String> },
    Count { flag: String, minimum: u16 },
    Crop { key: String },
}

impl Page {
    //一个对话页至少有一种答复，不能出现客户端无法表示的序号。
    pub(super) fn valid(&self, vfs: &ModVfs) -> bool {
        !self.title.is_empty() && !self.message.is_empty() && (1..=255).contains(&self.choices.len())
            && self.choices.iter().all(|(caption, _)| !caption.is_empty())
            && self.portrait.as_ref().is_none_or(|path| vfs.contains_file(path))
    }
}

impl Festival {
    //核对所有后继和实物，禁止在一次答复中反复执行即时赠礼。
    pub(super) fn validate(&self, vfs: &ModVfs, resources: &ResourceCatalog, catalog: &Catalog) -> Result<(), String> {
        let valid = |id: &String| self.stages.contains_key(id);
        let exists = |id: &String| resources.find(id).is_some();
        let file = |path: &String| vfs.contains_file(path);
        let range = |[lo, hi]: [u16; 2]| lo > 0 && lo <= hi;
        if self.tier > 3 || !valid(&self.first) || self.returning.iter().chain(&self.repeat).any(|k| !valid(k))
            || self.manual && (self.season.is_none() || self.arrival.is_some())
            || self.defence.as_ref().is_some_and(|key| !catalog.quests.get(key).is_some_and(|d| d.defence.is_some()))
            || self.scroll.as_ref().is_some_and(|key| resources.find(key).is_none_or(|id| !catalog.scrolls.contains_key(&id)))
            || self.arrival.as_ref().is_some_and(|a| a.stock.as_ref().is_some_and(|key| !exists(key))
                || a.hours.is_some_and(|[lo, hi]| lo > hi || hi > 23) || a.jobs.iter().any(|(key, level)| key.is_empty() || *level == 0)) {
            return Err(lang::trf("assets.encounters.festivities_classes_scrolls_valid", &[format_args!("{}", self.id)]));
        }
        for (name, stage) in &self.stages {
            let ok = match stage {
                Stage::Dialog { page } => page.valid(vfs) && page.choices.iter().flat_map(|c| &c.1).all(valid),
                Stage::Wait { minutes, next } => range(*minutes) && next.iter().all(valid),
                Stage::Branch { yes, no, .. } => valid(yes) && valid(no),
                Stage::Draw { options, filters } => options.iter().all(valid) && options.iter().any(|k| !filters.contains_key(k))
                    && filters.keys().all(|k| options.contains(k)),
                Stage::Request { order } => !order.demands.is_empty() && order.demands.iter().all(|d|
                    !d.items.is_empty() && d.items.iter().all(exists) && range(d.amount))
                    && order.success.iter().chain(&order.failure).all(valid)
                    && order.return_days.is_none_or(range) && order.hours != Some(0)
                    && order.rewards.iter().all(|(uri, rolls)| exists(uri) && range(*rolls))
                    && order.portrait.as_ref().is_none_or(file),
                Stage::Quest { key, success, failure } => catalog.quests.contains_key(key)
                    && success.iter().chain(failure).all(valid),
                Stage::Gift { items, rolls, next, weights, miss } => !items.is_empty() && items.iter().all(exists)
                    && range(*rolls) && next.iter().all(valid) && ((weights.is_empty() && *miss == 0)
                        || (weights.len() == items.len() && !weights.contains(&0)
                        && weights.iter().try_fold(*miss, |sum, w| sum.checked_add(*w)).is_some())),
                Stage::Unlock { recipes, next } => !recipes.is_empty() && next.iter().all(valid),
                Stage::Regional { recipes } => !recipes.is_empty() && recipes.values().all(|r| !r.is_empty()),
                Stage::Visit { model, next } => catalog.visitors.get(model).is_some_and(|body| body.stay.is_some())
                    && self.arrival.as_ref().and_then(|a| a.group.as_ref()).is_some_and(|g| !g.is_empty())
                    && !next.is_empty() && next.iter().all(valid),
                Stage::Dismiss { next } => next.iter().all(valid),
                Stage::Guard { key, next, .. } => catalog.quests.get(key).is_some_and(|q| q.defence.is_some())
                    && next.iter().all(valid),
                Stage::Victory { key, waves, next, .. } => catalog.quests.get(key).and_then(|q| q.defence.as_ref())
                    .is_some_and(|def| *waves <= def.waves) && next.iter().all(valid),
                Stage::Search { hunt } => hunt.amount > 0 && hunt.minutes > 0 && !hunt.tiers.is_empty()
                    && hunt.tiers.iter().all(valid) && hunt.models.iter().all(|g| !g.is_empty() && g.iter().all(file)),
                Stage::Camp { pieces, distance, next } => !pieces.is_empty() && pieces.iter().all(|(m, _, s)| *s > 0 && file(m))
                    && range(*distance) && next.iter().all(valid),
                Stage::Celebrate { ceremony, next } => resources.vanilla.as_ref()
                    .is_some_and(|v| v.celebrations.festivals.contains_key(ceremony)) && next.iter().all(valid),
                Stage::Count { next, .. } => next.iter().all(valid),
                Stage::Weather => self.season.is_some(),
                Stage::Depart | Stage::Close => true,
            };
            if !ok { return Err(lang::trf("assets.encounters.s_festival_node_ineffective_absence", &[format_args!("{}", self.id), format_args!("{name}")])); }
        }
        Ok(())
    }
}
