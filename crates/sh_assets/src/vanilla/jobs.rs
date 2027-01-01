use crate::i18n as lang;
use std::collections::HashMap;

use serde_json::Value;

use crate::defs::{ResourceCatalog, ResourceId};
use crate::i18n::resolve_text;
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

mod archery;
mod ranged_weapon;
pub use ranged_weapon::RangedWeapon;
mod arrows;
mod battle;
mod benefits;
mod cleric;
mod defense;
mod healing;
mod melee;
mod panic;
pub(in crate::vanilla) use melee::{action_id, UNDEAD_INFECTION};
mod experience;
mod engineer;
mod promotion;
mod equipment_role;
pub use equipment_role::{EquipmentRole, Weakening};
mod titles;
pub use titles::JobText;
pub use archery::{Archery, FlightSpec, ProjectileKind, ShotAction};
pub use arrows::{ArrowCommand, ArrowMenu, ArrowMode, ArrowRules, ArrowStatus};
pub use battle::{BattleBenefits, BattleItem, BattleRules, CombatStance, HealingItem, HotheadRules};
pub use benefits::JobBenefits;
pub(super) use benefits::parse_modifier;
pub use cleric::{JobAura, ClericBenefits, HealingRules};
pub use healing::ClericSpell;
pub(super) use healing::cast_timing;
pub use melee::{JobMelee, MeleeAction, MeleeClips, MeleeHit, MeleeMotion, MeleeRules};
pub use panic::{AlertRules, JobPanic, PanicRules};
pub use defense::{DefenseAction, DefenseMotion};
pub use experience::ExperienceRules;
pub use engineer::{EngineerRules, WrenchAction};
pub use promotion::{PromotionClip, PromotionClips};

//同一个职业动作由模型加载路径和模拟结束时间组成。
#[derive(Debug, Clone, serde::Serialize)]
pub struct JobClip {
    pub path: String,
    pub end: f32,
    pub fps: f32,
}

impl JobClip {
    //居民和双足魔像各用自身的操作响应帧，未指定时播放完整动作。
    pub(crate) fn fiddle(vfs: &ModVfs, registry: &ModRegistry, rig: &str, dir: &str) -> crate::error::Result<Self> {
        let path = format!("stonehearth/data/rigs/entities/{rig}/effects/fiddle.json");
        let effect = registry.load_merged_json(vfs, &path)?;
        let mut clip = Self::from_effect(vfs, registry, dir, &effect)?;
        if let Some(frame) = effect.pointer("/tracks/animation/response_frame") {
            clip.end = frame.as_u64().map(|n| n as f32 / crate::rig::FRAMES_PER_SECOND)
                .filter(|s| *s > 0.0 && *s <= clip.end)
                .ok_or_else(|| crate::error::AssetError::Definition(lang::trf(
                    "assets.vanilla.lack_effective_action_response_frame", &[format_args!("{path}")])))?;
        }
        Ok(clip)
    }

    //以效果轨道指定的文件为准，避免客户端与服务端选择不同的剪辑。
    pub(crate) fn from_effect(vfs: &ModVfs, registry: &ModRegistry, dir: &str, effect: &Value) -> crate::error::Result<Self> {
        Self::from_animation_root(vfs, registry, &format!("stonehearth/data/rigs/entities/{dir}"), effect)
    }

    //物种的动作目录可指向另一骨架或其他内容包。
    pub(in crate::vanilla) fn from_animation_root(vfs: &ModVfs, registry: &ModRegistry, dir: &str, effect: &Value) -> crate::error::Result<Self> {
        let file = effect["tracks"]["animation"]["animation"].as_str().filter(|name| !name.trim().is_empty())
            .ok_or_else(|| crate::error::AssetError::Definition(lang::trf("assets.vanilla.professional_action_lacks_animated_filename", &[format_args!("{dir}")])))?;
        let path = format!("{dir}/{file}");
        let (end, fps) = animation_timing(vfs, registry, &path)?;
        if end <= 0.0 {
            return Err(crate::error::AssetError::Definition(lang::trf("assets.vanilla.professional_animations_active_time", &[format_args!("{path}")])));
        }
        Ok(Self { path, end, fps })
    }
}

//服务端与客户端共用动作长度，无需为计时反序列化每帧的关节。
pub(crate) fn animation_seconds(vfs: &ModVfs, registry: &ModRegistry, path: &str) -> crate::error::Result<f32> {
    animation_timing(vfs, registry, path).map(|(end, _)| end)
}

//只读取计时信息，出手帧和动作结束时间一次换算。
fn animation_timing(vfs: &ModVfs, registry: &ModRegistry, path: &str) -> crate::error::Result<(f32, f32)> {
    #[derive(serde::Deserialize)]
    struct FrameList {
        sample_fps: Option<f32>,
        frames: Vec<serde::de::IgnoredAny>,
    }
    let uri = registry.resolve_uri(path, "")?;
    let anim: FrameList = serde_json::from_slice(&vfs.read_bytes(&uri)?)
        .map_err(|source| crate::error::AssetError::Json { uri, source })?;
    let fps = crate::rig::sample_rate(anim.sample_fps, path)?;
    Ok((anim.frames.len().saturating_sub(1) as f32 / fps, fps))
}

//居民和魔像共用职业描述中的任务组。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize)]
pub struct TaskGroupMask(pub u32);

impl TaskGroupMask {
    pub const COMMON_TASKS: u32 = 1 << 0;
    pub const RESTOCK: u32 = 1 << 1;
    pub const PLACEMENT: u32 = 1 << 2;
    pub const BUILD: u32 = 1 << 3;
    pub const MINING: u32 = 1 << 4;
    pub const HARVEST: u32 = 1 << 5;
    pub const FARMING: u32 = 1 << 6;
    pub const HERDING: u32 = 1 << 7;
    pub const TRAPPING: u32 = 1 << 8;
    pub const CRAFTING: u32 = 1 << 9;
    pub const TOWN_ALERT: u32 = 1 << 10;
    pub const RESCUE: u32 = 1 << 11;
    pub const COMBAT: u32 = 1 << 12;
    pub const PATROL: u32 = 1 << 13;
    pub const REPAIRING: u32 = 1 << 14;
    pub const HEALING: u32 = 1 << 15;
    pub const CLEAR_ITEM: u32 = 1 << 16;
    pub const FARMING_HARVEST: u32 = 1 << 17;
    pub const LIGHT_FIRE: u32 = 1 << 18;

    #[inline]
    pub fn has(self, bit: u32) -> bool {
        (self.0 & bit) != 0
    }
}

//职业等级天赋条目（结构化存储 level_data.perks）
#[derive(Debug, Clone)]
pub struct JobPerkDef {
    pub icon_path: Option<String>,
    pub level: u8,
    pub id: String,
    pub kind: String,
    pub name: String,
    pub description: String,
    pub buff_uri: Option<String>,
    pub show_status: bool,
    pub retained: Option<BattleBenefits>,
    pub replaced_at: Option<u8>,
}

//职业自带装备不占库存。军力、攻防和显示信息取自同一件装备。
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct JobEquipment {
    pub resource: Option<ResourceId>,
    pub cold_resist: u8,
    pub heat_resist: u8,
    pub heatstroke_resist: bool,
    pub slot: String,
    pub score: u32,
    pub level: f32,
    pub stats: BattleItem,
    pub projectile: Option<FlightSpec>,
    pub attacks: Vec<MeleeAction>,
    pub defenses: Vec<DefenseAction>,
    #[serde(skip)]
    pub display_name: Option<String>,
    #[serde(skip)]
    pub models: super::items::EquipmentModels,
    #[serde(skip)]
    pub icon: Option<String>,
}

//单个派系下的职业完整数据定义。
#[derive(Debug, Clone)]
pub struct VanillaJobDef {
    pub kingdom_idx: u8,
    pub job_alias: String,
    pub job_id: String,
    pub output_filters: Vec<u16>,
    pub display_order: u32,
    pub display_name: String,
    name_key: String,
    level_titles: Vec<Option<String>>,
    pub description: String,
    pub requirements: String,
    pub icon_path: Option<String>,
    pub parent_job: Option<String>,
    pub parent_level_requirement: u8,
    pub talisman_uri: Option<String>,
    pub talisman_resource: Option<ResourceId>,
    pub max_level: u8,
    pub no_levels: bool,
    pub is_combat: bool,
    pub panic: Option<JobPanic>,
    pub default_stance: CombatStance,
    pub is_crafter: bool,
    pub task_groups: TaskGroupMask,
    pub roles: Vec<String>,
    pub equipment_roles: Vec<EquipmentRole>,
    pub workshop_type: Option<String>,
    pub work_effect: Option<String>,
    pub recipe_list_path: Option<String>,
    pub xp_rewards: HashMap<String, u32>,
    pub military_gear: Vec<JobEquipment>,
    pub military_abilities: u32,
    pub melee: JobMelee,
    pub perks: Vec<JobPerkDef>,
    pub benefits: std::sync::Arc<[JobBenefits]>,
}

//三个王国各有单独的职业树，工坊查询共用当前目录。
#[derive(Debug, Clone, Default)]
pub struct JobCatalog {
    pub by_kingdom: [HashMap<String, VanillaJobDef>; 3],
    pub weaknesses: std::collections::BTreeMap<u64, Weakening>,
    pub extensions: Vec<(String, bool, bool)>,
    //原有职业获得制作能力后，模拟端按固定槽位编译为位图。
    pub added_workshops: std::sync::OnceLock<u32>,
    pub extra_crafters: std::sync::Arc<[(usize, bool)]>,
}

impl JobCatalog {
    //基础职业表必须可用，各王国可以只覆盖需要调整的职业。
    pub fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog,
        materials: &super::MaterialRegistry) -> crate::error::Result<Self> {
        let mut cat = Self::default();
        let index_uris = [
            "stonehearth:jobs:index",
            "rayyas_children:jobs:index",
            "northern_alliance:jobs:index",
        ];
        for (kidx, idx_uri) in index_uris.iter().enumerate() {
            let doc = match registry.load_merged_json(vfs, idx_uri) {
                Ok(doc) => doc,
                Err(error) if kidx == 0 => return Err(error),
                Err(error) => {
                    log::warn!("{}", lang::trf("assets.vanilla.unmounted_kingdom_job_index_use", &[format_args!("{idx_uri}"), format_args!("{error}")]));
                    continue;
                }
            };
            let jobs_obj = doc.get("jobs").and_then(Value::as_object).ok_or_else(||
                crate::error::AssetError::Definition(lang::trf("assets.vanilla.missing_jobs_objects", &[format_args!("{idx_uri}")])))?;
            for (job_alias, entry) in jobs_obj {
                if job_alias.contains(":npc:")
                    || job_alias.ends_with(":animal_trainer")
                    || job_alias.ends_with(":architect")
                    || job_alias.ends_with(":magmasmith")
                {
                    continue;
                }
                let desc_uri = entry
                    .get("description")
                    .and_then(|v| v.as_str())
                    .unwrap_or(job_alias.as_str());
                if let Some(def) = parse_job_def(vfs, registry, resources, materials, kidx as u8, job_alias, desc_uri, &mut cat.weaknesses)? {
                    cat.by_kingdom[kidx].insert(job_alias.clone(), def);
                }
            }
        }
        //职业编号用于派工位图，按完整标识固定顺序，同一职业在各王国共用工种。
        let mut extra = std::collections::BTreeMap::new();
        for def in cat.by_kingdom.iter().flat_map(|jobs| jobs.values()) {
            let Some((ns, name)) = def.job_alias.split_once(":jobs:") else { continue };
            if matches!(ns, "stonehearth" | "rayyas_children" | "northern_alliance") { continue; }
            let role = (def.is_crafter, def.is_combat);
            if ns.is_empty() || name.is_empty() || extra.insert(def.job_alias.clone(), role).is_some_and(|v| v != role) {
                return Err(crate::error::AssetError::Definition(lang::trf("assets.vanilla.expansion_employment_lack_markings_inter", &[format_args!("{}", def.job_alias)])));
            }
        }
        for (key, (crafter, combat)) in extra {
            if let Some(base) = cat.by_kingdom[0].get(&key).cloned() {
                for k in 1..3 {
                    cat.by_kingdom[k].entry(key.clone()).or_insert_with(|| VanillaJobDef { kingdom_idx: k as u8, ..base.clone() });
                }
            }
            cat.extensions.push((key, crafter, combat));
        }
        cat.extra_crafters = cat.extensions.iter().enumerate()
            .filter_map(|(i, (_, craft, combat))| craft.then_some((i, *combat))).collect();
        Ok(cat)
    }

    //优先查派系覆盖，基础王国只查自身一次。
    pub fn get(&self, kingdom_idx: u8, job_alias: &str) -> Option<&VanillaJobDef> {
        if kingdom_idx != 0 && let Some(job) = self.by_kingdom.get(kingdom_idx as usize)?.get(job_alias) {
            return Some(job);
        }
        self.by_kingdom[0].get(job_alias)
    }
}

//装载时把职业任务组编译成权限位，保留清障和仅收获两种独立分工。
pub(super) fn read_task_groups(doc: &Value, job_alias: &str) -> crate::error::Result<TaskGroupMask> {
    let mut mask = 0u32;
    if let Some(groups) = doc.get("task_groups") {
        let tgs = groups.as_array().ok_or_else(||
            crate::error::AssetError::Definition(lang::trf("assets.vanilla.other_organiser_2", &[format_args!("{job_alias}")])))?;
        for tg in tgs {
            let s = tg.as_str().ok_or_else(||
                crate::error::AssetError::Definition(lang::trf("assets.vanilla.task_force_identification_must_string", &[format_args!("{job_alias}")])))?;
            if s.ends_with(":common_tasks") {
                mask |= TaskGroupMask::COMMON_TASKS;
            } else if s.ends_with(":restock") {
                mask |= TaskGroupMask::RESTOCK;
            } else if s.ends_with(":placement") {
                //安装和点火同属放置任务组，分工由核心包指定。
                mask |= TaskGroupMask::PLACEMENT | TaskGroupMask::LIGHT_FIRE;
            } else if s.ends_with(":build") {
                mask |= TaskGroupMask::BUILD;
            } else if s.ends_with(":mining") {
                mask |= TaskGroupMask::MINING;
            } else if s.ends_with(":harvest") {
                mask |= TaskGroupMask::HARVEST;
            } else if s.ends_with(":clear_item") {
                mask |= TaskGroupMask::CLEAR_ITEM;
            } else if s.ends_with(":farming_harvest") {
                mask |= TaskGroupMask::FARMING_HARVEST;
            } else if s.ends_with(":farming") {
                mask |= TaskGroupMask::FARMING;
            } else if s.ends_with(":herding") {
                mask |= TaskGroupMask::HERDING;
            } else if s.ends_with(":trapping") {
                mask |= TaskGroupMask::TRAPPING;
            } else if s.ends_with(":crafting") {
                mask |= TaskGroupMask::CRAFTING;
            } else if s.ends_with(":town_alert") {
                mask |= TaskGroupMask::TOWN_ALERT;
            } else if s.ends_with(":rescue") {
                mask |= TaskGroupMask::RESCUE;
            } else if s.ends_with(":repairing") {
                mask |= TaskGroupMask::REPAIRING;
            } else if s.ends_with(":healing") {
                mask |= TaskGroupMask::HEALING;
            }
        }
    }
    Ok(TaskGroupMask(mask))
}

//从同一份合并后职业定义生成展示条目与模拟用的逐级能力表。
fn parse_job_def(
    vfs: &ModVfs,
    registry: &ModRegistry,
    resources: &ResourceCatalog,
    materials: &super::MaterialRegistry,
    kingdom_idx: u8,
    job_alias: &str,
    desc_uri: &str,
    weaknesses: &mut std::collections::BTreeMap<u64, Weakening>,
) -> crate::error::Result<Option<VanillaJobDef>> {
    let resolved = registry.resolve_uri(desc_uri, "")?;
    let base_path = registry.entity_json_path(&resolved).into_owned();
    let doc = registry.load_merged_json(vfs, desc_uri)?;

    if doc.get("enabled").and_then(|v| v.as_bool()) == Some(false) {
        return Ok(None);
    }

    let job_id = doc
        .get("job_id")
        .and_then(|v| v.as_str())
        .unwrap_or_else(|| job_alias.rsplit(':').next().unwrap_or(job_alias))
        .to_string();
    //输出箱允许按工匠职业收货，交货时只核对分类编号。
    let output_filters = materials.storage_lists.iter().flat_map(|list| &list.groups)
        .flat_map(|group| &group.categories).enumerate()
        .filter_map(|(i, cat)| (cat.filter_tag == job_id).then_some(i as u16)).collect();
    let name = doc["display_name"].as_str().unwrap_or(&job_id);
    let display_name = resolve_text(name);
    let name_key = titles::text_key(name);
    let description = doc
        .get("description")
        .and_then(|v| v.as_str())
        .map(resolve_text)
        .unwrap_or_default();
    let requirements = doc
        .get("requirements")
        .and_then(|v| v.as_str())
        .map(resolve_text)
        .unwrap_or_default();
    let icon_path = doc
        .get("icon")
        .and_then(|v| v.as_str())
        .and_then(|s| registry.resolve_uri(s, &base_path).ok())
        .filter(|p| vfs.contains_file(p));

    let parent_job = doc.get("parent_job").and_then(|v| v.as_str()).map(|s| s.to_string());
    //从工人直接转职时不检查工人等级，以免继承其他派系的等级限制。
    let parent_level_requirement = if parent_job.as_deref() == Some("stonehearth:jobs:worker") {
        0
    } else {
        doc.get("parent_level_requirement")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u8
    };
    let talisman_uri = doc.get("talisman_uri").and_then(|v| v.as_str()).map(|s| s.to_string());
    let talisman_resource = talisman_uri.as_deref().and_then(|u| resources.find(u));
    let no_levels = job_id == "worker" || doc.get("max_level").is_none();
    let max_level = doc.get("max_level").and_then(|v| v.as_u64()).unwrap_or(6) as u8;

    let roles: Vec<String> = doc
        .get("roles")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let is_combat = roles.iter().any(|r| r == "combat");
    let default_stance = doc.get("default_stance").map(|v| serde_json::from_value(v.clone()))
        .transpose().map_err(|e| crate::error::AssetError::Definition(lang::trf("assets.vanilla.battle_stance_invalid", &[format_args!("{job_alias}"), format_args!("{e}")])))?
        .unwrap_or_default();
    let is_crafter = doc.get("crafter").is_some();

    let mut mask = read_task_groups(&doc, job_alias)?.0;
    if is_combat {
        mask |= TaskGroupMask::COMBAT | TaskGroupMask::PATROL;
    }

    let workshop_type = doc
        .pointer("/workshop/workbench_type")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let recipe_list_path = doc
        .pointer("/crafter/recipe_list")
        .and_then(Value::as_str)
        .map(|uri| registry.resolve_uri(uri, &base_path)).transpose()?;

    //职业表同时包含配方等级、工作结果和作物 URI 的经验值。
    let xp_rewards = doc["xp_rewards"].as_object().into_iter().flatten()
        .filter_map(|(key, value)| Some((key.clone(), u32::try_from(value.as_u64()?).ok()?)))
        .collect();

    let mut level_titles: Vec<_> = (0..=max_level).map(|lv|
        doc["level_data"][lv.to_string()]["title"].as_str().map(titles::text_key)).collect();
    //扩展上限后没有单独称号的等级沿用前一档称号，避免枪手等职业的专属称谓在 7 级后掉回普通称号。
    let mut last_title = None;
    for title in &mut level_titles {
        if title.is_some() { last_title = title.clone(); }
        else if let Some(prev) = &last_title { *title = Some(prev.clone()); }
    }

    //自带装备同时提供军力和换装门槛，转职后按新职业的初始槽位判断。
    let mut panic = None;
    let mut base = BattleBenefits::NONE;
    let mut gear = |slot: &str, uri: &str| -> crate::error::Result<_> {
        let result = registry.resolve_uri(uri, &base_path).and_then(|path| {
            let item = registry.load_merged_json(vfs, &path)?;
            Ok((registry.entity_json_path(&path).into_owned(), item))
        });
        match result {
            Ok((path, item)) => {
                if slot == "abilities" {
                    panic = JobPanic::read(&item)?;
                    let piece = &item["components"]["stonehearth:equipment_piece"];
                    for injected in piece["injected_buffs"].as_array().into_iter().flatten() {
                        let buff = injected.as_str().ok_or_else(||
                            crate::error::AssetError::Definition(lang::trf("assets.vanilla.job_gain_mark_invalid", &[format_args!("{uri}")])))?;
                        base.apply_stats(&registry.load_merged_json(vfs, buff)?, buff)?;
                    }
                }
                let protection = if matches!(slot, "torso" | "helmet" | "cape") {
                    super::items::equipment_bonuses(vfs, registry, &item["components"]["stonehearth:equipment_piece"])?.0
                } else { Default::default() };
                //职业直接引用的装备文件也能声明弹道，不要求它同时登记为库存物品。
                let projectile = if slot == "mainhand"
                    && (roles.iter().any(|r| r == "ranged_combat") || item["entity_data"].get("sh_core:ranged_attack").is_some())
                    && item.pointer("/entity_data/stonehearth:combat:weapon_data/projectile_speed").is_some() {
                    Some(FlightSpec::read(&item, uri)?)
                } else { None };
                Ok(JobEquipment {
                    resource: resources.find(uri),
                    projectile,
                    cold_resist: protection.cold_resist,
                    heat_resist: protection.heat_resist,
                    heatstroke_resist: protection.heatstroke_resist,
                    slot: slot.to_owned(),
                    score: super::items::equipment_military_score(&item),
                    level: super::items::equipment_level(&item),
                    stats: BattleItem::read(&item)?,
                    attacks: MeleeAction::read(&item)?,
                    defenses: DefenseAction::read(&item)?,
                    display_name: item["entity_data"]["stonehearth:catalog"]["display_name"].as_str().map(resolve_text),
                    models: super::items::EquipmentModels::read(vfs, registry, &item, &path),
                    icon: super::items::extract_icon(vfs, registry, &item, &path),
                })
            }
            Err(err) => {
                log::warn!("{}", lang::trf("assets.vanilla.load_default_device_failed", &[format_args!("{job_alias}"), format_args!("{uri}"), format_args!("{err}")]));
                Ok(JobEquipment { slot: slot.to_owned(), ..Default::default() })
            }
        }
    };
    let mut military_gear = Vec::new();
    let mut melee = JobMelee::default();
    if let Some(equipment) = doc["equipment"].as_object() {
        for (slot, entry) in equipment {
            //同槽的候选是择一配发，保留每件自己的动作、数值和模型。
            let entries = entry.as_array().map(Vec::as_slice).unwrap_or_else(|| std::slice::from_ref(entry));
            for entry in entries {
                let uri = entry.as_str().ok_or_else(|| crate::error::AssetError::Definition(
                    lang::trf("assets.vanilla.s_assembly_must_marked_object", &[format_args!("{job_alias}"), format_args!("{slot}")])))?;
                let piece = gear(slot, uri)?;
                if slot == "mainhand" && job_alias == "stonehearth:jobs:cleric" && piece.stats.healing.is_none() {
                    return Err(crate::error::AssetError::Definition(lang::trf("assets.vanilla.initial_equipment_priest_lack_data", &[format_args!("{uri}")])));
                }
                military_gear.push(piece);
            }
        }
    }
    let military_abilities = if let Some(uri) = doc["abilities"].as_str() {
        let abilities = gear("abilities", uri)?;
        melee.defenses = abilities.defenses;
        melee.skills.extend(abilities.attacks.into_iter().map(|action| (0, max_level, action)));
        abilities.score
    } else { 0 };
    melee.learn(registry, vfs, &doc, max_level)?;

    let (benefits, perks) = JobBenefits::compile(vfs, registry, job_alias, &doc, &base_path, max_level, base)?;
    Ok(Some(VanillaJobDef {
        benefits,
        panic,
        military_gear,
        military_abilities,
        melee,
        kingdom_idx,
        job_alias: job_alias.to_string(),
        job_id,
        output_filters,
        display_order: doc["display_order"].as_u64().unwrap_or(0) as u32,
        display_name,
        name_key,
        level_titles,
        description,
        requirements,
        icon_path,
        parent_job,
        parent_level_requirement,
        talisman_uri,
        talisman_resource,
        max_level,
        no_levels,
        is_combat,
        default_stance,
        is_crafter,
        task_groups: TaskGroupMask(mask),
        roles,
        equipment_roles: EquipmentRole::load(vfs, registry, &doc, job_alias, weaknesses)?,
        workshop_type,
        work_effect: doc.pointer("/crafter/work_effect").and_then(Value::as_str).map(str::to_owned),
        recipe_list_path,
        xp_rewards,
        perks,
    }))
}

//部分职业只在增益定义里提供训练名称、图标与说明，天赋自身的文案优先。
fn parse_perk(lv: u8, p: &Value, buff: &Value, icon_path: Option<String>) -> JobPerkDef {
    JobPerkDef {
        icon_path,
        level: lv,
        id: p.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        kind: p.get("type").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        name: p["name"].as_str().or_else(|| buff["display_name"].as_str()).map(resolve_text).unwrap_or_default(),
        description: p["description"].as_str().or_else(|| buff["description"].as_str()).map(resolve_text).unwrap_or_default(),
        buff_uri: p.get("buff_name").and_then(|v| v.as_str()).map(|s| s.to_string()),
        retained: None,
        show_status: !buff.is_null() && buff["invisible_to_player"] != true,
        replaced_at: None,
    }
}
