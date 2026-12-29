use crate::i18n as lang;
use std::collections::{BTreeMap, BTreeSet};
use serde::{Deserialize, Serialize};
use crate::{defs::{ResourceCatalog, ResourceId}, error::{AssetError, Result}, manifest::ModRegistry, vfs::ModVfs};
mod refits;
pub use refits::{Refit, Recovery};
mod aquatic;
pub use aquatic::{Aquatic, AquaticStage};

//设施按完整标识寻址，当前阶段和奖励表同时参与存档校验及联机校验。
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Catalog {
    pub training: BTreeMap<String, Training>,
    pub research: BTreeMap<String, Research>,
    pub native: BTreeMap<String, BTreeSet<String>>,
    pub fishing: BTreeMap<String, Fishing>,
    pub angling: Option<Angling>,
    pub aquatic: Vec<Aquatic>,
    pub vines: BTreeMap<String, crate::vanilla::landmarks::Vine>,
    pub gathering: Option<Gathering>,
    pub refits: BTreeMap<String, Vec<Refit>>,
    pub replace: BTreeSet<String>,
    pub service: BTreeMap<String, Service>,
    pub piles: BTreeMap<String, Pile>,
}

//群系和季节的觅食密度、野性加成与门槛均按百万分比保存。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Gathering {
    pub side: [u8; 2],
    pub minimum: u32,
    pub icon: String,
    pub default: Forage,
    pub regions: BTreeMap<String, BTreeMap<String, Forage>>,
    pub nodes: BTreeSet<String>,
    pub hive: Option<Hive>,
}

//活巢在伐木结束时生成，攻击和冷却对应疾病目录中的独立状态。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Hive {
    pub live: String,
    pub dead: String,
    pub attack: String,
    pub swarm: String,
    pub cooldown: String,
    pub base: u16,
    pub odds: BTreeMap<String, u16>,
    pub radius: u8,
    pub minutes: u16,
    pub duration: [u16; 2],
    pub inactive: BTreeSet<String>,
    pub immune: BTreeSet<String>,
}

//每个季节可以使用不同的地面采集物和掉落表。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Forage {
    pub uri: String,
    pub density: u32,
    pub gain: u32,
}

impl Catalog {
    //仅判断需居民主动接单的设施，供餐和补货走各自的选择流程。
    pub fn is_empty(&self) -> bool {
        self.training.is_empty() && self.research.is_empty() && self.refits.is_empty() && self.fishing.is_empty() && self.piles.is_empty()
    }
}

//每次开堆的数量由玩法指定，整堆的默认内容取自实体上的资源节点。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pile {
    pub rate: u16,
    #[serde(default)]
    pub unit: Option<(ResourceId, u16)>,
}

//放在世界中的食物和饮品按份取用，耗尽时可留下空容器或申请补货。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub cup: Option<String>,
    pub count: u16,
    pub empty: Option<String>,
    pub replace: bool,
    #[serde(default)] pub item: Option<ResourceId>,
}

//耐久低于百分比阈值时停训，修好后重新开放。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Training {
    pub jobs: BTreeMap<String, u8>,
    pub seconds: u16,
    pub health: u16,
    pub disable: u8,
    pub repair_job: String,
}

//有限次研究。完成或提前发现作物后消耗一次使用次数。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Research {
    pub uses: u8,
    pub expired: String,
    pub modes: Vec<Mode>,
}

//首项为默认方向。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Mode {
    pub job: String,
    pub level: u8,
    pub label: String,
    pub hours: u16,
    pub xp: u16,
    pub stages: Vec<Stage>,
}

//每步在指定次数的劳动后独立结算。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub hours: u16,
    pub actions: u8,
    pub model: String,
    pub xp: u16,
    pub prize: Option<Discovery>,
}

//两组按本地、异地排序。候选为空时可将对应权重转给未发现。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Discovery {
    pub category: String,
    pub none: u16,
    pub weights: [u16; 2],
    pub miss: [bool; 2],
}

pub type Pools = BTreeMap<String, BTreeMap<String, Vec<Pool>>>;

//按抛竿、等待、收线的顺序提供各骨架的动作路径，首尾时长以毫秒计。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Angling {
    pub male: [String; 3],
    pub female: [String; 3],
    pub rabbit: [String; 3],
    pub phases_ms: [u16; 2],
}

//水量档位依次为最低、较低和丰富。鱼笼提供桩与笼模型，岸边家具可选浮标。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fishing {
    pub job: String,
    pub radius: i32,
    pub hours: [u16; 2],
    pub seconds: u16,
    pub volumes: [u32; 3],
    #[serde(default)]
    pub bank_radius: u8,
    #[serde(default)]
    pub rod: bool,
    #[serde(default)]
    pub models: Vec<String>,
    pub scale: u16,
    pub harvest: Pools,
    #[serde(default)]
    pub capture: Pools,
    #[serde(default)]
    pub lures: Vec<String>,
}

impl Fishing {
    //游戏内每秒对应 9 毫秒模拟时间，校验动作和实际派工使用相同的时间单位。
    pub fn duration_ms(&self) -> u32 { u32::from(self.seconds) * 9 }
}

//每个产物组独立抽取次数，再按水量筛选权重。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pool {
    pub rolls: [u8; 2],
    pub entries: Vec<Catch>,
}

//空标识表示这一抽没有产物。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Catch {
    pub uri: String,
    pub weight: u16,
    //每级一组权重和经验，超出表长后继续使用末档。
    #[serde(default)]
    pub levels: Vec<[u16; 2]>,
    #[serde(default)]
    pub lure_weights: Vec<u8>,
    #[serde(default)]
    pub max_limit: u16,
    pub minimum: u32,
    pub count: u8,
    #[serde(default)]
    pub item: Option<ResourceId>,
}

//绑定物品和模型，拒绝跨包同名设施和不可结算的表。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, items: &ResourceCatalog) -> Result<Catalog> {
    let mut out = Catalog::default();
    let mut keys = BTreeSet::new();
    for package in registry.summaries() {
        let Some(path) = &package.activity_defs else { continue };
        let mut data: Catalog = registry.definition(vfs, path)?;
        let error = |id: &str, msg: &str| AssetError::Definition(lang::trf("assets.activities.s", &[format_args!("{path}"), format_args!("{id}"), format_args!("{msg}")]));
        let furniture = |id: &str| items.find(id).is_some_and(|k| items.get(k).meta.furniture.is_some());
        let model = |uri: &str| uri.ends_with(".qb") && vfs.contains_file(uri);
        for (uri, vine) in data.vines {
            if !vine.valid() || out.vines.insert(uri.clone(), vine).is_some() {
                return Err(error(&uri, lang::tr("assets.activities.length_direction_spread_distance_chicken")));
            }
        }
        for mut family in data.aquatic {
            family.bind(items, vfs, &mut keys)?;
            out.aquatic.push(family);
        }
        if let Some(rule) = data.gathering {
            if let Some(h) = &rule.hive && (!rule.nodes.contains(&h.live) || !rule.nodes.contains(&h.dead)
                || h.duration[0] == 0 || h.minutes == 0 || h.radius == 0) {
                return Err(error("gathering", lang::tr("assets.activities.collection_lifetime_impact_radius_spacing")));
            }
            let invalid = |region: &Forage| region.density > 1_000_000 || region.gain > 1_000_000
                || rule.nodes.contains(&region.uri);
            if out.gathering.is_some() || rule.side[0] == 0 || rule.side[1] < rule.side[0]
                || !vfs.contains_file(&rule.icon) || invalid(&rule.default)
                || rule.regions.values().flat_map(|s| s.values()).any(invalid) {
                return Err(error("gathering", lang::tr("assets.activities.repetition_rules_invalid_area_size")));
            }
            out.gathering = Some(rule);
        }
        for (key, mut def) in data.piles {
            //扩展包也可声明同一套基础资源堆，只有拆取规则相同时才共用。
            if def.unit.is_none() && out.piles.get(&key).is_some_and(|pile| pile.rate == def.rate) { continue; }
            if !keys.insert(key.clone()) || !furniture(&key) || def.rate == 0 || def.unit.is_some() {
                return Err(error(&key, lang::tr("assets.activities.invalid_number_resource_stacks_each")));
            }
            let doc = registry.load_merged_json(vfs, &key)?;
            let node = &doc["components"]["stonehearth:resource_node"];
            let item = node["resource"].as_str().and_then(|id| items.find(id))
                .filter(|id| Some(*id) != items.find(&key)).ok_or_else(|| error(&key, lang::tr("assets.activities.unregistered_resource_reactor_raw_materials")))?;
            let count = node["durability"].as_u64().and_then(|n| u16::try_from(n).ok()).filter(|&n| n >= def.rate)
                .ok_or_else(|| error(&key, lang::tr("assets.activities.resource_stack_capacity_invalid")))?;
            def.unit = Some((item, count));
            out.piles.insert(key, def);
        }
        for key in data.replace {
            if !furniture(&key) { return Err(error(&key, lang::tr("assets.activities.s_catch_up_goal"))); }
            out.replace.insert(key);
        }
        for (key, mut def) in data.service {
            if !keys.insert(key.clone()) || !furniture(&key) || def.count == 0 || def.item.is_some()
                || def.empty.as_ref().is_some_and(|id| !furniture(id)) {
                return Err(error(&key, lang::tr("assets.activities.catering_facilities_copies_valid")));
            }
            let source = def.cup.as_ref().unwrap_or(&key);
            def.item = Some(items.find(source).ok_or_else(|| error(source, lang::tr("assets.activities.unregistered_catering_items")))?);
            out.service.insert(key, def);
        }
        for (id, mut options) in data.refits {
            if !furniture(&id) || !keys.insert(id.clone()) || options.is_empty() {
                return Err(error(&id, lang::tr("assets.activities.invalid_repeated_modification_subject")));
            }
            for opt in &mut options { opt.bind(items, vfs, &id)?; }
            out.refits.insert(id, options);
        }
        for (id, t) in data.training {
            if !keys.insert(id.clone()) || !furniture(&id) || t.jobs.is_empty() || t.seconds == 0
                || t.health == 0 || !(1..=100).contains(&t.disable) || t.repair_job.is_empty() {
                return Err(error(&id, lang::tr("assets.activities.ineffectiveness_training_facilities_occupations")));
            }
            out.training.insert(id, t);
        }
        for (id, g) in data.research {
            if !keys.insert(id.clone()) || !furniture(&id) || !furniture(&g.expired) || g.uses == 0
                || g.modes.is_empty() || g.modes.iter().any(|m| m.stages.is_empty() || m.job.is_empty()
                    || m.stages.iter().any(|s| s.actions == 0 || !model(&s.model))) {
                return Err(error(&id, lang::tr("assets.activities.ineffective_research_facility_depleted_product")));
            }
            out.research.insert(id, g);
        }
        for (biome, keys) in data.native {
            out.native.entry(biome).or_default().extend(keys);
        }
        if let Some(clips) = data.angling {
            if out.angling.is_some() || clips.phases_ms.contains(&0)
                || clips.male.iter().chain(&clips.female).chain(&clips.rabbit).any(|p| !p.ends_with(".json") || !vfs.contains_file(p)) {
                return Err(error("angling", "重复的垂钓动作、时长为零或找不到动画文件"));
            }
            out.angling = Some(clips);
        }
        for (id, f) in &mut data.fishing {
            let valid_site = if f.bank_radius == 0 {
                !f.rod && items.find(id).is_none() && f.models.len() == 2
            } else {
                f.bank_radius <= 8 && furniture(id) && f.models.len() <= usize::from(f.rod)
            };
            if !keys.insert(id.clone()) || id.split_once(':').is_none_or(|(ns, _)| ns != package.namespace)
                || !valid_site || !(1..=32).contains(&f.radius) || !f.volumes.is_sorted()
                || f.hours[0] == 0 || f.seconds == 0 || f.job.is_empty() || f.scale == 0
                || f.lures.len() > 12 || f.lures.iter().any(String::is_empty)
                || (!f.lures.is_empty() && (!f.rod || !f.capture.is_empty()))
                || f.models.iter().any(|v| !model(v)) {
                return Err(error(id, lang::tr("assets.activities.ineffective_identification_range_timing_model")));
            }
            for pools in std::iter::once(&mut f.harvest).chain(f.lures.is_empty().then_some(&mut f.capture)) {
                if !pools.contains_key("*") || pools.values().any(|s| !s.contains_key("*")) {
                    return Err(error(id, lang::tr("assets.activities.lack_default_group_seasonal_catch")));
                }
                for group in pools.values_mut().flat_map(|s| s.values_mut()).flatten() {
                    if !group.rolls.is_sorted() || !(1..=512).contains(&group.entries.len()) {
                        return Err(error(id, lang::tr("assets.activities.invalid_number_catches_list_candidates")));
                    }
                    for row in &mut group.entries {
                        if row.item.is_some() || row.count == 0 || row.levels.len() > 255
                            || (!row.lure_weights.is_empty() && row.lure_weights.len() != f.lures.len())
                            || row.lure_weights.iter().any(|&n| n > 100) || (row.max_limit > 0 && row.uri.is_empty()) {
                            return Err(error(id, lang::tr("assets.activities.catch_entry_invalid")));
                        }
                        if !row.uri.is_empty() {
                            row.item = Some(items.find(&row.uri).ok_or_else(|| error(&row.uri, lang::tr("assets.activities.unregistered_fishing_items")))?);
                        }
                    }
                }
            }
        }
        out.fishing.extend(data.fishing);
    }
    for (id, f) in &out.fishing {
        if f.rod && out.angling.as_ref().is_none_or(|a|
            f.duration_ms() <= a.phases_ms.iter().copied().map(u32::from).sum::<u32>()) {
            return Err(AssetError::Definition(format!("{id} 缺少 angling 动作，或垂钓时间短于抛竿和收线时长")));
        }
    }
    Ok(out)
}
