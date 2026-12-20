use crate::i18n as lang;
use std::num::NonZeroU16;

use serde::{Deserialize, Serialize};

use crate::{error::{AssetError, Result}, manifest::ModRegistry, vfs::ModVfs};

//同款帽饰按性别取对应模型，空款参与抽签。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TravelerHat {
    pub weight: NonZeroU16,
    pub models: Option<[String; 2]>,
}

//日间集市按各镇净值和贸易额招徕商队，费率以千分数记录。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Market {
    pub effects: [String; 4],
    pub stall_delays: [[u16; 2]; 3],
    pub rarities: Vec<String>,
    pub apparel: std::collections::BTreeMap<String, Garment>,
    pub event_stops: std::collections::BTreeMap<String, String>,
    pub rarity_weights: std::collections::BTreeMap<String, NonZeroU16>,
    pub categories: Vec<TradeCategory>,
    pub preference_limits: [[u8; 2]; 3],
    pub encouraged_weight: NonZeroU16,
    pub history: Option<TradeHistory>,
    pub sale_percent: NonZeroU16,
    pub round_at: NonZeroU16,
    pub fine_percent: u8,
    pub unwanted_percent: u8,
    pub hours: [u8; 2],
    pub visit_gap: [u16; 2],
    pub depart_gap: [u16; 2],
    pub daily_limit: u8,
    pub worth_per_mille: u16,
    pub trade_per_mille: u16,
    pub adjust_per_mille: i16,
    pub mode_percent: [u16; 3],
    pub cunning_cooldown_percent: u8,
    pub focus_percent: u8,
    pub bad_weather: Vec<crate::vanilla::weather::WeatherKind>,
    pub merchants: std::collections::BTreeMap<String, MarketEntry>,
    pub stalls: std::collections::BTreeMap<String, u8>,
}

//服装按男、女两款保存分层模型，各层分别抽取。空条目可表示不戴帽。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Garment {
    pub variants: [Vec<Vec<String>>; 2],
    pub cold: u8,
    pub heatstroke: bool,
}

//商人的抽取权重和到访后须跳过的开市天数。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MarketEntry {
    pub category: Option<String>,
    pub forbidden_biomes: Vec<String>,
    pub history_job: Option<String>,
    pub common_weight: Option<NonZeroU16>,
    pub weight: NonZeroU16,
    pub cooldown: u16,
    pub kingdoms: u8,
    pub tier: u8,
    pub forbidden_weather: Vec<crate::vanilla::weather::WeatherKind>,
}

//普通商队的偏好按类别共享，专属摊位按商队单独控制。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TradeCategory {
    pub id: String,
    pub label: String,
    pub description: String,
    pub icon: String,
    pub min_tier: u8,
}

//玩家允许记录旧城时，筛选工匠、代表作和各档随售商品。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TradeHistory {
    pub record_minute: u16,
    pub town_tier: u8,
    pub crafter_level: u8,
    pub min_quality: u8,
    pub best_crafts: u8,
    pub lower_grades: [u16; 3],
    pub price_percent: NonZeroU16,
    pub origin_percent: u8,
}

impl Market {
    //事件商店沿用集市货源，但不占每日抽选名额。
    pub fn handles(&self, id: &str) -> bool {
        self.merchants.contains_key(id) || self.event_stops.values().any(|key| key == id)
    }
    //普通摊位必须是可用的家具，专用摊位由商人单独指定。
    pub(super) fn valid(&self, resources: &crate::defs::ResourceCatalog) -> bool {
        self.hours[0] < self.hours[1] && self.hours[1] <= 24 && self.daily_limit > 0 && self.focus_percent <= 100
            && self.fine_percent <= 100
            && self.rarity_weights.contains_key("common")
            && self.rarities.iter().any(|r| r == "common")
            && self.event_stops.iter().all(|(edge, id)| !edge.is_empty() && !self.merchants.contains_key(id))
            && self.categories.iter().all(|c| !c.id.is_empty() && !c.label.is_empty() && (1..=3).contains(&c.min_tier))
            && self.categories.iter().map(|c| &c.id).collect::<std::collections::BTreeSet<_>>().len() == self.categories.len()
            && self.history.as_ref().is_none_or(|h| h.record_minute < 1440 && (1..=3).contains(&h.town_tier)
                && (1..=4).contains(&h.min_quality) && h.origin_percent <= 100 && h.best_crafts > 0)
            && self.merchants.values().all(|m| m.category.as_ref().is_none_or(|id| self.categories.iter().any(|c| c.id == *id))
                && m.history_job.as_ref().is_none_or(|job| self.history.is_some() && !job.is_empty()))
            && [self.visit_gap, self.depart_gap].iter().all(|&[a, b]| a > 0 && a <= b && b < 1440)
            && !self.merchants.is_empty() && self.cunning_cooldown_percent <= 100 && self.unwanted_percent <= 100
            && self.merchants.values().all(|m| m.kingdoms <= 7 && m.kingdoms != 0 && (1..=3).contains(&m.tier))
            && self.stalls.iter().all(|(key, tier)| (1..=3).contains(tier)
                && resources.find(key).is_some_and(|id| resources.get(id).meta.furniture.is_some()))
    }
}

//模型、骨架和移动参数由访客本身定义，商店和委托可共用同一位角色。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Body {
    model: String,
    population: String,
    rig: String,
    speed: NonZeroU16,
    scale_millis: NonZeroU16,
    spawn_range: [u16; 2],
    depart_minutes: NonZeroU16,
    gesture: Option<String>,
    stay: Option<Stay>,
}

//暂住者能共用商人模型，入场距离、离场时限和社交需求单独结算。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Stay {
    pub spawn_range: [u16; 2],
    pub depart_minutes: NonZeroU16,
    pub initial: [u16; 2],
    pub loss_millis: u16,
}

//客户端只按模型查找已展开的动画，不在绘制时解析骨架目录。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct VisitorModel {
    pub population: String,
    pub rig: String,
    pub idle: String,
    pub run: String,
    pub gesture: Option<String>,
    pub speed: u16,
    pub scale_millis: u16,
    pub spawn_range: [u16; 2],
    pub depart_minutes: u16,
    pub stay: Option<Stay>,
}

impl Body {
    //模型整体或分件可共用一套骨骼。加载阶段确认实际动作文件存在。
    pub(super) fn compile(self, vfs: &ModVfs, registry: &ModRegistry) -> Result<(String, VisitorModel)> {
        let invalid = || AssetError::Definition(lang::trf("assets.encounters.visitors_entry_range_skeleton_movement", &[format_args!("{}", self.model)]));
        let [min, max] = self.spawn_range;
        if min == 0 || min > max || max > 64 || self.population.is_empty() || !vfs.contains_file(&self.model)
            || self.stay.is_some_and(|s| s.initial[1] == 0 || s.initial[0] > s.initial[1]
                || s.spawn_range[0] == 0 || s.spawn_range[0] > s.spawn_range[1] || s.spawn_range[1] > 64) {
            return Err(invalid());
        }
        let table = registry.load_merged_json(vfs, &self.rig)?;
        let root = registry.resolve_uri(table["animation_root"].as_str().ok_or_else(invalid)?, "")?;
        let idle = format!("{root}/idle_breathe.json");
        let run = format!("{root}/run.json");
        let gesture = self.gesture.map(|name| format!("{root}/{name}.json"));
        for path in [&idle, &run].into_iter().chain(&gesture) {
            if !vfs.contains_file(path) { return Err(AssetError::NotFound(path.clone())); }
        }
        Ok((self.model, VisitorModel {
            population: self.population, rig: self.rig, idle, run, gesture, speed: self.speed.get(), scale_millis: self.scale_millis.get(),
            spawn_range: self.spawn_range, depart_minutes: self.depart_minutes.get(), stay: self.stay,
        }))
    }
}

//前一个委托完成时扎营，下一次见面从营地出发。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Camp {
    pub spawn_range: [u16; 2],
    pub anchors: Vec<[i8; 2]>,
    pub pieces: Vec<Prop>,
}

//临时陈设不属于玩家库存，朝向按顺时针四分之一圈计。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Prop {
    pub model: String,
    pub offset: [i8; 2],
    #[serde(default)] pub height: i8,
    pub turns: u8,
}

impl Camp {
    //来客独占落脚点。火把等架高的陈设可以与地面物件共用平面坐标。
    pub(crate) fn valid(&self, vfs: &ModVfs, count: usize) -> bool {
        let [near, far] = self.spawn_range;
        let mut seats = std::collections::BTreeSet::new();
        let mut taken = std::collections::BTreeSet::new();
        near > 0 && near < far && far <= 256 && count > 0 && self.anchors.len() == count
            && !self.pieces.is_empty() && self.anchors.iter().all(|p| seats.insert(*p))
            && self.pieces.iter().all(|p| !seats.contains(&p.offset) && taken.insert((p.offset, p.height))
                && p.turns < 4 && vfs.contains_file(&p.model))
    }
}
